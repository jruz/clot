use crate::model::*;
use crate::runtime::Runtime;
use crate::{cli, diagnostics, eval, modules};
use std::collections::BTreeSet;
use std::{fs, path::Path};

mod coverage;

#[derive(Default)]
struct Options {
    allowed: BTreeSet<String>,
    coverage: bool,
}

fn options(args: &[String]) -> Option<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--coverage" => options.coverage = true,
            "--allow" => {
                let command = args.next()?;
                if command.is_empty() || command == "*" || command.starts_with("--") {
                    return None;
                }
                options.allowed.insert(command.clone());
            }
            _ => return None,
        }
    }
    Some(options)
}

pub fn command(args: &[String]) -> u8 {
    let [_, root, flags @ ..] = args else {
        eprintln!("usage: clot test FILE|DIR [--coverage] [--allow COMMAND]");
        return 1;
    };
    let Some(options) = options(flags) else {
        eprintln!("expected --allow COMMAND or --coverage");
        return 1;
    };
    let paths = match cli::files(root) {
        Ok(paths) => paths,
        Err(d) => {
            diagnostics::report(&d);
            return 1;
        }
    };
    let recursive = Path::new(root).is_dir();
    let mut ran = false;
    let mut failed = false;
    for file in &paths {
        let contract;
        let path = if let Some(base) = file.strip_suffix(".impl.clot") {
            contract = format!("{base}.clot");
            if recursive && paths.contains(&contract) {
                continue;
            }
            &contract
        } else {
            file
        };
        match run_file(path, recursive, &options) {
            Ok(FileResult::Empty) => continue,
            Ok(FileResult::Passed) => ran = true,
            Ok(FileResult::Failed) => failed = true,
            Err(d) => {
                diagnostics::report(&d);
                failed = true;
            }
        }
    }
    if !ran && !failed {
        eprintln!("{root}: no tests found");
        return 1;
    }
    failed.into()
}

enum FileResult {
    Empty,
    Passed,
    Failed,
}

fn run_file(path: &str, recursive: bool, options: &Options) -> Checked<FileResult> {
    let program = crate::load(path, false)?;
    let module = &program.module;
    if module.tests.is_empty() {
        if recursive {
            return Ok(FileResult::Empty);
        }
        let end = fs::metadata(path)
            .map_err(|e| error(&Span::default(), format!("{path}: {e}")))?
            .len() as usize;
        return Err(error(
            &Span {
                file: path.into(),
                start: end,
                end,
            },
            "no tests found",
        ));
    }
    if recursive {
        println!("{path}");
    }
    let script =
        fs::canonicalize(path).map_err(|e| error(&module.tests[0].title.span, e.to_string()))?;
    let mut hits = options.coverage.then(BTreeSet::new);
    let mut passed = 0;
    for test in &module.tests {
        let mut runtime = Runtime {
            testing: true,
            allowed: options.allowed.clone(),
            script: script.to_string_lossy().into_owned(),
            hits: hits.take(),
            ..Runtime::default()
        };
        match run_case(module, test, &mut runtime) {
            Ok(()) => {
                passed += 1;
                println!("ok {}", test.title.text);
            }
            Err(d) => {
                println!("FAIL {}", test.title.text);
                diagnostics::report(&d);
            }
        }
        hits = runtime.hits;
    }
    let failed = module.tests.len() - passed;
    println!("{passed} passed, {failed} failed");
    if let Some(hits) = hits {
        coverage::report(module, &hits)?;
    }
    Ok(if failed == 0 {
        FileResult::Passed
    } else {
        FileResult::Failed
    })
}

fn run_case(module: &Module, test: &Test, runtime: &mut Runtime) -> Checked<()> {
    modules::substitutions(module, test, runtime)?;
    match eval::block(module, &test.body, runtime) {
        Ok(Value::Err(d, _)) | Err(Failure::Invalid(d) | Failure::Raised(d, _)) => Err(d),
        Err(Failure::Exit(_)) => Err(error(&test.title.span, "cannot exit during a test")),
        Ok(_) => Ok(()),
    }
}
