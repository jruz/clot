mod diff;
mod html;
mod metadata;

use crate::{diagnostics, model::*, testing};
use serde_json::{Value as Json, json};
use std::{fs, path::Path};

const DOC_USAGE: &str =
    "usage: clot doc [FILE] [--json|--html|--test] [--check] [--coverage] [--search TEXT]";

struct Source {
    path: String,
    text: String,
    module: Module,
}
struct Entry {
    name: String,
    signature: String,
    result: String,
    description: String,
    arguments: Vec<metadata::Argument>,
    location: String,
}
struct Api {
    path: String,
    functions: Vec<Entry>,
    documented: usize,
    externs: Vec<String>,
    examples: Vec<String>,
}

fn read(file: &str) -> Result<Source, u8> {
    let text = fs::read_to_string(file).map_err(|_| {
        eprintln!("{file}: cannot read UTF-8 source");
        1u8
    })?;
    let path = Path::new(file)
        .components()
        .filter(|part| *part != std::path::Component::CurDir)
        .collect::<std::path::PathBuf>()
        .display()
        .to_string();
    let program = crate::compile(&path, &text).map_err(|error| {
        diagnostics::report(&error);
        1u8
    })?;
    Ok(Source {
        path,
        text,
        module: program.module,
    })
}

fn public_api(source: Source, query: &str) -> Api {
    let mut functions: Vec<_> = source
        .module
        .functions
        .iter()
        .filter(|f| f.name.text == "main" || (f.public && !f.name.text.contains(':')))
        .filter_map(|f| metadata::entry(&source, f, query))
        .collect();
    functions.sort_by(|a, b| a.name.cmp(&b.name));
    let documented = functions
        .iter()
        .filter(|entry| !entry.description.is_empty())
        .count();
    Api {
        path: source.path,
        functions,
        documented,
        externs: source
            .module
            .externs
            .into_iter()
            .map(|command| command.text)
            .collect(),
        examples: source
            .module
            .tests
            .into_iter()
            .map(|example| example.title.text)
            .collect(),
    }
}

fn json_entry(entry: &Entry) -> Json {
    let arguments: Vec<_> = entry
        .arguments
        .iter()
        .map(metadata::json_argument)
        .collect();
    json!({
        "name": entry.name,
        "signature": entry.signature,
        "result": entry.result,
        "description": entry.description,
        "arguments": arguments,
        "location": entry.location,
    })
}

fn json_api(api: &Api) -> Json {
    let functions: Vec<_> = api.functions.iter().map(json_entry).collect();
    json!({
        "path": api.path,
        "functions": functions,
        "documented": api.documented,
        "externs": api.externs,
        "examples": api.examples,
    })
}

fn show(api: &Api, coverage: bool, check: bool) {
    for entry in &api.functions {
        if check && entry.description.is_empty() {
            println!("{}: missing description for {}", entry.location, entry.name);
        }
        if check || coverage {
            continue;
        }
        println!("{}", entry.signature);
        if !entry.description.is_empty() {
            println!("  {}", entry.description.replace('\n', "\n  "));
        }
        for arg in &entry.arguments {
            if !arg.description.is_empty() {
                println!("  {}: {}", arg.name, arg.description);
            }
        }
    }
    if coverage || check {
        println!(
            "{}/{} functions documented",
            api.documented,
            api.functions.len()
        );
    }
}

struct Options<'a> {
    file: Option<&'a str>,
    query: &'a str,
}

fn options(args: &[String]) -> Result<Option<Options<'_>>, u8> {
    let mut file = None;
    let mut query = "";
    let mut flags = args.iter().skip(1);
    while let Some(arg) = flags.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{DOC_USAGE}");
                return Ok(None);
            }
            "--search" => {
                let Some(term) = flags.next().filter(|term| !term.starts_with('-')) else {
                    eprintln!("{DOC_USAGE}");
                    return Err(1);
                };
                query = term;
            }
            "--html" | "--json" | "--coverage" | "--check" | "--test" => (),
            path if !path.starts_with('-') && file.is_none() => file = Some(path),
            _ => {
                eprintln!("{DOC_USAGE}");
                return Err(1);
            }
        }
    }
    Ok(Some(Options { file, query }))
}

fn doc(args: &[String]) -> Result<(), u8> {
    let Some(Options { file, query }) = options(args)? else {
        return Ok(());
    };
    let source = read(file.unwrap_or("tasks.clot"))?;
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    if has("--test") {
        if args.len() != 2 + usize::from(file.is_some()) || source.module.tests.is_empty() {
            eprintln!("--test requires inline tests and no other options");
            return Err(1);
        }
        return match testing::command(&["test".into(), source.path]) {
            0 => Ok(()),
            status => Err(status),
        };
    }
    let api = public_api(source, query);
    let check = has("--check");
    if has("--html") {
        if has("--json") || has("--coverage") || check {
            eprintln!("{DOC_USAGE}");
            return Err(1);
        }
        print!("{}", html::page(&api));
        return Ok(());
    }
    if has("--json") {
        println!("{}", json_api(&api));
    } else {
        show(&api, has("--coverage"), check);
    }
    if !query.is_empty() && api.functions.is_empty() {
        eprintln!("no matching function");
        return Err(1);
    }
    if check && api.documented != api.functions.len() {
        return Err(1);
    }
    Ok(())
}

pub fn command(args: &[String]) -> u8 {
    let result = match args.first().map(String::as_str) {
        Some("doc") => doc(args),
        Some("diff") => diff::command(args),
        _ => return 1,
    };
    match result {
        Ok(()) => 0,
        Err(status) => status,
    }
}
