use super::*;
use declarations::kind;

pub(super) fn binding(ctx: &Context, scope: &Scope, id: &Token) -> Checked<String> {
    if let Some(ty) = scope.locals.get(&id.text) {
        return Ok(ty.clone());
    }
    if let Some((owner, payload)) = ctx.variants.get(&id.text) {
        if payload.is_some() {
            return Err(error(&id.span, "expected variant argument"));
        }
        return Ok(owner.clone());
    }
    Err(error(
        &id.span,
        format!("unknown binding or undeclared command: {}", id.text),
    ))
}

pub(super) fn arity(id: &Token, count: usize, wanted: usize) -> Checked<()> {
    if count != wanted {
        return Err(error(
            &id.span,
            format!("{}: expected {wanted} arguments, found {count}", id.text),
        ));
    }
    Ok(())
}

fn arguments(
    ctx: &mut Context,
    scope: &mut Scope,
    id: &Token,
    args: &mut [Expr],
    params: &[impl AsRef<str>],
) -> Checked<()> {
    arity(id, args.len(), params.len())?;
    for (arg, ty) in args.iter_mut().zip(params) {
        expected(ctx, scope, arg, ty.as_ref())?;
    }
    Ok(())
}

fn unknown(id: &Token) -> Diagnostic {
    error(&id.span, format!("unknown function: {}", id.text))
}

fn parser<'a>(ctx: &Context, name: &'a str) -> Option<&'a str> {
    let ty = name.strip_suffix(".parse")?;
    matches!(kind(ctx, ty), Some(TypeKind::Newtype { ipv4: true })).then_some(ty)
}

pub(super) fn ipv4(span: &Span, value: &str) -> Checked<()> {
    if value.parse::<std::net::Ipv4Addr>().is_err() {
        return Err(error(
            span,
            format!(
                "invalid IPv4 literal: {value:?}; expected four dot-separated decimal numbers from 0 to 255 without leading zeros"
            ),
        ));
    }
    Ok(())
}

pub(super) fn call(
    ctx: &mut Context,
    scope: &mut Scope,
    id: &Token,
    args: &mut [Expr],
) -> Checked<String> {
    let name = id.text.as_str();
    if let Some(ty) = parser(ctx, name) {
        arguments(ctx, scope, id, args, &["String"])?;
        return Ok(format!("Result<{ty}>"));
    }
    if let Some(TypeKind::Newtype { ipv4: validate }) = kind(ctx, name) {
        arity(id, args.len(), 1)?;
        let Kind::Text(value) = &args[0].kind else {
            return Err(error(&args[0].span, "expected string literal"));
        };
        if *validate {
            ipv4(&args[0].span, value)?;
        }
        args[0].ty = "String".into();
        return Ok(name.into());
    }
    if let Some((owner, payload)) = ctx.variants.get(name).cloned() {
        arguments(ctx, scope, id, args, payload.as_slice())?;
        return Ok(owner);
    }
    if let Some(f) = ctx.functions.get(name) {
        let result = f
            .result
            .clone()
            .ok_or_else(|| error(&id.span, "forward call needs a declared return type"))?;
        let params = f.params.clone();
        arguments(ctx, scope, id, args, &params)?;
        return Ok(result);
    }
    if external(ctx, id) {
        for arg in args {
            expected(ctx, scope, arg, "String")?;
        }
        scope.fallible = true;
        return Ok("String".into());
    }
    match name {
        "cli" | "env_config" => configuration(ctx, id, args),
        "exec" | "inherit" | "inherit_status" | "capture" | "capture_in" => {
            process(ctx, scope, id, args)
        }
        "http_get" | "http_post" | "http_post_response" | "http_request" | "http_pages"
        | "http_download" => http(ctx, scope, id, args),
        _ => system(ctx, scope, id, args),
    }
}

fn configuration(ctx: &Context, id: &Token, args: &mut [Expr]) -> Checked<String> {
    arity(id, args.len(), 1)?;
    let Kind::Name(schema) = &args[0].kind else {
        return Err(error(&args[0].span, "expected record type"));
    };
    if id.text == "cli" {
        schemas::cli(ctx, schema)?;
    } else {
        schemas::flat(ctx, id, &schema.text)?;
    }
    args[0].ty = schema.text.clone();
    Ok(format!("Result<{}>", schema.text))
}

fn process(ctx: &mut Context, scope: &mut Scope, id: &Token, args: &mut [Expr]) -> Checked<String> {
    let name = id.text.as_str();
    let params: &[&str] = match (name, args.len()) {
        ("capture_in", 4) => &["List<String>", "String", "String", "List<String>"],
        ("capture_in", _) => &["List<String>", "String", "String"],
        (_, 3) => &["List<String>", "String", "List<String>"],
        (_, 2) => &["List<String>", "String"],
        _ => &["List<String>"],
    };
    arguments(ctx, scope, id, args, params)?;
    scope.fallible = true;
    Ok(match name {
        "inherit_status" => "Int",
        "capture" | "capture_in" => "ProcessOutput",
        _ => "String",
    }
    .into())
}

fn bound(arg: &Expr, label: &str, max: u64) -> Checked<()> {
    if matches!(arg.kind, Kind::Int(n) if (1..=max).contains(&n)) {
        return Ok(());
    }
    Err(error(
        &arg.span,
        format!("expected {label} between 1 and {max}"),
    ))
}

fn http(ctx: &mut Context, scope: &mut Scope, id: &Token, args: &mut [Expr]) -> Checked<String> {
    let mut params = vec!["String"];
    let name = id.text.as_str();
    match name {
        "http_request" => params.extend(["String", "String"]),
        "http_get" => {}
        "http_pages" => params.push("Int"),
        _ => params.push("String"),
    }
    let timed = matches!(name, "http_request" | "http_post_response");
    if timed || args.len() > params.len() {
        params.push("List<HttpHeader>");
    }
    if timed {
        params.push("Int");
    }
    arguments(ctx, scope, id, args, &params)?;
    if timed {
        bound(
            &args[args.len() - 1],
            "timeout in milliseconds",
            i32::MAX as u64,
        )?;
    }
    if name == "http_pages" {
        bound(&args[1], "page count", 100)?;
    }
    Ok(match name {
        "http_download" => "Result<HttpMetadata>",
        "http_pages" => "Result<List<HttpResponse>>",
        _ => "Result<HttpResponse>",
    }
    .into())
}

fn system(ctx: &mut Context, scope: &mut Scope, id: &Token, args: &mut [Expr]) -> Checked<String> {
    let (params, output): (&[&str], _) = match id.text.as_str() {
        "read_line" | "cpu_count" | "script_path" => (&[], "String"),
        "pid" => (&[], "Int"),
        "terminal_event" => (&[], "Result<String>"),
        "exit" => (&["Int"], "()"),
        "write_stdout" | "eprint" => (&["String"], "()"),
        "is_terminal" => (&["String"], "Bool"),
        "env_optional" => (&["String"], "Result<Option<String>>"),
        "path_join" => (&["String", "String"], "String"),
        "path_extension" => (&["String"], "String"),
        "list_dir" | "walk_files" => (&["String"], "Result<List<String>>"),
        "is_file" | "is_dir" | "path_exists" => (&["String"], "Result<Bool>"),
        "write_file" | "install_executable" => (&["String", "String"], "Result<()>"),
        "make_dir_all" | "create_dir_all" => (&["String"], "Result<()>"),
        "read_file" | "sha256_sri" | "path_parent" | "path_name" | "path_stem" | "env" => {
            (&["String"], "Result<String>")
        }
        _ => return Err(unknown(id)),
    };
    arguments(ctx, scope, id, args, params)?;
    Ok(output.into())
}

pub(super) fn stage(
    ctx: &mut Context,
    scope: &mut Scope,
    id: &Token,
    input: &mut Expr,
    args: &mut [Expr],
    target: &str,
) -> Checked<String> {
    let name = id.text.as_str();
    if let Some(f) = ctx.functions.get(name) {
        let ([param], Some(result)) = (f.params.as_slice(), f.result.clone()) else {
            return Err(error(&id.span, "expected unary function with known result"));
        };
        arity(id, args.len(), 0)?;
        let ty = param.clone();
        expected(ctx, scope, input, &ty)?;
        return Ok(result);
    }
    infer(ctx, scope, input, target)?;
    let extra: &[&str] = match name {
        "replace" => &["String", "String"],
        "contains" | "starts_with" | "ends_with" | "join" | "split" | "regex_captures" => {
            &["String"]
        }
        _ => &[],
    };
    arguments(ctx, scope, id, args, extra)?;
    let ty = &input.ty;
    match name {
        "first" | "last" | "length" => {
            let item = element(&input.span, ty)?;
            if name == "length" {
                Ok("Int".into())
            } else {
                Ok(format!("Result<{item}>"))
            }
        }
        "to json" => {
            schemas::json(ctx, &id.span, ty, &mut HashSet::new())?;
            Ok("String".into())
        }
        "join" | "sort" | "unique" => {
            require(&input.span, ty, "List<String>")?;
            Ok(if name == "join" {
                "String".into()
            } else {
                ty.clone()
            })
        }
        "exit" => {
            require(&input.span, ty, "Int")?;
            Ok("()".into())
        }
        _ => {
            require(&input.span, ty, "String")?;
            text_stage(ctx, scope, id, target)
        }
    }
}

fn text_stage(ctx: &Context, scope: &mut Scope, id: &Token, target: &str) -> Checked<String> {
    let name = id.text.as_str();
    if let Some(format) = name.strip_prefix("from ") {
        return schemas::decode(ctx, id, format, target);
    }
    if let Some(ty) = parser(ctx, name) {
        return Ok(format!("Result<{ty}>"));
    }
    Ok(match name {
        "trim" | "lowercase" | "replace" => "String",
        "fail" => {
            scope.fallible = true;
            "String"
        }
        "lines" | "words" | "split" => "List<String>",
        "starts_with" | "ends_with" | "contains" => "Bool",
        "regex_captures" => "Result<List<String>>",
        "print" | "eprint" | "write_stdout" => "()",
        _ => return Err(unknown(id)),
    }
    .into())
}
