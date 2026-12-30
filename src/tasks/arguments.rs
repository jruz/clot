use crate::model::*;
use std::{collections::BTreeMap, net::Ipv4Addr};

pub(super) fn base(ty: &str) -> &str {
    ty.strip_prefix("List<")
        .or_else(|| ty.strip_prefix("Option<"))
        .and_then(|inner| inner.strip_suffix('>'))
        .unwrap_or(ty)
}

pub(super) fn optional(p: &Parameter) -> bool {
    p.ty.text.starts_with("Option<")
        || p.ty.text.starts_with("List<")
        || (p.flag.is_some() && p.ty.text == "Bool")
}

pub(super) fn source_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn scalar(module: &Module, p: &Parameter, raw: &str) -> Checked<Value> {
    let ty = base(&p.ty.text);
    let invalid = || error(&p.name.span, format!("expected {ty} for {}", p.name.text));
    match ty {
        "String" => return Ok(Value::Text(raw.into())),
        "Bool" => {
            return serde_json::from_str(raw)
                .map(Value::Bool)
                .map_err(|_| invalid());
        }
        "Int" | "Number" => {
            let _: serde_json::Number = serde_json::from_str(raw).map_err(|_| invalid())?;
            let number = raw.trim();
            if ty == "Int" {
                if number.contains(['.', 'E', 'e']) {
                    return Err(invalid());
                }
                if let Ok(n) = number.parse() {
                    return Ok(Value::Int(n));
                }
            }
            return Ok(Value::Number(number.into()));
        }
        _ => {}
    }
    let kind = module
        .types
        .iter()
        .find(|t| t.name.text == ty)
        .map(|t| &t.kind);
    match kind {
        Some(TypeKind::Newtype { ipv4 }) if !ipv4 || raw.parse::<Ipv4Addr>().is_ok() => {
            Ok(Value::Text(raw.into()))
        }
        None if ty == "IpAddress" && raw.parse::<Ipv4Addr>().is_ok() => Ok(Value::Text(raw.into())),
        Some(TypeKind::Enum(variants)) => {
            let (tag, payload) = variants
                .iter()
                .find(|(t, _)| source_name(&t.text) == raw)
                .ok_or_else(invalid)?;
            if payload.is_some() {
                return Err(error(&p.name.span, "expected a plain enum variant"));
            }
            Ok(Value::Variant(tag.text.clone(), None))
        }
        _ => Err(invalid()),
    }
}

fn value(module: &Module, p: &Parameter, values: Vec<&str>) -> Checked<Value> {
    let parse = |raw| scalar(module, p, raw);
    if p.ty.text.starts_with("List<") {
        return values
            .into_iter()
            .map(parse)
            .collect::<Checked<_>>()
            .map(Value::List);
    }
    let label = p.flag.as_ref().unwrap_or(&p.name.text);
    if values.len() > 1 {
        return Err(error(&p.name.span, format!("duplicate argument: {label}")));
    }
    let item = values.first().copied();
    if p.ty.text.starts_with("Option<") {
        return match item {
            Some(raw) => Ok(Value::Variant("Some".into(), Some(Box::new(parse(raw)?)))),
            None => Ok(Value::Variant("None".into(), None)),
        };
    }
    if p.flag.is_some() && p.ty.text == "Bool" {
        return Ok(Value::Bool(item.is_some()));
    }
    parse(item.ok_or_else(|| error(&p.name.span, format!("missing argument: {label}")))?)
}

fn flags(params: &[Parameter]) -> Checked<BTreeMap<&str, usize>> {
    let mut flags = BTreeMap::new();
    let mut last = false;
    for (i, p) in params.iter().enumerate() {
        if p.flag.is_none() {
            if last {
                return Err(error(
                    &p.name.span,
                    "optional or repeated positional argument must come last",
                ));
            }
            last = optional(p);
        }
        for flag in p.flag.iter().chain(&p.short) {
            flags.insert(flag.as_str(), i);
        }
    }
    Ok(flags)
}

pub(super) fn bind(module: &Module, f: &Function, args: &[String]) -> Checked<Vec<Value>> {
    let flags = flags(&f.params)?;
    let mut slots = vec![Vec::new(); f.params.len()];
    let mut positionals = f
        .params
        .iter()
        .enumerate()
        .filter(|(_, p)| p.flag.is_none())
        .peekable();
    let mut positional = f.raw;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if !positional && arg == "--" {
            positional = true;
            continue;
        }
        if let Some(&(i, p)) = positionals.peek()
            && p.rest
            && (positional || !flags.contains_key(arg))
        {
            slots[i].push(arg);
            slots[i].extend(args);
            break;
        }
        if !positional
            && arg.starts_with('-')
            && arg.as_bytes().get(1).is_some_and(|c| !c.is_ascii_digit())
        {
            let &index = flags
                .get(arg)
                .ok_or_else(|| error(&f.name.span, format!("unknown flag: {arg}")))?;
            let raw = if f.params[index].ty.text == "Bool" {
                "true"
            } else {
                args.next()
                    .filter(|s| !s.starts_with("--") && !flags.contains_key(s))
                    .ok_or_else(|| error(&f.name.span, format!("missing value for {arg}")))?
            };
            slots[index].push(raw);
            continue;
        }
        let &(i, p) = positionals
            .peek()
            .ok_or_else(|| error(&f.name.span, "unexpected positional argument"))?;
        slots[i].push(arg);
        if !p.ty.text.starts_with("List<") {
            positionals.next();
        }
    }
    f.params
        .iter()
        .zip(slots)
        .map(|(p, values)| value(module, p, values))
        .collect()
}
