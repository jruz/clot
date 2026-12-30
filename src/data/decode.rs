use super::{
    Decoded, Fields, flat, inner,
    json::{self, Node},
    kind,
};
use crate::model::{Module, TypeKind, Value};
use std::{collections::BTreeMap, net::Ipv4Addr};

pub(super) fn input(module: &Module, format: &str, source: &str, ty: &str) -> Decoded {
    match format {
        "json" => value(module, json::parse(source).ok_or("invalid JSON")?, ty, ty),
        "jsonl" | "csv" => {
            let item = inner(ty, "List").ok_or_else(|| format!("expected List<T>, found {ty}"))?;
            if format == "csv" {
                let fields = fields(module, item)?;
                return flat::csv(source, fields, |obj, i| {
                    record(module, obj, fields, &format!("line {i}: {item}"))
                });
            }
            source
                .lines()
                .zip(1..)
                .map(|(line, i)| {
                    let node =
                        json::parse(line).ok_or_else(|| format!("invalid JSON on line {i}"))?;
                    value(module, node, item, &format!("line {i}: {item}"))
                })
                .collect::<Result<_, _>>()
                .map(Value::List)
        }
        "yaml" | "toml" => {
            let fields = fields(module, ty)?;
            let obj = flat::config(source, fields, format == "yaml")?;
            record(module, obj, fields, ty)
        }
        _ => Err("expected json, toml, yaml, csv or jsonl".into()),
    }
}

fn fields<'a>(module: &'a Module, ty: &str) -> Result<&'a Fields, String> {
    match kind(module, ty) {
        Some(TypeKind::Record(fields)) => Ok(fields),
        _ => Err(format!("expected record: {ty}")),
    }
}

fn absent() -> Value {
    Value::Variant("None".into(), None)
}

fn value(module: &Module, node: Node, ty: &str, path: &str) -> Decoded {
    if let Some(item) = inner(ty, "Option") {
        if matches!(node, Node::Null) {
            return Ok(absent());
        }
        let payload = value(module, node, item, path)?;
        return Ok(Value::Variant("Some".into(), Some(Box::new(payload))));
    }
    if let Some(item) = inner(ty, "List") {
        let Node::Array(items) = node else {
            return Err(format!("expected array at {path}"));
        };
        return items
            .into_iter()
            .enumerate()
            .map(|(i, node)| value(module, node, item, &format!("{path}[{i}]")))
            .collect::<Result<_, _>>()
            .map(Value::List);
    }
    match (ty, node) {
        ("Bool", Node::Bool(b)) => Ok(Value::Bool(b)),
        ("Bool", _) => Err(format!("expected boolean at {path}")),
        ("Int", Node::Number(n)) if n.contains(['.', 'e', 'E']) => {
            Err(format!("expected integer at {path}"))
        }
        ("Int", Node::Number(n)) => Ok(match n.parse() {
            Ok(i) => Value::Int(i),
            Err(_) => Value::Number(n),
        }),
        ("Number", Node::Number(n)) => Ok(Value::Number(n)),
        ("Int" | "Number", _) => Err(format!("expected {ty} at {path}")),
        (_, node) => named(module, node, ty, path),
    }
}

fn named(module: &Module, node: Node, ty: &str, path: &str) -> Decoded {
    let declaration = kind(module, ty);
    if let Some(TypeKind::Record(fields)) = declaration {
        let Node::Object(obj) = node else {
            return Err(format!("expected object at {path}"));
        };
        return record(module, obj, fields, path);
    }
    let Node::String(text) = node else {
        return Err(format!("expected string at {path}"));
    };
    if matches!(declaration, Some(TypeKind::Newtype { ipv4: true }))
        && text.parse::<Ipv4Addr>().is_err()
    {
        return Err(format!("invalid IPv4 address at {path}"));
    }
    Ok(Value::Text(text))
}

fn record(
    module: &Module,
    mut obj: BTreeMap<String, Node>,
    fields: &Fields,
    path: &str,
) -> Decoded {
    let mut result = BTreeMap::new();
    for (key, ty) in fields {
        let field = format!("{path}.{}", key.text);
        let child = match obj.remove(&key.text) {
            Some(node) => value(module, node, &ty.text, &field)?,
            None if inner(&ty.text, "Option").is_some() => absent(),
            None => return Err(format!("missing field: {field}")),
        };
        result.insert(key.text.clone(), child);
    }
    Ok(Value::Record(result))
}
