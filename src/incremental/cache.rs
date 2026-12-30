use super::{VERSION, hash, target};
use crate::model::{Checked, Module, Token};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{env, fs, io, process};

pub(super) struct Cache {
    dir: PathBuf,
    scope: String,
    workspace: PathBuf,
    strict: bool,
}
pub(super) fn open(strict: bool) -> Option<Cache> {
    let root = env::var_os("XDG_CACHE_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")));
    let Some(root) = root else {
        eprintln!("set HOME or XDG_CACHE_HOME to cache checks");
        return None;
    };
    let dir = root.join("clot/verdicts-v1");
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!(
            "cannot create {}; checking without cache: {e}",
            dir.display()
        );
        return None;
    }
    let workspace = env::current_dir()
        .map_err(|e| eprintln!("cannot locate workspace; checking without cache: {e}"))
        .ok()?;
    Some(Cache {
        dir,
        strict,
        scope: hash(json!(["rust-v1", VERSION, target(), strict])),
        workspace,
    })
}
pub(super) fn baseline(cache: &Cache, path: &str) -> PathBuf {
    let key = hash(json!([
        cache.scope,
        cache.workspace.to_string_lossy(),
        path
    ]));
    cache.dir.join(format!("baseline-{key}"))
}
pub(super) fn read(path: &Path) -> Value {
    match fs::read(path) {
        Ok(data) => match serde_json::from_slice(&data) {
            Ok(v) => return v,
            Err(e) => eprintln!("invalid cache {}: {e}", path.display()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => eprintln!("cannot read cache {}: {e}", path.display()),
    }
    Value::Null
}
fn atomic(path: &Path, data: &Value) -> io::Result<()> {
    let temp = path.with_extension(format!("{}.tmp", process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file
        .write_all(data.to_string().as_bytes())
        .and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
pub(super) fn save(path: &Path, data: &Value) {
    if let Err(e) = atomic(path, data) {
        eprintln!("could not save cache {}: {e}", path.display());
    }
}
fn context(cache: &Cache, module: &Module) -> String {
    let signatures: Vec<_> = module
        .functions
        .iter()
        .map(|f| {
            let params: Vec<_> = f
                .params
                .iter()
                .map(|p| (&p.name.text, &p.ty.text, &p.flag, &p.short, p.rest))
                .collect();
            let output = f.output.as_ref().map(|t| &t.text);
            let needs = f
                .needs
                .as_ref()
                .map(|v| v.iter().map(|t| &t.text).collect::<Vec<_>>());
            json!([f.name.text, f.public, f.raw, params, output, needs])
        })
        .collect();
    hash(json!([
        cache.scope,
        signatures,
        format!("{:?}", module.types),
        format!("{:?}", module.externs),
        format!("{:?}", module.imports)
    ]))
}
fn verdict(cache: &Cache, key: &str) -> Option<String> {
    let data = read(&cache.dir.join(key));
    let result = data["result"].as_str()?;
    if result.is_empty()
        || result.contains("record@")
        || data["checksum"] != hash(json!([key, result]))
    {
        return None;
    }
    Some(result.into())
}

pub(super) fn validate(
    cache: &Cache,
    module: &mut Module,
    path: &str,
    text: &str,
) -> Checked<usize> {
    let context = context(cache, module);
    let defs = crate::graph::definitions(module);
    let positions: HashMap<_, _> = defs.iter().enumerate().map(|(i, d)| (&d.id, i)).collect();
    let mut known: Vec<_> = module
        .functions
        .iter()
        .map(|f| f.output.as_ref().map(|t| t.text.clone()))
        .collect();
    let mut hits = Vec::new();
    let mut pending = Vec::new();
    for (i, (f, d)) in module.functions.iter_mut().zip(&defs).enumerate() {
        if f.body.is_none() || (f.output.is_none() && d.callers.iter().any(|id| positions[id] <= i))
        {
            continue;
        }
        let body = if d.path == path && module.imports.is_empty() {
            text.get(d.start..d.end)
                .ok_or_else(|| crate::model::error(&f.span, "source changed during check"))?
                .to_owned()
        } else {
            format!("{:?}", f.body)
        };
        let base = hash(json!([context, f.name.text, d.path, body]));
        let dependencies: Vec<_> = d.dependencies.iter().map(|dep| positions[dep]).collect();
        let result = dependencies
            .iter()
            .map(|&i| known[i].as_ref())
            .collect::<Option<Vec<_>>>()
            .and_then(|inputs| verdict(cache, &hash(json!([base, inputs]))));
        if let Some(result) = result {
            known[i] = Some(result.clone());
            let output = f.output.replace(Token {
                text: result,
                span: f.name.span.clone(),
            });
            hits.push((i, output, f.body.take()));
        } else {
            pending.push((i, base, dependencies))
        }
    }
    if let Err(error) = crate::check::check(module) {
        if hits.is_empty() {
            return Err(error);
        }
        *module = crate::load(path, !cache.strict)?.module;
        return Ok(0);
    }
    let reused = hits.len();
    for (i, output, body) in hits {
        module.functions[i].body = body;
        module.functions[i].output = output;
    }
    crate::effects::validate(module)?;
    for (i, base, dependencies) in pending {
        let result = &module.functions[i].result;
        let inputs: Vec<_> = dependencies
            .iter()
            .map(|&i| &module.functions[i].result)
            .collect();
        if !result.contains("record@") && !inputs.iter().any(|t| t.contains("record@")) {
            let key = hash(json!([base, inputs]));
            save(
                &cache.dir.join(&key),
                &json!({"result":result,"checksum":hash(json!([key,result]))}),
            );
        }
    }
    Ok(reused)
}
