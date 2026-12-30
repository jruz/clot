use crate::model::{Checked, Module, Span, TypeKind, Value, error};
use serde_json::Value as Json;
use std::net::Ipv4Addr;

/// Check a host call before passing any arguments to the evaluator.
pub fn validate(module: &Module, name: &str, args: &[Value]) -> Checked<()> {
    let function = module
        .functions
        .iter()
        .find(|f| f.name.text == name && !name.contains(':') && (f.public || name == "main"))
        .ok_or_else(|| error(&Span::default(), format!("unknown public function: {name}")))?;
    if function.body.is_none() {
        return Err(error(
            &function.name.span,
            format!("missing implementation for {name}"),
        ));
    }
    let effects = crate::effects::required(module, name);
    if !effects.is_empty() {
        return Err(error(
            &function.name.span,
            format!(
                "embedded calls must be pure; {name} requires {}",
                effects.join(", ")
            ),
        ));
    }
    if function.params.len() != args.len() {
        return Err(error(
            &function.name.span,
            format!(
                "{name} expects {} arguments, got {}",
                function.params.len(),
                args.len()
            ),
        ));
    }
    for (param, value) in function.params.iter().zip(args) {
        if !accepts(module, &param.ty.text, value) {
            return Err(error(
                &param.ty.span,
                format!(
                    "expected {} for argument {}",
                    param.ty.text, param.name.text
                ),
            ));
        }
    }
    Ok(())
}

fn kind<'a>(module: &'a Module, ty: &str) -> Option<&'a TypeKind> {
    module
        .types
        .iter()
        .find(|t| t.name.text == ty)
        .map(|t| &t.kind)
}

fn inner<'a>(ty: &'a str, prefix: &str) -> Option<&'a str> {
    ty.strip_prefix(prefix)?.strip_suffix('>')
}

fn valid_text(module: &Module, ty: &str, text: &str) -> bool {
    match kind(module, ty) {
        Some(TypeKind::Newtype { ipv4 }) => !ipv4 || text.parse::<Ipv4Addr>().is_ok(),
        _ => ty == "String",
    }
}

fn accepts(module: &Module, ty: &str, value: &Value) -> bool {
    match value {
        Value::Text(text) => valid_text(module, ty, text),
        Value::Int(_) => matches!(ty, "Int" | "Number"),
        Value::Number(s) => s
            .parse::<serde_json::Number>()
            .is_ok_and(|n| ty == "Number" || (ty == "Int" && !n.is_f64())),
        Value::Bool(_) => ty == "Bool",
        Value::List(items) => {
            inner(ty, "List<").is_some_and(|item| items.iter().all(|v| accepts(module, item, v)))
        }
        Value::Record(record) => {
            let Some(TypeKind::Record(fields)) = kind(module, ty) else {
                return false;
            };
            fields.len() == record.len()
                && fields.iter().all(|(key, field)| {
                    record
                        .get(&key.text)
                        .is_some_and(|v| accepts(module, &field.text, v))
                })
        }
        Value::Variant(tag, payload) => {
            if let Some(item) = inner(ty, "Option<") {
                return match (tag.as_str(), payload) {
                    ("None", None) => true,
                    ("Some", Some(v)) => accepts(module, item, v),
                    _ => false,
                };
            }
            let Some(TypeKind::Enum(tags)) = kind(module, ty) else {
                return false;
            };
            tags.iter().any(|(id, expected)| {
                id.text == *tag
                    && match (expected, payload) {
                        (None, None) => true,
                        (Some(t), Some(v)) => accepts(module, &t.text, v),
                        _ => false,
                    }
            })
        }
        Value::Unit | Value::Err(..) => false,
    }
}

/// Decode JSON against a checked Clot type, projecting records onto declared fields.
pub fn decode(module: &Module, ty: &str, input: &Json) -> Checked<Value> {
    decode_at(module, ty, input, ty)
}

fn decode_at(module: &Module, ty: &str, input: &Json, path: &str) -> Checked<Value> {
    let expected = || error(&Span::default(), format!("expected {ty} at {path}"));
    if let Some(item) = inner(ty, "Option<") {
        if input.is_null() {
            return Ok(Value::Variant("None".into(), None));
        }
        let value = decode_at(module, item, input, path)?;
        return Ok(Value::Variant("Some".into(), Some(Box::new(value))));
    }
    if let Some(item) = inner(ty, "List<") {
        let items = input.as_array().ok_or_else(expected)?;
        return items
            .iter()
            .enumerate()
            .map(|(i, v)| decode_at(module, item, v, &format!("{path}[{i}]")))
            .collect::<Checked<_>>()
            .map(Value::List);
    }
    if let Some(TypeKind::Record(fields)) = kind(module, ty) {
        let object = input.as_object().ok_or_else(expected)?;
        let mut record = std::collections::BTreeMap::new();
        for (key, field) in fields {
            let path = format!("{path}.{}", key.text);
            let child = match object.get(&key.text) {
                Some(child) => child,
                None if inner(&field.text, "Option<").is_some() => &Json::Null,
                None => return Err(error(&key.span, format!("missing field: {path}"))),
            };
            record.insert(
                key.text.clone(),
                decode_at(module, &field.text, child, &path)?,
            );
        }
        return Ok(Value::Record(record));
    }
    match input {
        Json::Bool(b) if ty == "Bool" => Ok(Value::Bool(*b)),
        Json::String(s) if valid_text(module, ty, s) => Ok(Value::Text(s.clone())),
        Json::Number(n) if ty == "Int" && !n.is_f64() => Ok(match n.as_u64() {
            Some(i) => Value::Int(i),
            None => Value::Number(n.to_string()),
        }),
        Json::Number(n) if ty == "Number" => Ok(Value::Number(n.to_string())),
        _ => Err(expected()),
    }
}

/// Encode JSON-compatible Clot values, propagating policy errors as diagnostics.
pub fn encode(value: &Value) -> Checked<Json> {
    match value {
        Value::Bool(v) => Ok(Json::Bool(*v)),
        Value::Int(v) => Ok(Json::from(*v)),
        Value::Number(s) => s
            .parse()
            .map(Json::Number)
            .map_err(|_| error(&Span::default(), "invalid JSON number")),
        Value::Text(s) => Ok(Json::String(s.clone())),
        Value::List(items) => items
            .iter()
            .map(encode)
            .collect::<Checked<_>>()
            .map(Json::Array),
        Value::Record(fields) => fields
            .iter()
            .map(|(k, v)| Ok((k.clone(), encode(v)?)))
            .collect::<Checked<_>>()
            .map(Json::Object),
        Value::Variant(tag, None) if tag == "None" => Ok(Json::Null),
        Value::Variant(tag, Some(item)) if tag == "Some" => encode(item),
        Value::Err(d, _) => Err(d.clone()),
        _ => Err(error(&Span::default(), "expected a JSON value")),
    }
}
