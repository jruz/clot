use super::sites::{self, DYNAMIC, Sites};
use crate::model::*;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

#[derive(Clone, PartialEq)]
enum Fact {
    Unknown,
    Spread,
    Text(String),
    Bool(bool),
    Int(u64),
    List(Rc<Vec<Fact>>),
    Record(Rc<BTreeMap<String, Fact>>),
    Variant(String, Option<Rc<Fact>>),
}
use Fact::*;

fn fact(value: &Value) -> Fact {
    match value {
        Value::Text(s) => Text(s.clone()),
        Value::Bool(b) => Bool(*b),
        Value::Int(n) => Int(*n),
        Value::List(items) => List(Rc::new(items.iter().map(fact).collect())),
        Value::Record(fields) => Record(Rc::new(
            fields.iter().map(|(k, v)| (k.clone(), fact(v))).collect(),
        )),
        Value::Variant(id, payload) => {
            Variant(id.clone(), payload.as_deref().map(fact).map(Rc::new))
        }
        _ => Unknown,
    }
}
fn known(value: &Fact) -> bool {
    match value {
        Unknown | Spread => false,
        List(items) => items.iter().all(known),
        Record(fields) => fields.values().all(known),
        Variant(_, Some(v)) => known(v),
        _ => true,
    }
}
fn compare(op: &str, a: Fact, b: Fact) -> Fact {
    match (op, &a, &b) {
        ("<", Int(x), Int(y)) => Bool(x < y),
        (">", Int(x), Int(y)) => Bool(x > y),
        ("==" | "!=", _, _) if known(&a) && known(&b) => Bool((a == b) == (op == "==")),
        _ => Unknown,
    }
}

type Scope = HashMap<String, Fact>;
struct Plan<'a> {
    module: &'a Module,
    args: Option<&'a [String]>,
    sites: Sites,
    active: Vec<String>,
    remaining: usize,
}

pub(super) fn inspect(
    module: &Module,
    f: &Function,
    bound: &[Value],
    args: &[String],
    generic: bool,
) -> Checked<Sites> {
    let mut plan = Plan {
        module,
        args: (!generic).then_some(args),
        sites: Sites::default(),
        active: Vec::new(),
        remaining: 100_000,
    };
    let values = if generic {
        Vec::new()
    } else {
        bound.iter().map(fact).collect()
    };
    block(&mut plan, f, values, false, 0)?;
    if !matches!(f.result.as_str(), "()" | "Result<()>") {
        sites::note(&mut plan.sites, &f.name.span, false, "OUTPUT", "stdout")
    }
    Ok(plan.sites)
}

fn block(
    plan: &mut Plan,
    f: &Function,
    args: Vec<Fact>,
    conditional: bool,
    depth: usize,
) -> Checked<Fact> {
    let body = f
        .body
        .as_ref()
        .ok_or_else(|| error(&f.name.span, "missing command body"))?;
    let mut scope: Scope = f
        .params
        .iter()
        .map(|p| p.name.text.clone())
        .zip(args.into_iter().chain(std::iter::repeat(Unknown)))
        .collect();
    let mut last = Unknown;
    for expr in body {
        last = visit(plan, &mut scope, expr, conditional, depth)?
    }
    Ok(last)
}

fn variant(module: &Module, id: &str) -> bool {
    module
        .types
        .iter()
        .any(|ty| matches!(&ty.kind,TypeKind::Enum(tags) if tags.iter().any(|(t,_)|t.text==id)))
}

fn visit(
    plan: &mut Plan,
    scope: &mut Scope,
    expr: &Expr,
    conditional: bool,
    depth: usize,
) -> Checked<Fact> {
    if depth > 128 {
        return Err(error(&expr.span, "effect inspection depth exceeded"));
    }
    plan.remaining = plan
        .remaining
        .checked_sub(1)
        .ok_or_else(|| error(&expr.span, "effect inspection limit exceeded"))?;
    let depth = depth + 1;
    let mut child = |e: &Expr| visit(plan, scope, e, conditional, depth);
    Ok(match &expr.kind {
        Kind::Text(s) => Text(s.clone()),
        Kind::Bool(b) => Bool(*b),
        Kind::Int(n) => Int(*n),
        Kind::Name(id) => {
            if let Some(v) = scope.get(&id.text) {
                v.clone()
            } else if variant(plan.module, &id.text) {
                Variant(id.text.clone(), None)
            } else if id.text == "read_line" {
                sites::note(&mut plan.sites, &id.span, conditional, "INPUT", "stdin");
                Unknown
            } else {
                Unknown
            }
        }
        Kind::Unwrap(inner) => child(inner)?,
        Kind::Let(id, _, inner) => {
            let value = child(inner)?;
            scope.insert(id.text.clone(), value);
            Unknown
        }
        Kind::Call(id, args) | Kind::Stage(id, _, args) => {
            let mut values = Vec::new();
            if let Kind::Stage(_, input, _) = &expr.kind {
                values.push(child(input)?)
            }
            for arg in args {
                values.push(child(arg)?)
            }
            call(plan, expr, id, values, conditional, depth)?
        }
        Kind::Compare(op, left, right) => compare(op, child(left)?, child(right)?),
        Kind::Field(base, id) => match child(base)? {
            Record(fields) => fields.get(&id.text).cloned().unwrap_or(Unknown),
            _ => Unknown,
        },
        Kind::Record(_, fields) | Kind::Update(_, fields) => {
            let mut record = BTreeMap::new();
            if let Kind::Update(base, _) = &expr.kind
                && let Record(existing) = child(base)?
            {
                record = Rc::unwrap_or_clone(existing)
            }
            for (id, value) in fields {
                record.insert(id.text.clone(), child(value)?);
            }
            Record(Rc::new(record))
        }
        Kind::List(items) => {
            let mut list = Vec::new();
            for (spread, item) in items {
                let value = child(item)?;
                if !spread {
                    list.push(value)
                } else if let List(items) = value {
                    list.extend(items.iter().cloned())
                } else {
                    list.push(Spread)
                }
                if list.len() > 100_000 {
                    return Err(error(&expr.span, "effect inspection limit exceeded"));
                }
            }
            List(Rc::new(list))
        }
        Kind::Match(input, arms) => {
            let value = child(input)?;
            branches(plan, scope, value, arms, conditional, depth)?
        }
        Kind::Transform {
            input, parallel, ..
        } => {
            let value = child(input)?;
            if let Some(p) = parallel {
                child(&p.jobs)?;
            }
            transform(plan, scope, value, expr, conditional, depth)?
        }
        _ => return Err(error(&expr.span, "cannot inspect tests")),
    })
}

fn call(
    plan: &mut Plan,
    expr: &Expr,
    id: &Token,
    mut args: Vec<Fact>,
    conditional: bool,
    depth: usize,
) -> Checked<Fact> {
    if let Some(f) = plan
        .module
        .functions
        .iter()
        .find(|f| f.name.text == id.text)
    {
        match plan.active.iter().filter(|n| **n == id.text).count() {
            0 => {}
            1 => args.clear(),
            _ => return Ok(Unknown),
        }
        plan.active.push(id.text.clone());
        let value = block(plan, f, args, conditional, depth)?;
        plan.active.pop();
        return Ok(value);
    }
    if variant(plan.module, &id.text) {
        return Ok(Variant(id.text.clone(), args.pop().map(Rc::new)));
    }
    builtin(plan, expr, id, &args, conditional)
}

fn branches(
    plan: &mut Plan,
    scope: &Scope,
    input: Fact,
    arms: &[Arm],
    outer: bool,
    depth: usize,
) -> Checked<Fact> {
    let certain = matches!(input, Text(_) | Bool(_) | Variant(..)) || arms.len() == 1;
    for arm in arms {
        let mut local = scope.clone();
        if !arm
            .patterns
            .iter()
            .any(|p| accept(plan.module, &input, p, &mut local))
        {
            continue;
        }
        let value = visit(plan, &mut local, &arm.body, outer || !certain, depth)?;
        if certain {
            return Ok(value);
        }
    }
    Ok(Unknown)
}

fn accept(module: &Module, input: &Fact, pattern: &Pattern, scope: &mut Scope) -> bool {
    match pattern {
        Pattern::Text(t) => matches!(input, Unknown) || matches!(input,Text(s) if *s==t.text),
        Pattern::Name(id, binding) => match id.text.as_str() {
            "_" => true,
            "true" | "false" => matches!(input, Unknown) || *input == Bool(id.text == "true"),
            name if binding.is_some() || variant(module, name) => {
                let value = match input {
                    Variant(tag, payload) if tag == name => {
                        payload.as_deref().cloned().unwrap_or(Unknown)
                    }
                    Unknown => Unknown,
                    _ => return false,
                };
                if let Some(token) = binding {
                    scope.insert(token.text.clone(), value);
                }
                true
            }
            name => {
                scope.insert(name.to_owned(), input.clone());
                true
            }
        },
    }
}

fn transform(
    plan: &mut Plan,
    scope: &Scope,
    input: Fact,
    expr: &Expr,
    outer: bool,
    depth: usize,
) -> Checked<Fact> {
    let Kind::Transform {
        param,
        body,
        filter,
        ..
    } = &expr.kind
    else {
        unreachable!()
    };
    let mut local = scope.clone();
    let items = match &input {
        List(items) if items.len() <= 64 => items,
        _ => {
            local.insert(param.text.clone(), Unknown);
            visit(
                plan,
                &mut local,
                body,
                outer || !matches!(input, List(_)),
                depth,
            )?;
            return Ok(Unknown);
        }
    };
    let mut output = Vec::new();
    let mut complete = true;
    for item in items.iter() {
        let spread = *item == Spread;
        local.insert(
            param.text.clone(),
            if spread { Unknown } else { item.clone() },
        );
        let value = visit(plan, &mut local, body, outer || spread, depth)?;
        if spread {
            output.push(Spread)
        } else if !filter {
            output.push(value)
        } else {
            match value {
                Bool(true) => output.push(item.clone()),
                Bool(false) => {}
                _ => complete = false,
            }
        }
    }
    Ok(if complete {
        List(Rc::new(output))
    } else {
        Unknown
    })
}

fn target(value: Option<&Fact>) -> &str {
    match value {
        Some(Text(s)) => s,
        _ => DYNAMIC,
    }
}

fn builtin(
    plan: &mut Plan,
    expr: &Expr,
    id: &Token,
    args: &[Fact],
    conditional: bool,
) -> Checked<Fact> {
    let mut note = |kind: &str, target: &str| {
        sites::note(&mut plan.sites, &id.span, conditional, kind, target)
    };
    let first = target(args.first());
    let second = target(args.get(1));
    let name = id.text.as_str();
    if plan
        .module
        .externs
        .iter()
        .any(|e| e.text == name && e.span.file == id.span.file)
    {
        note("EXEC", name);
        return Ok(Unknown);
    }
    match name {
        "exec" | "capture" | "capture_in" | "inherit" | "inherit_status" => {
            let command = match args.first() {
                Some(List(items)) => target(items.first()),
                _ => DYNAMIC,
            };
            note("EXEC", command)
        }
        "exit" => match args.first() {
            Some(Int(n)) => note("EXIT", &n.to_string()),
            _ => note("EXIT", DYNAMIC),
        },
        "read_line" => note("INPUT", "stdin"),
        "print" | "write_stdout" => note("OUTPUT", "stdout"),
        "eprint" => note("OUTPUT", "stderr"),
        "is_terminal" => note("TERMINAL", first),
        "terminal_event" => note("TERMINAL", "event"),
        "env" | "env_optional" => note("ENV", first),
        "env_config" | "cli" => {
            let schema = expr
                .ty
                .strip_prefix("Result<")
                .and_then(|ty| ty.strip_suffix('>'));
            let Some(TypeDecl {
                kind: TypeKind::Record(fields),
                ..
            }) = plan
                .module
                .types
                .iter()
                .find(|ty| Some(ty.name.text.as_str()) == schema)
            else {
                return Err(error(&id.span, "expected record type"));
            };
            if name == "env_config" {
                for (field, _) in fields {
                    note("ENV", &field.text)
                }
            } else if let Some(argv) = plan.args {
                return cli(plan.module, fields, argv).map_err(|message| error(&id.span, message));
            }
        }
        "read_file" | "list_dir" | "walk_files" | "path_exists" | "is_dir" | "is_file"
        | "sha256_sri" => note("READ", first),
        "write_file" => note("WRITE", first),
        "make_dir_all" | "create_dir_all" => note("MKDIR", first),
        "install_executable" => {
            note("READ", first);
            note("INSTALL", second)
        }
        "path_join" => {
            if let [Text(base), Text(child)] = args {
                return Ok(Text(
                    std::path::Path::new(base).join(child).display().to_string(),
                ));
            }
        }
        "http_get" => note("GET", sites::origin(first)),
        "http_pages" => note("GET PAGES", sites::origin(first)),
        "http_post" | "http_post_response" => note("POST", sites::origin(first)),
        "http_download" => {
            note("GET", sites::origin(first));
            note("WRITE", second)
        }
        "http_request" => {
            let method = match first {
                "GET" | "POST" | "PATCH" | "PUT" | "DELETE" => first,
                _ => "HTTP",
            };
            note(method, sites::origin(second))
        }
        _ => {}
    }
    Ok(Unknown)
}

fn cli(module: &Module, fields: &[(Token, Token)], args: &[String]) -> Result<Fact, String> {
    let mut record = BTreeMap::new();
    let field = |key: &str| {
        fields
            .iter()
            .find(|(id, _)| id.text == key)
            .map(|(_, ty)| ty.text.as_str())
    };
    let mut args = args.iter();
    if let Some(ty) = field("command") {
        let cmd = args
            .next()
            .filter(|s| !s.starts_with('-'))
            .ok_or("missing subcommand")?;
        record.insert("command".into(), cli_value(module, ty, cmd, "subcommand")?);
    }
    while let Some(flag) = args.next() {
        let key = flag.strip_prefix("--").ok_or("expected --flag value")?;
        if key == "command" {
            return Err("expected subcommand before flags".into());
        }
        let ty = field(key).ok_or_else(|| format!("unknown flag: {flag}"))?;
        if record.contains_key(key) {
            return Err(format!("duplicate flag: {flag}"));
        }
        let value = if ty == "Bool" {
            Bool(true)
        } else {
            let raw = args
                .next()
                .filter(|s| !s.starts_with("--"))
                .ok_or_else(|| format!("missing value for {flag}"))?;
            cli_value(module, ty, raw, flag)?
        };
        record.insert(key.to_owned(), value);
    }
    for (name, ty) in fields {
        if !record.contains_key(&name.text) {
            if ty.text != "Bool" {
                return Err(format!("missing flag: --{}", name.text));
            }
            record.insert(name.text.clone(), Bool(false));
        }
    }
    Ok(Record(Rc::new(record)))
}

fn cli_value(module: &Module, ty: &str, raw: &str, label: &str) -> Result<Fact, String> {
    match ty {
        "IpAddress" if raw.parse::<std::net::Ipv4Addr>().is_err() => {
            Err(format!("expected IPv4 address for {label}"))
        }
        "String" | "IpAddress" => Ok(Text(raw.to_owned())),
        _ => {
            if let Some(TypeDecl {
                kind: TypeKind::Enum(tags),
                ..
            }) = module.types.iter().find(|t| t.name.text == ty)
                && let Some((tag, _)) = tags
                    .iter()
                    .find(|(tag, _)| tag.text.rsplit([':', '.']).next() == Some(raw))
            {
                return Ok(Variant(tag.text.clone(), None));
            }
            Err(format!("expected {ty} variant for {label}"))
        }
    }
}
