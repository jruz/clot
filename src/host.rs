use crate::model::*;
use crate::runtime::Runtime;
use std::io::{self, Write};

pub fn call(
    module: &Module,
    expr: &Expr,
    name: &str,
    args: Vec<Value>,
    runtime: &mut Runtime,
) -> Outcome {
    let external = module
        .externs
        .iter()
        .any(|id| id.text == name && id.span.file == expr.span.file);
    let capability = if external {
        Some("process")
    } else {
        crate::effects::capability(name)
    };
    if !runtime.testing && !runtime.allowed.contains("*") && capability.is_some() {
        return Err(error(&expr.span, format!("effect not granted: {name}")).into());
    }
    if external
        || matches!(
            name,
            "exec" | "inherit" | "inherit_status" | "capture" | "capture_in"
        )
    {
        return crate::process::call(module, expr, name, args, runtime);
    }
    if capability == Some("http") {
        return crate::http::call(module, expr, name, args, runtime);
    }
    match (name, args.as_slice()) {
        ("exit", [Value::Int(code)]) => {
            let code = u8::try_from(*code)
                .map_err(|_| error(&expr.span, "expected an exit status from 0 to 255"))?;
            Err(Failure::Exit(code))
        }
        ("read_line", []) => read_line(&expr.span),
        ("print" | "write_stdout" | "eprint", [Value::Text(text)]) => {
            output(&expr.span, name, text)
        }
        _ => crate::system::call(module, expr, name, args, runtime),
    }
}

fn read_line(span: &Span) -> Outcome {
    let mut line = String::new();
    if io::stdin()
        .read_line(&mut line)
        .map_err(|_| error(span, "cannot read input"))?
        == 0
    {
        return Err(error(span, "expected a line of text").into());
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(Value::Text(line))
}

fn output(span: &Span, name: &str, text: &str) -> Outcome {
    match name {
        "print" => writeln!(io::stdout().lock(), "{text}"),
        "eprint" => io::stderr().write_all(text.as_bytes()),
        _ => io::stdout().write_all(text.as_bytes()),
    }
    .map_err(|_| error(span, "cannot write output"))?;
    Ok(Value::Unit)
}
