use crate::model::{Checked, Diagnostic, Span};
use crate::{diagnostics, incremental, review, tasks};
use serde_json::Value;
use std::fs;

pub fn command(mut args: Vec<String>) -> u8 {
    if args == ["--version"] {
        println!("clot {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    if !tasks::expand(&mut args) {
        eprintln!("usage: clot --allow-env NAME [--allow-env NAME ...] FILE [args...]");
        return 1;
    }
    match review::options(&mut args) {
        Ok(review) => dispatch(&args, review),
        Err(status) => status,
    }
}

fn dispatch(args: &[String], review: review::Review) -> u8 {
    let Some((name, rest)) = args.split_first() else {
        return tasks::command(args, review);
    };
    let has_target = rest
        .first()
        .is_some_and(|arg| !matches!(arg.as_str(), "-h" | "--help"));
    match name.as_str() {
        "doc" | "diff" => crate::api::command(args),
        "merge" => crate::merge::command(args, review),
        "effects" => review::command(args),
        "graph" | "inspect" | "callers" | "dependencies" | "impact" | "context" => {
            crate::graph::command(args)
        }
        "fingerprint" => incremental::command(args),
        "test" if has_target => crate::testing::command(args),
        "check" if has_target && review.mode == review::Mode::Run => check(rest),
        "explain" => diagnostics::explain(args),
        "fmt" if rest.len() == 1 || matches!(rest, [flag, _] if flag == "--check") => {
            crate::format::command(args)
        }
        "vm" if rest.len() == 1 => crate::vm::command(args),
        "emit-c" if rest.len() == 1 => crate::emit::command(args),
        "worker" => crate::worker::command(args),
        _ => tasks::command(args, review),
    }
}

#[derive(Default)]
struct Sources {
    paths: Vec<String>,
    errors: Vec<Diagnostic>,
}

pub fn files(path: &str) -> Checked<Vec<String>> {
    let sources = discover(path);
    match sources.errors.into_iter().next() {
        Some(error) => Err(error),
        None => Ok(sources.paths),
    }
}

fn access(path: &str, message: &str) -> Diagnostic {
    Diagnostic {
        span: Span {
            file: path.into(),
            ..Span::default()
        },
        message: message.into(),
    }
}

fn discover(root: &str) -> Sources {
    let mut sources = Sources::default();
    match fs::metadata(root) {
        Err(_) => sources.errors.push(access(root, "cannot inspect path")),
        Ok(info) if info.is_dir() => {
            collect(root, &mut sources);
            sources.paths.sort_unstable();
        }
        Ok(_) => sources.paths.push(root.into()),
    }
    sources
}

fn collect(dir: &str, sources: &mut Sources) {
    let entries = fs::read_dir(dir).and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
    let Ok(mut entries) = entries else {
        sources.errors.push(access(dir, "cannot list directory"));
        return;
    };
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let (Ok(kind), Ok(path)) = (
            entry.file_type(),
            entry.path().into_os_string().into_string(),
        ) else {
            sources.errors.push(access(dir, "cannot list directory"));
            continue;
        };
        if kind.is_dir() && entry.file_name() != ".git" {
            collect(&path, sources);
        } else if kind.is_file() && path.ends_with(".clot") {
            sources.paths.push(path);
        }
    }
}

fn contracts(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter_map(|path| {
            let Some(base) = path.strip_suffix(".impl.clot") else {
                return Some(path.clone());
            };
            let contract = format!("{base}.clot");
            paths.binary_search(&contract).is_err().then_some(contract)
        })
        .collect()
}

fn check(args: &[String]) -> u8 {
    let mut json = false;
    let mut strict = false;
    let mut changed = false;
    let mut root = None;
    for arg in args {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--strict" if !strict => strict = true,
            "--changed" if !changed => changed = true,
            path if !path.starts_with("--") && root.is_none() => root = Some(path),
            _ => {
                eprintln!("usage: clot check [--changed] [FILE|DIR] [--json] [--strict]");
                return 1;
            }
        }
    }
    let Some(root) = root.or(changed.then_some(".")) else {
        eprintln!("expected FILE or DIR");
        return 1;
    };
    let Sources { paths, mut errors } = discover(root);
    let paths = contracts(&paths);
    let mut changes = Vec::new();
    if changed && !paths.is_empty() {
        let (failures, reports) = incremental::check(&paths, strict);
        errors.extend(failures);
        changes = reports;
    } else {
        errors.extend(
            paths
                .iter()
                .filter_map(|path| crate::load(path, !strict).err()),
        );
    }
    report(&errors, changes, json);
    u8::from(!errors.is_empty())
}

fn report(errors: &[Diagnostic], changes: Vec<Value>, json: bool) {
    if json {
        let entries: Vec<_> = errors.iter().map(diagnostics::json).collect();
        let mut batch = serde_json::json!({"version":1,"diagnostics":entries});
        if !changes.is_empty() {
            batch["changes"] = Value::Array(changes);
        }
        println!("{batch}");
        return;
    }
    for error in errors {
        diagnostics::report(error);
    }
    for change in changes {
        show_changes(&change);
    }
}

fn show_changes(change: &Value) {
    let path = change["path"].as_str().expect("change path");
    let count = change["affected"]
        .as_array()
        .expect("affected definitions")
        .len();
    let reused = &change["reused"];
    println!("{path}: {count} affected, {reused} body checks reused");
    for (key, label) in [
        ("affected", "affected"),
        ("removed", "removed"),
        ("reaching_tests", "reaching test"),
    ] {
        for item in change[key].as_array().expect("change list") {
            println!("  {label}: {}", item.as_str().expect("change name"));
        }
    }
}
