use crate::model::{Checked, Module, Outcome, Span, TypeKind, Value, error};
use crate::{Program, effects};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// A pure entry point with one level of rollback history.
#[derive(Debug)]
pub struct Store {
    file: String,
    entry: String,
    signature: Signature,
    versions: Mutex<Versions>,
}

#[derive(Debug)]
struct Versions {
    active: Arc<Program>,
    previous: Option<Arc<Program>>,
}

/// Compile the initial source and establish the entry signature for future edits.
pub fn store(file: &str, source: &str, entry: &str) -> Checked<Store> {
    let (active, signature) = candidate(file, source, entry, None)?;
    Ok(Store {
        file: file.into(),
        entry: entry.into(),
        signature,
        versions: Mutex::new(Versions {
            active,
            previous: None,
        }),
    })
}

#[derive(Debug, PartialEq)]
struct Signature {
    public: bool,
    raw: bool,
    params: Vec<Parameter>,
    result: String,
    types: BTreeMap<String, Shape>,
}

#[derive(Debug, PartialEq)]
struct Parameter {
    name: String,
    ty: String,
    rest: bool,
    flag: Option<String>,
    short: Option<String>,
}

#[derive(Debug, PartialEq)]
enum Shape {
    Record(Vec<(String, String)>),
    Enum(Vec<(String, Option<String>)>),
    Newtype { ipv4: bool },
}

fn signature(module: &Module, f: &crate::model::Function) -> Signature {
    let mut types = BTreeMap::new();
    let mut pending = vec![f.result.as_str()];
    let params = f
        .params
        .iter()
        .map(|p| {
            pending.push(p.ty.text.as_str());
            Parameter {
                name: p.name.text.clone(),
                ty: p.ty.text.clone(),
                rest: p.rest,
                flag: p.flag.clone(),
                short: p.short.clone(),
            }
        })
        .collect();
    while let Some(ty) = pending.pop() {
        if let Some((_, inner)) = ty.split_once('<') {
            pending.push(inner.trim_end_matches('>'));
            continue;
        }
        if types.contains_key(ty) {
            continue;
        }
        let Some(decl) = module.types.iter().find(|t| t.name.text == ty) else {
            continue;
        };
        let shape = match &decl.kind {
            TypeKind::Record(fields) => Shape::Record(
                fields
                    .iter()
                    .map(|(k, v)| {
                        pending.push(&v.text);
                        (k.text.clone(), v.text.clone())
                    })
                    .collect(),
            ),
            TypeKind::Enum(variants) => Shape::Enum(
                variants
                    .iter()
                    .map(|(k, v)| {
                        let payload = v.as_ref().map(|t| {
                            pending.push(&t.text);
                            t.text.clone()
                        });
                        (k.text.clone(), payload)
                    })
                    .collect(),
            ),
            TypeKind::Newtype { ipv4 } => Shape::Newtype { ipv4: *ipv4 },
        };
        types.insert(ty.into(), shape);
    }
    Signature {
        public: f.public,
        raw: f.raw,
        params,
        result: f.result.clone(),
        types,
    }
}

fn candidate(
    file: &str,
    source: &str,
    entry: &str,
    expected: Option<&Signature>,
) -> Checked<(Arc<Program>, Signature)> {
    let program = crate::compile(file, source)?;
    let module = &program.module;
    let Some(f) = module
        .functions
        .iter()
        .find(|f| f.name.text == entry && f.body.is_some())
    else {
        let span = Span {
            file: file.into(),
            start: 0,
            end: 0,
        };
        return Err(error(&span, format!("missing snapshot entry: {entry}")));
    };
    let required = effects::required(module, entry);
    if !required.is_empty() {
        return Err(error(
            &f.name.span,
            format!(
                "snapshot entry {entry} must be pure; requires {}",
                required.join(", ")
            ),
        ));
    }
    let signature = signature(module, f);
    if expected.is_some_and(|expected| *expected != signature) {
        return Err(error(
            &f.name.span,
            format!("incompatible snapshot signature for {entry}"),
        ));
    }
    Ok((Arc::new(program), signature))
}

/// Activate a compatible edit, leaving both versions untouched on rejection.
pub fn replace(store: &Store, source: &str) -> Checked<()> {
    let (next, _) = candidate(&store.file, source, &store.entry, Some(&store.signature))?;
    let mut versions = store.versions.lock().expect("snapshot lock poisoned");
    let active = std::mem::replace(&mut versions.active, next);
    let retired = versions.previous.replace(active);
    drop(versions);
    drop(retired);
    Ok(())
}

/// Restore the preceding version once. Return false if there is no undo history.
pub fn rollback(store: &Store) -> bool {
    let mut versions = store.versions.lock().expect("snapshot lock poisoned");
    let Some(previous) = versions.previous.take() else {
        return false;
    };
    let retired = std::mem::replace(&mut versions.active, previous);
    drop(versions);
    drop(retired);
    true
}

/// Pin the active program independently of later replacements and rollbacks.
pub fn current(store: &Store) -> Arc<Program> {
    let versions = store.versions.lock().expect("snapshot lock poisoned");
    Arc::clone(&versions.active)
}

/// Invoke the entry on the version active when the call starts.
pub fn invoke(store: &Store, args: Vec<Value>) -> Outcome {
    let program = current(store);
    crate::invoke(&program, &store.entry, args)
}
