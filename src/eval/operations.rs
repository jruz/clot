use super::{Frame, eval, variant};
use crate::model::*;
use crate::runtime::Runtime;
use std::net::Ipv4Addr;

pub(super) fn builtin(
    module: &Module,
    expr: &Expr,
    id: &Token,
    mut args: Vec<Value>,
    runtime: &mut Runtime,
) -> Outcome {
    let name = id.text.as_str();
    if variant(module, name) {
        return Ok(Value::Variant(name.to_owned(), args.pop().map(Box::new)));
    }
    if module
        .types
        .iter()
        .any(|ty| ty.name.text == name && matches!(ty.kind, TypeKind::Newtype { .. }))
    {
        return args
            .pop()
            .ok_or_else(|| error(&id.span, "expected text").into());
    }
    if name.ends_with(".parse") {
        let Some(Value::Text(s)) = args.pop() else {
            return Err(error(&id.span, "expected text").into());
        };
        return Ok(if s.parse::<Ipv4Addr>().is_ok() {
            Value::Text(s)
        } else {
            Value::Err(error(&id.span, "invalid IPv4 address"), 1)
        });
    }
    if !matches!(expr.kind, Kind::Stage(..))
        || matches!(name, "print" | "eprint" | "write_stdout" | "exit")
    {
        return crate::host::call(module, expr, name, args, runtime);
    }
    let mut args = args.into_iter();
    let input = args
        .next()
        .ok_or_else(|| error(&id.span, "missing pipeline input"))?;
    match (name, input) {
        ("fail", Value::Text(message)) => Err(Failure::Raised(error(&id.span, message), 1)),
        ("lines", Value::Text(s)) => Ok(strings(s.lines())),
        ("words", Value::Text(s)) => Ok(strings(s.split_whitespace())),
        ("first" | "last", Value::List(items)) => {
            let mut items = items.into_iter();
            let value = if name == "last" {
                items.next_back()
            } else {
                items.next()
            };
            Ok(value.unwrap_or_else(|| Value::Err(error(&id.span, "empty list"), 1)))
        }
        (_, input) => crate::data::stage(module, expr, name, input, args.collect()),
    }
}

fn strings<'a>(parts: impl Iterator<Item = &'a str>) -> Value {
    Value::List(parts.map(|part| Value::Text(part.to_owned())).collect())
}

fn integer(span: &Span, value: Value) -> Checked<String> {
    match value {
        Value::Int(n) => Ok(n.to_string()),
        Value::Number(s) if s == "-0" => Ok("0".into()),
        Value::Number(s) => Ok(s),
        _ => Err(error(span, "expected Int")),
    }
}

pub(super) fn compare(span: &Span, op: &str, a: Value, b: Value) -> Outcome {
    match op {
        "==" => Ok(Value::Bool(a == b)),
        "!=" => Ok(Value::Bool(a != b)),
        "<" | ">" => {
            let x = integer(span, a)?;
            let y = integer(span, b)?;
            let order = match (x.starts_with('-'), y.starts_with('-')) {
                (true, true) => (y.len(), y).cmp(&(x.len(), x)),
                (false, false) => (x.len(), x).cmp(&(y.len(), y)),
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
            };
            Ok(Value::Bool(if op == "<" {
                order.is_lt()
            } else {
                order.is_gt()
            }))
        }
        _ => Err(error(span, "unknown comparison").into()),
    }
}

pub(super) fn list(frame: &mut Frame, items: &[(bool, Expr)], runtime: &mut Runtime) -> Outcome {
    let mut result = Vec::with_capacity(items.len());
    for (spread, item) in items {
        let value = eval(frame, item, runtime)?;
        if *spread {
            let Value::List(values) = value else {
                return Err(error(&item.span, "expected list").into());
            };
            result.extend(values);
        } else {
            result.push(value)
        }
    }
    Ok(Value::List(result))
}

fn jobs(expr: &Expr, value: Value) -> Checked<usize> {
    let count = match value {
        Value::Int(n) => usize::try_from(n).ok(),
        Value::Text(s) if s.bytes().all(|c| c.is_ascii_digit()) => s.parse().ok(),
        _ => None,
    };
    match count {
        None => Err(error(&expr.span, "expected a positive integer job count")),
        Some(0) => Err(error(&expr.span, "job count must be positive")),
        Some(n) => Ok(n),
    }
}

pub(super) fn transform(
    frame: &mut Frame,
    items: Vec<Value>,
    param: &Token,
    body: &Expr,
    filter: bool,
    parallel: Option<&Parallel>,
    runtime: &mut Runtime,
) -> Outcome {
    if let Some(options) = parallel {
        let count = jobs(&options.jobs, eval(frame, &options.jobs, runtime)?)?;
        return crate::parallel::map(
            items,
            count,
            options.timeout_ms,
            options.settled,
            runtime,
            |item, job| {
                let mut scope = Frame {
                    locals: frame.locals.clone(),
                    ..*frame
                };
                scope.locals.insert(param.text.clone(), item);
                eval(&mut scope, body, job)
            },
        );
    }
    let mut scope = Frame {
        locals: frame.locals.clone(),
        ..*frame
    };
    let mut output = Vec::with_capacity(items.len());
    for item in items {
        scope.locals.insert(param.text.clone(), item);
        let result = eval(&mut scope, body, runtime)?;
        if !filter {
            output.push(result);
            continue;
        }
        match result {
            Value::Bool(true) => output.push(
                scope
                    .locals
                    .remove(&param.text)
                    .ok_or_else(|| error(&param.span, "missing filter binding"))?,
            ),
            Value::Bool(false) => {}
            _ => return Err(error(&param.span, "expected Bool").into()),
        }
    }
    Ok(Value::List(output))
}
