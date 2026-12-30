use crate::model::*;
use crate::runtime::Runtime;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

fn granted(runtime: &Runtime, key: &str) -> Result<(), String> {
    if !runtime.allowed.contains(&format!("env:{key}")) {
        return Err(format!("environment access denied; pass --allow-env {key}"));
    }
    Ok(())
}

fn optional(value: Option<&String>) -> Value {
    match value {
        Some(text) => Value::Variant("Some".into(), Some(Box::new(Value::Text(text.clone())))),
        None => Value::Variant("None".into(), None),
    }
}

pub(super) fn environment(
    runtime: &Runtime,
    key: &str,
    is_optional: bool,
) -> Result<Value, String> {
    granted(runtime, key)?;
    let value = runtime.env.get(key);
    if is_optional {
        return Ok(optional(value));
    }
    value
        .cloned()
        .map(Value::Text)
        .ok_or_else(|| format!("missing environment variable: {key}"))
}

pub(super) fn record(
    module: &Module,
    expr: &Expr,
    name: &str,
    runtime: &Runtime,
) -> Result<Value, String> {
    let schema = expr
        .ty
        .strip_prefix("Result<")
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(&expr.ty);
    let Some(TypeKind::Record(fields)) = declaration(module, schema) else {
        return Err(format!("expected record: {schema}"));
    };
    if name == "cli" {
        return cli(module, fields, &runtime.args);
    }
    for (key, _) in fields {
        granted(runtime, &key.text)?;
    }
    let mut record = BTreeMap::new();
    for (field, ty) in fields {
        let key = &field.text;
        let raw = runtime.env.get(key);
        let inner = ty
            .text
            .strip_prefix("Option<")
            .and_then(|s| s.strip_suffix('>'));
        let scalar = inner.unwrap_or(&ty.text);
        if (scalar == "IpAddress"
            || matches!(
                declaration(module, scalar),
                Some(TypeKind::Newtype { ipv4: true })
            ))
            && raw.is_some_and(|s| s.parse::<Ipv4Addr>().is_err())
        {
            return Err(format!("invalid IPv4 address at environment.{key}"));
        }
        let value = if inner.is_some() {
            optional(raw)
        } else {
            Value::Text(
                raw.ok_or_else(|| format!("missing field: environment.{key}"))?
                    .clone(),
            )
        };
        record.insert(key.clone(), value);
    }
    Ok(Value::Record(record))
}

fn declaration<'a>(module: &'a Module, name: &str) -> Option<&'a TypeKind> {
    module
        .types
        .iter()
        .find(|ty| ty.name.text == name)
        .map(|ty| &ty.kind)
}

fn cli_value(module: &Module, ty: &str, raw: &str, label: &str) -> Result<Value, String> {
    match ty {
        "String" => return Ok(Value::Text(raw.into())),
        "IpAddress" => {
            return raw
                .parse::<Ipv4Addr>()
                .map(|_| Value::Text(raw.into()))
                .map_err(|_| format!("expected IPv4 address for {label}"));
        }
        _ => {}
    }
    if let Some(TypeKind::Enum(tags)) = declaration(module, ty)
        && let Some((tag, _)) = tags
            .iter()
            .find(|(t, _)| t.text.rsplit([':', '.']).next() == Some(raw))
    {
        return Ok(Value::Variant(tag.text.clone(), None));
    }
    Err(format!("expected {ty} variant for {label}"))
}

fn cli(module: &Module, fields: &[(Token, Token)], args: &[String]) -> Result<Value, String> {
    let field = |key: &str| {
        fields
            .iter()
            .find(|(k, _)| k.text == key)
            .map(|(_, ty)| ty.text.as_str())
    };
    let mut record = BTreeMap::new();
    let mut args = args.iter();
    if let Some(command) = field("command") {
        let raw = args
            .next()
            .filter(|s| !s.starts_with('-'))
            .ok_or("missing subcommand")?;
        record.insert(
            "command".into(),
            cli_value(module, command, raw, "subcommand")?,
        );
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
            Value::Bool(true)
        } else {
            let raw = args
                .next()
                .filter(|s| !s.starts_with("--"))
                .ok_or_else(|| format!("missing value for {flag}"))?;
            cli_value(module, ty, raw, flag)?
        };
        record.insert(key.into(), value);
    }
    for (field, ty) in fields {
        if record.contains_key(&field.text) {
            continue;
        }
        if ty.text != "Bool" {
            return Err(format!("missing flag: --{}", field.text));
        }
        record.insert(field.text.clone(), Value::Bool(false));
    }
    Ok(Value::Record(record))
}
