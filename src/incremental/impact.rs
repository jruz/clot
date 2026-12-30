use super::{fingerprint, hash, source};
use crate::graph::{self, Definition};
use crate::model::{Checked, Function, Module, Token};
use crate::runtime::Runtime;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

fn callers<'a>(defs: &'a [Definition], affected: &[&'a String]) -> HashSet<&'a String> {
    let index: HashMap<_, _> = defs.iter().map(|d| (&d.id, &d.callers)).collect();
    let mut pending = affected.to_vec();
    let mut seen = HashSet::new();
    while let Some(id) = pending.pop() {
        if seen.insert(id) {
            pending.extend(index[id]);
        }
    }
    seen
}
fn test_definitions(module: &Module) -> Vec<Definition> {
    if module.tests.is_empty() {
        return Vec::new();
    }
    let mut graph = Module {
        functions: module.functions.clone(),
        ..Module::default()
    };
    graph
        .functions
        .extend(module.tests.iter().enumerate().map(|(i, test)| {
            let span = test.title.span.clone();
            Function {
                span: span.clone(),
                name: Token {
                    span,
                    text: format!("#test{i}"),
                },
                public: false,
                params: vec![],
                raw: false,
                output: None,
                needs: None,
                body: Some(test.body.clone()),
                result: String::new(),
            }
        }));
    graph::definitions(&graph).split_off(module.functions.len())
}
fn tests(
    module: &Module,
    defs: &[Definition],
    affected: &HashSet<&String>,
    previous: &Value,
) -> Checked<(Vec<String>, Vec<String>)> {
    let ids: HashMap<_, _> = module
        .functions
        .iter()
        .zip(defs)
        .map(|(f, d)| (&f.name.text, &d.id))
        .collect();
    let mut tests = Vec::new();
    let mut reaching = Vec::new();
    let mut sources = HashMap::new();
    for (test, def) in module.tests.iter().zip(test_definitions(module)) {
        let mut runtime = Runtime::default();
        crate::modules::substitutions(module, test, &mut runtime)?;
        let mut calls: Vec<_> = def.calls.iter().map(|c| &c.target).collect();
        calls.extend(
            runtime
                .overrides
                .values()
                .filter_map(|name| ids.get(name).copied()),
        );
        let span = &test.title.span;
        if !sources.contains_key(&span.file) {
            sources.insert(&span.file, source(&span.file)?);
        }
        let end = test.body.last().map_or(span.end, |expr| expr.span.end);
        let text = sources[&span.file]
            .get(span.start..end)
            .ok_or_else(|| crate::model::error(span, "source changed during check"))?;
        let tokens = fingerprint::tokens(&span.file, text)?;
        let key = hash(json!([test.title.text, tokens, calls]));
        if calls.iter().any(|id| affected.contains(id))
            || !previous
                .as_array()
                .is_some_and(|old| old.iter().any(|v| v == &key))
        {
            reaching.push(test.title.text.clone());
        }
        tests.push(key);
    }
    reaching.sort();
    Ok((tests, reaching))
}
pub(super) fn changes(
    path: &str,
    module: &Module,
    defs: &[Definition],
    keys: &BTreeMap<String, String>,
    reused: usize,
    previous: &Value,
) -> Checked<(Value, Value)> {
    let checks = &previous["checks"];
    let affected: Vec<_> = keys
        .iter()
        .filter_map(|(id, key)| (checks[id] != *key).then_some(id))
        .collect();
    let removed: Vec<_> = checks
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .filter(|id| !keys.contains_key(*id))
        .collect();
    let (tests, reaching) = tests(module, defs, &callers(defs, &affected), &previous["tests"])?;
    let result = json!({"path":path,"affected":affected,"removed":removed,"reaching_tests":reaching,"reused":reused});
    Ok((result, json!({"checks":keys,"tests":tests})))
}
