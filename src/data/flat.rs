use super::{Decoded, Fields, inner, json::Node};
use crate::model::Value;
use std::{
    collections::{BTreeMap, HashSet},
    net::Ipv4Addr,
};

fn known(fields: &Fields, key: &str) -> bool {
    fields.iter().any(|(name, _)| name.text == key)
}

fn header<'a>(line: &'a str, fields: &Fields) -> Result<Vec<&'a str>, String> {
    let mut seen = HashSet::new();
    let keys: Vec<_> = line.split(',').collect();
    for &key in &keys {
        if !known(fields, key) {
            return Err(format!("unknown CSV column: {key}"));
        }
        if !seen.insert(key) {
            return Err(format!("duplicate CSV column: {key}"));
        }
    }
    for (name, ty) in fields {
        if inner(&ty.text, "Option").is_none() && !seen.contains(name.text.as_str()) {
            return Err(format!("missing CSV column: {}", name.text));
        }
    }
    Ok(keys)
}

pub(super) fn csv(
    source: &str,
    fields: &Fields,
    decode: impl Fn(BTreeMap<String, Node>, usize) -> Decoded,
) -> Decoded {
    if source.contains('"') {
        return Err("quoted CSV fields are unsupported".into());
    }
    let mut lines = source.lines();
    let first = lines
        .next()
        .filter(|s| !s.is_empty())
        .ok_or("expected CSV header")?;
    let keys = header(first, fields)?;
    let mut rows = Vec::new();
    for (line, i) in lines.zip(2..) {
        let cells: Vec<_> = line.split(',').collect();
        if cells.len() != keys.len() {
            return Err(format!("expected {} CSV columns on line {i}", keys.len()));
        }
        let obj = keys
            .iter()
            .zip(cells)
            .map(|(&key, cell)| (key.to_owned(), Node::String(cell.to_owned())))
            .collect();
        rows.push(decode(obj, i)?);
    }
    Ok(Value::List(rows))
}

fn string(raw: &str, yaml: bool) -> Option<String> {
    if raw.starts_with('"') && !raw.contains('\\') {
        return serde_json::from_str(raw).ok();
    }
    if !yaml
        || matches!(
            raw,
            "null" | "Null" | "NULL" | "true" | "True" | "TRUE" | "false" | "False" | "FALSE"
        )
    {
        return None;
    }
    let first = raw.as_bytes().first()?;
    if !first.is_ascii_alphabetic() && *first != b'_' && raw.parse::<Ipv4Addr>().is_err() {
        return None;
    }
    raw.bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b' '))
        .then(|| raw.to_owned())
}

pub(super) fn config(
    source: &str,
    fields: &Fields,
    yaml: bool,
) -> Result<BTreeMap<String, Node>, String> {
    let mut obj = BTreeMap::new();
    let sep = if yaml { ':' } else { '=' };
    for (original, i) in source.lines().zip(1..) {
        let line = original.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if yaml && !original.starts_with(line) {
            return Err(format!("unsupported YAML indentation on line {i}"));
        }
        let (key, raw) = line
            .split_once(sep)
            .ok_or_else(|| format!("expected key{sep} value on line {i}"))?;
        let key = key.trim();
        if !known(fields, key) {
            return Err(format!("unknown or unsupported key on line {i}"));
        }
        if obj.contains_key(key) {
            return Err(format!("duplicate key {key} on line {i}"));
        }
        if yaml && !raw.starts_with(' ') {
            return Err(format!("expected space after ':' on line {i}"));
        }
        let text=string(raw.trim(),yaml).ok_or_else(||format!("unsupported value for {key} on line {i}; use a double-quoted string without escapes"))?;
        obj.insert(key.to_owned(), Node::String(text));
    }
    Ok(obj)
}
