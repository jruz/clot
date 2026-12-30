use crate::model::{Checked, Expr, Kind, Module, Token, error};
use std::collections::{BTreeSet, HashMap, HashSet};

pub fn capability(name: &str) -> Option<&'static str> {
    match name {
        "exec" | "inherit" | "inherit_status" | "capture" | "capture_in" | "exit" => {
            Some("process")
        }
        "http_request" | "http_pages" | "http_get" | "http_post" | "http_post_response"
        | "http_download" => Some("http"),
        "read_line" | "print" | "write_stdout" | "eprint" | "is_terminal" | "terminal_event" => {
            Some("stdio")
        }
        "cpu_count" | "pid" | "script_path" => Some("system"),
        "env" | "env_optional" | "env_config" => Some("env"),
        "cli" => Some("cli"),
        "make_dir_all" | "read_file" | "write_file" | "sha256_sri" | "install_executable"
        | "list_dir" | "walk_files" | "is_file" | "is_dir" | "path_exists" | "create_dir_all" => {
            Some("fs")
        }
        _ => None,
    }
}

pub fn validate(module: &Module) -> Checked<()> {
    if module.functions.iter().all(|f| f.needs.is_none()) {
        return Ok(());
    }
    let inferred = infer(module);
    for function in &module.functions {
        let Some(needs) = &function.needs else {
            continue;
        };
        let declared = declarations(needs)?;
        let name = function.name.text.as_str();
        if let Some(effect) = inferred[name].difference(&declared).next() {
            return Err(error(
                &function.span,
                format!(
                    "{name} uses undeclared effect: {effect}; add it to needs or remove the effect"
                ),
            ));
        }
    }
    Ok(())
}

fn declarations(needs: &[Token]) -> Checked<BTreeSet<&str>> {
    let mut declared = BTreeSet::new();
    for token in needs {
        let name = token.text.as_str();
        if !matches!(
            name,
            "process" | "http" | "stdio" | "fs" | "env" | "cli" | "system"
        ) {
            return Err(error(
                &token.span,
                format!(
                    "unknown capability: {name}; expected process, http, stdio, fs, env, cli or system"
                ),
            ));
        }
        if !declared.insert(name) {
            return Err(error(&token.span, format!("duplicate capability: {name}")));
        }
    }
    Ok(declared)
}

pub fn required(module: &Module, name: &str) -> Vec<String> {
    infer(module)
        .remove(name)
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect()
}

fn infer(module: &Module) -> HashMap<&str, BTreeSet<&str>> {
    let externs: HashSet<_> = module.externs.iter().map(|t| t.text.as_str()).collect();
    let mut callers: HashMap<_, Vec<_>> = module
        .functions
        .iter()
        .map(|f| (f.name.text.as_str(), Vec::new()))
        .collect();
    let mut pending = Vec::new();
    for function in &module.functions {
        let name = function.name.text.as_str();
        let Some(body) = &function.body else {
            for need in function.needs.iter().flatten() {
                pending.push((name, need.text.as_str()));
            }
            continue;
        };
        let mut calls = HashSet::new();
        for expr in body {
            collect_calls(expr, &mut calls);
        }
        for callee in calls {
            if let Some(edges) = callers.get_mut(callee) {
                edges.push(name);
            } else if externs.contains(callee) {
                pending.push((name, "process"));
            } else if let Some(effect) = capability(callee) {
                pending.push((name, effect));
                if callee == "http_download" {
                    pending.push((name, "fs"));
                }
            }
        }
    }
    let mut inferred: HashMap<_, _> = callers
        .keys()
        .map(|&name| (name, BTreeSet::new()))
        .collect();
    while let Some((name, effect)) = pending.pop() {
        if inferred.entry(name).or_default().insert(effect) {
            pending.extend(callers[name].iter().map(|&caller| (caller, effect)));
        }
    }
    inferred
}

fn collect_calls<'a>(expr: &'a Expr, calls: &mut HashSet<&'a str>) {
    match &expr.kind {
        Kind::Call(name, args) | Kind::Stage(name, _, args) => {
            calls.insert(&name.text);
            if let Kind::Stage(_, input, _) = &expr.kind {
                collect_calls(input, calls);
            }
            for arg in args {
                collect_calls(arg, calls);
            }
        }
        Kind::Field(value, _)
        | Kind::Unwrap(value)
        | Kind::Let(_, _, value)
        | Kind::Assert(value, None) => collect_calls(value, calls),
        Kind::Compare(_, left, right) | Kind::Assert(left, Some(right)) => {
            collect_calls(left, calls);
            collect_calls(right, calls);
        }
        Kind::Record(_, fields) | Kind::Update(_, fields) => {
            if let Kind::Update(base, _) = &expr.kind {
                collect_calls(base, calls);
            }
            for (_, value) in fields {
                collect_calls(value, calls);
            }
        }
        Kind::List(items) => {
            for (_, value) in items {
                collect_calls(value, calls);
            }
        }
        Kind::Match(input, arms) => {
            collect_calls(input, calls);
            for arm in arms {
                collect_calls(&arm.body, calls);
            }
        }
        Kind::Transform {
            input,
            body,
            parallel,
            ..
        } => {
            collect_calls(input, calls);
            if let Some(options) = parallel {
                collect_calls(&options.jobs, calls);
            }
            collect_calls(body, calls);
        }
        Kind::Text(_)
        | Kind::Int(_)
        | Kind::Bool(_)
        | Kind::Name(_)
        | Kind::Called(..)
        | Kind::Mock(..)
        | Kind::MockModule(..)
        | Kind::MockProcess(..)
        | Kind::MockHttp(..) => {}
    }
}
