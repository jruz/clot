use crate::model::*;
use crate::{diagnostics, parser};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::net::Ipv4Addr;

enum Input<'a> {
    Line,
    Parsed,
    Address(&'a str),
}

enum Instruction<'a> {
    SkipUnless(&'a str),
    Return(&'a str),
}

struct Bytecode<'a> {
    input: Input<'a>,
    ops: Vec<Instruction<'a>>,
    calls: Vec<usize>,
}

struct Matcher<'a> {
    input: &'a str,
    output: &'a str,
    entry: usize,
}

type Enums<'a> = BTreeMap<&'a str, &'a [(Token, Option<Token>)]>;

fn declarations(module: &Module) -> Checked<(Enums<'_>, bool)> {
    if let Some(import) = module.imports.first() {
        return Err(error(&import.path.span, "imports are not supported"));
    }
    if let Some(external) = module.externs.first() {
        return Err(error(&external.span, "externs are not supported"));
    }
    if let Some(test) = module.tests.first() {
        return Err(error(&test.title.span, "tests are not supported"));
    }
    let mut has_ip = false;
    let mut enums = BTreeMap::new();
    for decl in &module.types {
        let name = &decl.name;
        let variants = match (&decl.kind, name.text.as_str()) {
            (TypeKind::Newtype { ipv4: true }, "IpAddress") if !decl.public => {
                if has_ip {
                    return Err(error(&name.span, "duplicate IpAddress"));
                }
                has_ip = true;
                continue;
            }
            (TypeKind::Enum(items), kind)
                if !decl.public && !matches!(kind, "String" | "IpAddress") =>
            {
                items
            }
            _ => {
                return Err(error(
                    &name.span,
                    "expected a plain enum or newtype IpAddress(String) where valid_ip",
                ));
            }
        };
        if variants.is_empty() {
            return Err(error(&name.span, "expected at least one enum variant"));
        }
        let mut seen = BTreeSet::new();
        for (variant, payload) in variants {
            if payload.is_some() {
                return Err(error(&variant.span, "enum payloads are not supported"));
            }
            if !seen.insert(&variant.text) {
                return Err(error(&variant.span, "duplicate variant"));
            }
        }
        if enums
            .insert(name.text.as_str(), variants.as_slice())
            .is_some()
        {
            return Err(error(&name.span, "duplicate or reserved type"));
        }
    }
    Ok((enums, has_ip))
}

fn address(span: &Span, value: &str) -> Checked<()> {
    value.parse::<Ipv4Addr>().map_err(|_| error(span, format!("invalid IPv4 literal: {value:?}; expected four dot-separated decimal numbers from 0 to 255 without leading zeros")))?;
    Ok(())
}

fn constant(enums: &Enums, ty: &str, span: &Span, value: &str, quoted: bool) -> Checked<()> {
    if let Some(items) = enums.get(ty) {
        if !quoted && items.iter().any(|(item, _)| item.text == value) {
            return Ok(());
        }
        let choices = items
            .iter()
            .map(|(item, _)| item.text.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(error(
            span,
            format!("expected {ty}, found {value}; use one of: {choices}"),
        ));
    }
    if !quoted {
        return Err(error(
            span,
            format!("expected {ty}, found {value}; use a quoted literal"),
        ));
    }
    if ty == "IpAddress" {
        address(span, value)?;
    }
    Ok(())
}

fn lower_match<'a>(
    enums: &Enums,
    matcher: &Matcher,
    expr: &'a Expr,
    arms: &'a [Arm],
    ops: &mut Vec<Instruction<'a>>,
) -> Checked<()> {
    let mut seen = BTreeSet::new();
    for arm in arms {
        let (key, quoted) = match arm.patterns.as_slice() {
            [Pattern::Text(token)] => (token, true),
            [Pattern::Name(token, None)] => (token, false),
            _ => return Err(error(&arm.body.span, "expected one constant pattern or _")),
        };
        if seen.contains(&(false, "_")) {
            return Err(error(&key.span, "unreachable match arm"));
        }
        if !seen.insert((quoted, key.text.as_str())) {
            return Err(error(&key.span, "duplicate match arm"));
        }
        if quoted || key.text != "_" {
            constant(enums, matcher.input, &key.span, &key.text, quoted)?;
            ops.push(Instruction::SkipUnless(&key.text));
        }
        let (value, quoted) = match &arm.body.kind {
            Kind::Text(value) => (value, true),
            Kind::Name(name) => (&name.text, false),
            _ => return Err(error(&arm.body.span, "expected a constant match result")),
        };
        constant(enums, matcher.output, &arm.body.span, value, quoted)?;
        ops.push(Instruction::Return(value));
    }
    if seen.contains(&(false, "_")) {
        return Ok(());
    }
    let missing = match enums.get(matcher.input) {
        Some(items) => items
            .iter()
            .map(|(item, _)| item.text.as_str())
            .find(|item| !seen.contains(&(false, item))),
        None => Some("_"),
    };
    if let Some(pattern) = missing {
        return Err(error(
            &expr.span,
            format!(
                "missing match arm: {pattern}; add '{pattern} => ...' returning {}",
                matcher.output
            ),
        ));
    }
    Ok(())
}

fn lower_function<'a>(
    f: &'a Function,
    enums: &Enums,
    has_ip: bool,
    ops: &mut Vec<Instruction<'a>>,
) -> Checked<Matcher<'a>> {
    let ([param], Some(output)) = (f.params.as_slice(), &f.output) else {
        return Err(error(
            &f.name.span,
            "expected one parameter and an explicit return type",
        ));
    };
    if param.flag.is_some() || param.short.is_some() || param.rest {
        return Err(error(&param.name.span, "expected one positional parameter"));
    }
    for ty in [&param.ty, output] {
        let name = ty.text.as_str();
        if !(name == "String" || name == "IpAddress" && has_ip || enums.contains_key(name)) {
            return Err(error(&ty.span, format!("unknown type: {name}")));
        }
    }
    let Some([expr]) = f.body.as_deref() else {
        return Err(error(&f.name.span, "expected a single match expression"));
    };
    let Kind::Match(input, arms) = &expr.kind else {
        return Err(error(&expr.span, "expected match"));
    };
    if !matches!(&input.kind, Kind::Name(name) if name.text == param.name.text) {
        return Err(error(
            &input.span,
            format!("expected '{}'", param.name.text),
        ));
    }
    let matcher = Matcher {
        input: &param.ty.text,
        output: &output.text,
        entry: ops.len(),
    };
    lower_match(enums, &matcher, expr, arms, ops)?;
    Ok(matcher)
}

fn read_line_call(expr: &Expr) -> bool {
    matches!(&expr.kind, Kind::Call(name, args) if name.text == "read_line" && args.is_empty())
}

fn source(expr: &Expr) -> Checked<Input<'_>> {
    if read_line_call(expr) {
        return Ok(Input::Line);
    }
    if let Kind::Unwrap(call) = &expr.kind
        && let Kind::Call(name, args) = &call.kind
        && name.text == "IpAddress.parse"
        && let [line] = args.as_slice()
        && read_line_call(line)
    {
        return Ok(Input::Parsed);
    }
    if let Kind::Call(name, args) = &expr.kind
        && name.text == "IpAddress"
        && let [literal] = args.as_slice()
        && let Kind::Text(ip) = &literal.kind
    {
        address(&literal.span, ip)?;
        return Ok(Input::Address(ip));
    }
    Err(error(
        &expr.span,
        "expected read_line(), IpAddress.parse(read_line())? or an IpAddress literal",
    ))
}

fn pipeline<'a>(
    main: &'a Function,
    has_ip: bool,
    functions: &BTreeMap<&str, Matcher>,
) -> Checked<(Input<'a>, Vec<usize>)> {
    let Some([expr]) = main.body.as_deref() else {
        return Err(error(&main.name.span, "expected one pipeline in main"));
    };
    let mut steps = Vec::new();
    let mut start = expr;
    while let Kind::Stage(name, input, args) = &start.kind {
        if !args.is_empty() {
            return Err(error(
                &name.span,
                "expected a stage without extra arguments",
            ));
        }
        steps.push(name);
        start = input;
    }
    let Some((sink, stages)) = steps.split_first().filter(|(name, _)| name.text == "print") else {
        return Err(error(&expr.span, "expected pipeline ending in | print"));
    };
    let input = source(start)?;
    let mut kind = match input {
        Input::Line => "String",
        _ if has_ip => "IpAddress",
        _ => return Err(error(&start.span, "undeclared IpAddress")),
    };
    let mut calls = Vec::new();
    for step in stages.iter().rev() {
        let name = step.text.as_str();
        let Some(f) = functions.get(name) else {
            let choices = functions
                .iter()
                .filter_map(|(&id, f)| (f.input == kind).then_some(id))
                .collect::<Vec<_>>();
            let hint = if choices.is_empty() {
                format!("define a function taking {kind}")
            } else {
                format!("functions accepting {kind}: {}", choices.join(", "))
            };
            return Err(error(
                &step.span,
                format!("unknown function: {name}; {hint}"),
            ));
        };
        if f.input != kind {
            return Err(error(
                &step.span,
                format!(
                    "{name}: expected {}, found {kind} from the previous pipeline stage",
                    f.input
                ),
            ));
        }
        calls.push(f.entry);
        kind = f.output;
    }
    if kind != "String" {
        return Err(error(
            &sink.span,
            format!("print expects String, found {kind}; convert {kind} to String before print"),
        ));
    }
    Ok((input, calls))
}

fn lower(module: &Module) -> Checked<Bytecode<'_>> {
    let (enums, has_ip) = declarations(module)?;
    let mut main = None;
    let mut ops = Vec::new();
    let mut functions = BTreeMap::new();
    for f in &module.functions {
        let name = f.name.text.as_str();
        if f.raw || f.public || f.needs.is_some() {
            return Err(error(&f.name.span, "expected a plain function"));
        }
        if name == "main" {
            if main.replace(f).is_some() {
                return Err(error(&f.name.span, "duplicate main"));
            }
            if !f.params.is_empty() || f.output.is_some() {
                return Err(error(&f.name.span, "expected fn main()"));
            }
        } else {
            if matches!(name, "print" | "read_line") || functions.contains_key(name) {
                return Err(error(&f.name.span, "duplicate or reserved function"));
            }
            functions.insert(name, lower_function(f, &enums, has_ip, &mut ops)?);
        }
    }
    let main = main.ok_or_else(|| error(&Span::default(), "missing main"))?;
    let (input, calls) = pipeline(main, has_ip, &functions)?;
    Ok(Bytecode { input, ops, calls })
}

pub fn subset(module: &Module) -> Checked<()> {
    lower(module).map(drop)
}

fn dispatch<'a>(code: &'a Bytecode, mut value: &'a str) -> &'a str {
    for &entry in &code.calls {
        let mut pc = entry;
        loop {
            match code.ops[pc] {
                Instruction::SkipUnless(key) => pc += if key == value { 1 } else { 2 },
                Instruction::Return(result) => {
                    value = result;
                    break;
                }
            }
        }
    }
    value
}

fn execute(code: &Bytecode) -> u8 {
    let mut line = String::new();
    let input = match code.input {
        Input::Address(ip) => ip,
        Input::Line | Input::Parsed => {
            if !matches!(io::stdin().read_line(&mut line), Ok(n) if n > 0) || line.contains('\0') {
                return 1;
            }
            if line.ends_with('\n') {
                line.pop();
                if line.ends_with('\r') {
                    line.pop();
                }
            }
            if matches!(code.input, Input::Parsed) && line.parse::<Ipv4Addr>().is_err() {
                return 1;
            }
            &line
        }
    };
    u8::from(writeln!(io::stdout().lock(), "{}", dispatch(code, input)).is_err())
}

pub fn command(args: &[String]) -> u8 {
    let [_, file] = args else {
        eprintln!("Usage: clot vm FILE");
        return 1;
    };
    let source = match std::fs::read_to_string(file) {
        Ok(source) => source,
        Err(err) => {
            eprintln!("{file}: {err}");
            return 1;
        }
    };
    match parser::parse(file, &source).and_then(|module| lower(&module).map(|code| execute(&code)))
    {
        Ok(status) => status,
        Err(mut diagnostic) => {
            if diagnostic.span.file.is_empty() {
                diagnostic.span = Span {
                    file: file.as_str().into(),
                    start: source.len(),
                    end: source.len(),
                };
            }
            diagnostic.message = format!("VM subset: {}", diagnostic.message);
            diagnostics::report(&diagnostic);
            1
        }
    }
}
