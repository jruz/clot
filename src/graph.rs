use crate::model::{Expr, Function, Kind, Module, Token};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    pub at: usize,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownEdge {
    pub at: usize,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub id: String,
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub calls: Vec<CallSite>,
    pub dependencies: Vec<String>,
    pub callers: Vec<String>,
    pub unknown: Vec<UnknownEdge>,
    pub direct: Vec<String>,
    pub declared: Option<Vec<String>>,
}

fn declaration(f: &Function) -> Definition {
    let name = f.name.text.rsplit([':', '.']).next().unwrap();
    let declared = f.needs.as_ref().map(|needs| {
        let mut names: Vec<_> = needs.iter().map(|t| t.text.clone()).collect();
        names.sort();
        names
    });
    Definition {
        id: format!("{}::{name}", f.name.span.file),
        path: f.span.file.to_string(),
        start: f.span.start,
        end: f.span.end,
        calls: Vec::new(),
        dependencies: Vec::new(),
        callers: Vec::new(),
        unknown: Vec::new(),
        direct: Vec::new(),
        declared,
    }
}

pub fn definitions(module: &Module) -> Vec<Definition> {
    let mut defs: Vec<_> = module.functions.iter().map(declaration).collect();
    let ids: HashMap<_, _> = module
        .functions
        .iter()
        .zip(&defs)
        .map(|(f, d)| (f.name.text.as_str(), d.id.clone()))
        .collect();
    let externs: HashSet<_> = module
        .externs
        .iter()
        .map(|t| (t.span.file.as_ref(), t.text.as_str()))
        .collect();
    let mut reverse: HashMap<String, Vec<String>> = HashMap::new();
    for (f, def) in module.functions.iter().zip(&mut defs) {
        index(f, def, &ids, &externs);
        for id in &def.dependencies {
            reverse.entry(id.clone()).or_default().push(def.id.clone());
        }
    }
    for def in &mut defs {
        if let Some(mut callers) = reverse.remove(&def.id) {
            callers.sort();
            def.callers = callers;
        }
    }
    defs
}

fn index(
    f: &Function,
    def: &mut Definition,
    ids: &HashMap<&str, String>,
    externs: &HashSet<(&str, &str)>,
) {
    if let Some(body) = &f.body {
        for expr in body {
            visit_calls(expr, &mut |token| {
                record(token, def, ids, externs);
            });
        }
    } else {
        def.unknown.push(UnknownEdge {
            at: def.start,
            kind: "missing body".into(),
        });
        if let Some(needs) = &def.declared {
            def.direct.clone_from(needs);
        }
    }
    def.direct.sort();
    def.direct.dedup();
    def.dependencies.sort();
    def.dependencies.dedup();
}

fn record(
    token: &Token,
    def: &mut Definition,
    ids: &HashMap<&str, String>,
    externs: &HashSet<(&str, &str)>,
) {
    let name = token.text.as_str();
    let at = token.span.start;
    if let Some(target) = ids.get(name) {
        def.calls.push(CallSite {
            at,
            target: target.clone(),
        });
        def.dependencies.push(target.clone());
    } else if externs.contains(&(token.span.file.as_ref(), name)) {
        effect(def, at, "process", "process");
    } else if let Some(cap) = crate::effects::capability(name) {
        let kind = match (cap, name) {
            ("fs" | "env" | "cli", _) | (_, "is_terminal" | "terminal_event") => "system",
            _ => cap,
        };
        effect(def, at, cap, kind);
        if name == "http_download" {
            def.direct.push("fs".into());
        }
    }
}

fn effect(def: &mut Definition, at: usize, cap: &str, kind: &str) {
    def.direct.push(cap.into());
    def.unknown.push(UnknownEdge {
        at,
        kind: kind.into(),
    });
}

fn visit_calls(expr: &Expr, visit: &mut impl FnMut(&Token)) {
    match &expr.kind {
        Kind::Call(name, args) | Kind::Stage(name, _, args) => {
            if let Kind::Stage(_, input, _) = &expr.kind {
                visit_calls(input, visit);
            }
            for arg in args {
                visit_calls(arg, visit);
            }
            visit(name);
        }
        Kind::Let(_, _, value)
        | Kind::Field(value, _)
        | Kind::Unwrap(value)
        | Kind::Mock(_, value)
        | Kind::Assert(value, None) => visit_calls(value, visit),
        Kind::Compare(_, left, right) | Kind::Assert(left, Some(right)) => {
            visit_calls(left, visit);
            visit_calls(right, visit);
        }
        Kind::Record(_, fields) | Kind::Update(_, fields) => {
            if let Kind::Update(base, _) = &expr.kind {
                visit_calls(base, visit);
            }
            for (_, value) in fields {
                visit_calls(value, visit);
            }
        }
        Kind::List(items) => {
            for (_, value) in items {
                visit_calls(value, visit);
            }
        }
        Kind::Match(input, arms) => {
            visit_calls(input, visit);
            for arm in arms {
                visit_calls(&arm.body, visit);
            }
        }
        Kind::Transform {
            input,
            body,
            parallel,
            ..
        } => {
            visit_calls(input, visit);
            if let Some(options) = parallel {
                visit_calls(&options.jobs, visit);
            }
            visit_calls(body, visit);
        }
        Kind::MockModule(_, _, block) => {
            for value in block {
                visit_calls(value, visit);
            }
        }
        Kind::Text(_)
        | Kind::Int(_)
        | Kind::Bool(_)
        | Kind::Name(_)
        | Kind::Called(..)
        | Kind::MockProcess(..)
        | Kind::MockHttp(..) => {}
    }
}

fn impact<'a>(defs: &'a [Definition], root: &'a Definition) -> Vec<&'a str> {
    let mut pending: HashMap<_, _> = defs.iter().map(|d| (d.id.as_str(), d)).collect();
    pending.remove(root.id.as_str());
    let mut work = vec![root];
    let mut affected = Vec::new();
    while let Some(def) = work.pop() {
        for id in &def.callers {
            if let Some(next) = pending.remove(id.as_str()) {
                work.push(next);
                affected.push(id.as_str());
            }
        }
    }
    affected.sort_unstable();
    affected
}

fn definition_json(def: &Definition) -> Value {
    let calls: Vec<_> = def
        .calls
        .iter()
        .map(|c| json!({"at": c.at, "target": c.target}))
        .collect();
    let unknown: Vec<_> = def
        .unknown
        .iter()
        .map(|u| json!({"at": u.at, "kind": u.kind}))
        .collect();
    json!({"id": def.id, "path": def.path, "start": def.start, "end": def.end,
        "calls": calls, "dependencies": def.dependencies, "callers": def.callers,
        "unknown": unknown, "direct": def.direct, "declared": def.declared})
}

fn context(mut def: Definition) -> Result<Value, String> {
    let file =
        fs::read_to_string(&def.path).map_err(|e| format!("cannot read {}: {e}", def.path))?;
    let body = file
        .get(def.start..def.end)
        .ok_or_else(|| format!("missing source for {}", def.id))?;
    let end = body.floor_char_boundary(4096);
    let source = &body[..end];
    const LIMIT: usize = 32;
    let truncated = end < body.len()
        || [
            def.calls.len(),
            def.dependencies.len(),
            def.callers.len(),
            def.unknown.len(),
        ]
        .into_iter()
        .any(|n| n > LIMIT);
    def.calls.truncate(LIMIT);
    def.dependencies.truncate(LIMIT);
    def.callers.truncate(LIMIT);
    def.unknown.truncate(LIMIT);
    Ok(json!({"definition": definition_json(&def), "source": source, "truncated": truncated}))
}

fn query(
    mut defs: Vec<Definition>,
    cmd: &str,
    file: &str,
    name: Option<&str>,
) -> Result<Value, String> {
    let Some(name) = name else {
        return Ok(json!({"definitions": defs.iter().map(definition_json).collect::<Vec<_>>()}));
    };
    let id = if name.contains("::") {
        name.to_owned()
    } else {
        format!("{file}::{name}")
    };
    let Some(i) = defs.iter().position(|d| d.id == id) else {
        return Err(format!(
            "unknown definition: {id}; use clot graph {file} --json to list definitions"
        ));
    };
    let def = &defs[i];
    match cmd {
        "inspect" => Ok(definition_json(def)),
        "callers" => Ok(json!(def.callers)),
        "dependencies" => Ok(json!(def.dependencies)),
        "impact" => Ok(json!(impact(&defs, def))),
        "context" => context(defs.swap_remove(i)),
        _ => Err(format!("unknown query: {cmd}")),
    }
}

pub fn command(args: &[String]) -> u8 {
    let (cmd, file, name) = match args {
        [cmd, file, flag] if cmd == "graph" && flag == "--json" => (cmd, file, None),
        [cmd, file, name, flag] if cmd != "graph" && flag == "--json" => {
            (cmd, file, Some(name.as_str()))
        }
        [cmd, ..] if cmd != "graph" => {
            eprintln!("usage: clot {cmd} FILE PATH::NAME --json");
            return 1;
        }
        _ => {
            eprintln!("usage: clot graph FILE --json");
            return 1;
        }
    };
    let program = match crate::load(file, false) {
        Ok(program) => program,
        Err(error) => {
            crate::diagnostics::report(&error);
            return 1;
        }
    };
    match query(definitions(&program.module), cmd, file, name) {
        Ok(result) => {
            println!("{result}");
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}
