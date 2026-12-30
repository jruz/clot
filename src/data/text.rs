use crate::model::{Checked, Span, Value, error};
use std::collections::HashSet;

pub(super) fn apply(name: &str, input: Value, args: &[Value], span: &Span) -> Checked<Value> {
    let value = match (name, input, args) {
        ("length", Value::List(items), []) => Value::Int(items.len() as u64),
        ("join", Value::List(items), [Value::Text(sep)]) => {
            Value::Text(parts(items, span)?.join(sep))
        }
        ("sort", Value::List(items), []) => {
            let mut parts = parts(items, span)?;
            parts.sort_unstable();
            Value::List(parts.into_iter().map(Value::Text).collect())
        }
        ("unique", Value::List(items), []) => {
            let mut seen = HashSet::new();
            let parts = parts(items, span)?;
            let unique = parts
                .iter()
                .filter(|s| seen.insert(*s))
                .cloned()
                .map(Value::Text);
            Value::List(unique.collect())
        }
        ("trim", Value::Text(s), []) => Value::Text(s.trim().to_owned()),
        ("lowercase", Value::Text(s), []) => Value::Text(s.to_ascii_lowercase()),
        ("contains", Value::Text(s), [Value::Text(p)]) => Value::Bool(s.contains(p)),
        ("starts_with", Value::Text(s), [Value::Text(p)]) => Value::Bool(s.starts_with(p)),
        ("ends_with", Value::Text(s), [Value::Text(p)]) => Value::Bool(s.ends_with(p)),
        ("replace", Value::Text(s), [Value::Text(p), Value::Text(r)]) => {
            Value::Text(s.replace(p, r))
        }
        ("split", Value::Text(s), [Value::Text(p)]) => {
            Value::List(s.split(p).map(|part| Value::Text(part.into())).collect())
        }
        ("regex_captures", Value::Text(s), [Value::Text(p)]) => {
            super::result(span, super::pattern::captures(&s, p))
        }
        _ => {
            return Err(error(
                span,
                format!("invalid pipeline stage or arguments: {name}"),
            ));
        }
    };
    Ok(value)
}

fn parts(items: Vec<Value>, span: &Span) -> Checked<Vec<String>> {
    items
        .into_iter()
        .map(|item| match item {
            Value::Text(s) => Ok(s),
            _ => Err(error(span, "expected text")),
        })
        .collect()
}
