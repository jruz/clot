use super::{VERSION, hash, source, target};
use crate::graph::Definition;
use crate::model::{Checked, Function, Module, TypeKind};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub(super) struct Report {
    pub definitions: Vec<Value>,
    pub groups: Vec<Value>,
    pub keys: BTreeMap<String, String>,
}

fn short(name: &str) -> &str {
    name.rsplit(':').next().unwrap()
}
fn identity(module: &Module, ty: &str, seen: &mut HashSet<String>) -> String {
    if let Some((outer, item)) = ty.strip_suffix('>').and_then(|s| s.split_once('<')) {
        return format!("{outer}<{}>", identity(module, item, seen));
    }
    let Some(decl) = module.types.iter().find(|t| t.name.text == ty) else {
        return ty.into();
    };
    let name = if ty.starts_with("record@") {
        "record".to_owned()
    } else if ty.contains(':') {
        format!("{}::{}", decl.name.span.file, short(ty))
    } else {
        ty.into()
    };
    if !seen.insert(ty.into()) {
        return name;
    }
    let result = match &decl.kind {
        TypeKind::Newtype { ipv4 } => format!("{name}:{ipv4}"),
        TypeKind::Record(fields) => {
            let mut parts: Vec<_> = fields
                .iter()
                .map(|(key, t)| hash(json!([key.text, identity(module, &t.text, seen)])))
                .collect();
            parts.sort();
            format!("{name}:record:{}", json!(parts))
        }
        TypeKind::Enum(tags) => {
            let mut parts: Vec<_> = tags
                .iter()
                .map(|(tag, payload)| {
                    let item = payload
                        .as_ref()
                        .map(|t| identity(module, &t.text, seen))
                        .unwrap_or_default();
                    hash(json!([short(&tag.text), item]))
                })
                .collect();
            parts.sort();
            format!("{name}:enum:{}", json!(parts))
        }
    };
    seen.remove(ty);
    result
}
fn signature(module: &Module, f: &Function) -> String {
    let mut parts = vec![f.public.to_string(), f.output.is_some().to_string()];
    if f.raw {
        parts.push("raw".into())
    }
    let mut seen = HashSet::new();
    for p in &f.params {
        parts.push(
            json!([
                p.name.text,
                p.flag.as_deref().unwrap_or(""),
                p.short.as_deref().unwrap_or(""),
                p.rest.to_string(),
                identity(module, &p.ty.text, &mut seen)
            ])
            .to_string(),
        );
    }
    parts.push(identity(module, &f.result, &mut seen));
    json!(parts).to_string()
}

pub(super) fn tokens(path: &str, text: &str) -> Checked<Vec<String>> {
    let mut body = Vec::new();
    for token in crate::parser::lex(path, text)? {
        if token.text.is_empty() {
            continue;
        }
        if matches!(token.text.as_str(), "}" | "]" | ")") && body.last().is_some_and(|s| s == ",") {
            body.pop();
        }
        body.push(token.text);
    }
    Ok(body)
}
fn implementation(def: &Definition, text: &str) -> Checked<String> {
    let Some(fragment) = text.get(def.start..def.end) else {
        return Err(crate::model::error(
            &crate::model::Span {
                file: def.path.as_str().into(),
                ..Default::default()
            },
            "source changed during check",
        ));
    };
    let body = tokens(&def.path, fragment)?;
    let mut depth = 0;
    let start = body
        .iter()
        .rposition(|t| {
            match t.as_str() {
                "}" => depth += 1,
                "{" => depth -= 1,
                _ => (),
            }
            depth == 0
        })
        .ok_or_else(|| {
            crate::model::error(
                &crate::model::Span {
                    file: def.path.as_str().into(),
                    start: def.start,
                    end: def.end,
                },
                "expected function body",
            )
        })?;
    let calls: Vec<_> = def.calls.iter().map(|call| &call.target).collect();
    Ok(json!([json!(&body[start..]).to_string(), json!(calls).to_string()]).to_string())
}

fn groups(defs: &[Definition]) -> Vec<Vec<usize>> {
    let index: HashMap<_, _> = defs.iter().enumerate().map(|(i, d)| (&d.id, i)).collect();
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    for root in 0..defs.len() {
        let mut stack = vec![(root, false)];
        while let Some((node, done)) = stack.pop() {
            if done {
                order.push(node)
            } else if seen.insert(node) {
                stack.push((node, true));
                stack.extend(defs[node].dependencies.iter().map(|id| (index[id], false)));
            }
        }
    }
    let mut groups = Vec::new();
    for root in order.into_iter().rev() {
        if !seen.remove(&root) {
            continue;
        }
        let mut group = vec![root];
        let mut i = 0;
        while i < group.len() {
            for id in &defs[group[i]].callers {
                let caller = index[id];
                if seen.remove(&caller) {
                    group.push(caller);
                }
            }
            i += 1;
        }
        group.sort_by_key(|&i| &defs[i].id);
        groups.push(group);
    }
    groups
}

pub(super) fn compute(module: &Module, defs: &[Definition]) -> Checked<Report> {
    let mut files = HashMap::new();
    let mut definitions = BTreeMap::new();
    let mut reports = BTreeMap::new();
    let mut keys = BTreeMap::new();
    let mut interfaces = HashMap::new();
    let mut effects = vec![BTreeSet::new(); defs.len()];
    let index: HashMap<_, _> = defs.iter().enumerate().map(|(i, d)| (&d.id, i)).collect();
    for group in groups(defs).into_iter().rev() {
        let id = &defs[group[0]].id;
        let mut inferred = BTreeSet::new();
        for &i in &group {
            inferred.extend(&defs[i].direct);
            for dep in &defs[i].dependencies {
                inferred.extend(&effects[index[dep]])
            }
        }
        let mut signatures = Vec::new();
        let mut bodies = Vec::new();
        let mut members = Vec::new();
        for &i in &group {
            effects[i] = inferred.clone();
            let d = &defs[i];
            let f = &module.functions[i];
            let inputs = json!([VERSION, target(), d.id]).to_string();
            let interface = hash(json!([
                inputs,
                signature(module, f),
                json!(d.declared).to_string(),
                json!(inferred).to_string()
            ]));
            let body = if f.body.is_some() {
                if !files.contains_key(&d.path) {
                    files.insert(&d.path, source(&d.path)?);
                }
                implementation(d, &files[&d.path])?
            } else {
                "missing body".into()
            };
            let implementation = hash(json!([inputs, body]));
            definitions.insert(&d.id,json!({"id":d.id,"interface":interface,"implementation":implementation,"group":id,"dependencies":d.dependencies}));
            signatures.push(interface);
            bodies.push(implementation);
            members.push(&d.id);
        }
        let interface = hash(json!(signatures));
        let implementation = hash(json!(bodies));
        reports.insert(id,json!({"id":id,"members":members,"interface":interface,"implementation":implementation}));
        for member in &members {
            interfaces.insert(*member, interface.clone());
        }
        let mut inputs = vec![interface, implementation];
        for i in group {
            inputs.extend(
                defs[i]
                    .dependencies
                    .iter()
                    .map(|dep| interfaces[dep].clone()),
            );
        }
        let key = hash(json!(inputs));
        for member in members {
            keys.insert(member.clone(), key.clone());
        }
    }
    Ok(Report {
        definitions: definitions.into_values().collect(),
        groups: reports.into_values().collect(),
        keys,
    })
}
