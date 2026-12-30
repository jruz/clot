mod arguments;
mod help;

use crate::model::*;
use crate::review::{self, Mode, Review};
use crate::runtime::Runtime;
use std::{env, fs, path::Path};

pub fn expand(args: &mut Vec<String>) -> bool {
    let mut prefix = Vec::new();
    let mut grants = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--effects" | "--dry-run" | "--confirm" | "--json" => prefix.push(arg.clone()),
            "--allow-env" => {
                let Some(key) = rest.next() else { return false };
                if key.starts_with('-') {
                    return false;
                }
                grants.extend([arg.clone(), key.clone()]);
            }
            path if path.contains('/') || path.ends_with(".clot") => {
                prefix.extend(["run".into(), arg.clone()]);
                prefix.extend(grants);
                prefix.push("--".into());
                prefix.extend(rest.cloned());
                *args = prefix;
                return true;
            }
            _ => break,
        }
    }
    grants.is_empty()
}

pub fn command(args: &[String], review: Review) -> u8 {
    let result = match args {
        [cmd, path, rest @ ..] if cmd == "run" => script(path, rest, review),
        _ => task(args, review),
    };
    result.unwrap_or_else(|diagnostic| {
        if diagnostic.span.file.is_empty() {
            eprintln!("{diagnostic}");
        } else {
            crate::diagnostics::report(&diagnostic);
        }
        1
    })
}

fn problem(message: impl Into<String>) -> Diagnostic {
    error(&Span::default(), message)
}

fn inputs(mut args: &[String], typed: bool) -> Checked<(&[String], Vec<&str>)> {
    let mut grants = Vec::new();
    while let Some((arg, rest)) = args.split_first() {
        match arg.as_str() {
            "--" => return Ok((rest, grants)),
            "--allow-env" => {
                let (name, tail) = rest
                    .split_first()
                    .filter(|(key, _)| {
                        !key.is_empty() && !key.starts_with('-') && !key.contains('=')
                    })
                    .ok_or_else(|| {
                        problem("expected --allow-env NAME or -- before script arguments")
                    })?;
                grants.push(name.as_str());
                args = tail;
            }
            _ if typed || help::flag(arg) => break,
            _ => return Err(problem("expected -- before script arguments")),
        }
    }
    Ok((args, grants))
}

fn script(path: &str, args: &[String], review: Review) -> Checked<u8> {
    let program = crate::load(path, false)?;
    let module = &program.module;
    let main = module
        .functions
        .iter()
        .find(|f| f.name.text == "main" && f.body.is_some());
    let typed = main.is_some_and(|f| !f.params.is_empty());
    let (argv, grants) = inputs(args, typed)?;
    let Some(f) = main else {
        let end = fs::metadata(path)
            .map_err(|e| problem(format!("cannot read {path}: {e}")))?
            .len() as usize;
        return Err(error(
            &Span {
                file: path.into(),
                start: end,
                end,
            },
            "missing main",
        ));
    };
    if help::requested(f, argv) {
        help::show(module, f, &format!("run {path}"), argv)?;
        return Ok(0);
    }
    let bound = if typed && review.mode != Mode::Effects {
        arguments::bind(module, f, argv)?
    } else {
        Vec::new()
    };
    if review.mode != Mode::Run && !review::inspect(module, f, &bound, argv, review)? {
        return Ok(0);
    }
    let mut runtime = host(path)?;
    runtime.args = argv.to_vec();
    for key in grants {
        runtime.allowed.insert(format!("env:{key}"));
        if let Ok(value) = env::var(key) {
            runtime.env.insert(key.into(), value);
        }
    }
    Ok(crate::run(&program, "main", bound, &mut runtime))
}

fn host(path: &str) -> Checked<Runtime> {
    let resolved =
        fs::canonicalize(path).map_err(|e| problem(format!("cannot resolve {path}: {e}")))?;
    let script = resolved
        .into_os_string()
        .into_string()
        .map_err(|_| problem("invalid script path"))?;
    let mut runtime = Runtime {
        script,
        ..Runtime::default()
    };
    runtime.allowed.insert("*".into());
    Ok(runtime)
}

const TASKS: &str = "tasks.clot";

fn enter_project() -> Checked<bool> {
    let cwd = env::current_dir().map_err(|e| problem(format!("cannot locate project: {e}")))?;
    for dir in cwd.ancestors() {
        if exists(&dir.join(TASKS))? {
            env::set_current_dir(dir)
                .map_err(|_| problem(format!("cannot enter {}", dir.display())))?;
            return Ok(true);
        }
        if exists(&dir.join(".git"))? {
            break;
        }
    }
    Ok(false)
}

fn exists(path: &Path) -> Checked<bool> {
    path.try_exists()
        .map_err(|e| problem(format!("cannot access {}: {e}", path.display())))
}

fn task(args: &[String], review: Review) -> Checked<u8> {
    let usage = args.first().is_none_or(|a| help::flag(a));
    if !enter_project()? {
        help::list(&Module::default(), args)?;
        if usage {
            return Ok(0);
        }
        return Err(problem("no tasks.clot found in this project"));
    }
    let program = crate::load(TASKS, false)?;
    let module = &program.module;
    if usage || args[0] == "--list" {
        help::list(module, args)?;
        return Ok(0);
    }
    let name = args[0].replace('-', "_");
    let f = module
        .functions
        .iter()
        .find(|f| exported(f) && f.name.text == name && f.body.is_some())
        .ok_or_else(|| {
            error(
                &Span {
                    file: TASKS.into(),
                    ..Span::default()
                },
                format!("unknown task: {}; use clot --list", args[0]),
            )
        })?;
    if args.get(1).is_some_and(|a| help::flag(a)) {
        help::show(module, f, &args[0], args)?;
        return Ok(0);
    }
    let bound = if review.mode == Mode::Effects {
        Vec::new()
    } else {
        arguments::bind(module, f, &args[1..])?
    };
    if review.mode != Mode::Run && !review::inspect(module, f, &bound, &[], review)? {
        return Ok(0);
    }
    Ok(crate::run(&program, &name, bound, &mut host(TASKS)?))
}

fn exported(f: &Function) -> bool {
    f.public && !f.name.text.contains(':')
}
