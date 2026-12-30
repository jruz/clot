use super::arguments::{base, optional, source_name};
use crate::model::*;
use serde_json::json;
use std::fs;

pub(super) fn flag(arg: &str) -> bool {
    matches!(arg, "--help" | "-h")
}

pub(super) fn requested(f: &Function, args: &[String]) -> bool {
    if f.raw {
        return false;
    }
    if f.params.iter().any(|p| p.rest) {
        return args.first().is_some_and(|a| flag(a));
    }
    args.iter().take_while(|a| *a != "--").any(|a| flag(a))
}

fn description(source: &str, at: usize) -> String {
    let mut lines: Vec<_> = source
        .get(..at)
        .unwrap_or_default()
        .rsplit('\n')
        .skip(1)
        .map_while(|l| l.trim().strip_prefix("///").map(str::trim))
        .collect();
    lines.reverse();
    lines.join("\n")
}

fn inline(source: &str, at: usize) -> &str {
    let Some((head, comment)) = source
        .get(at..)
        .unwrap_or_default()
        .lines()
        .next()
        .and_then(|line| line.split_once("//"))
    else {
        return "";
    };
    if head.contains('{')
        || head
            .split_once(',')
            .is_some_and(|(_, tail)| !tail.trim().is_empty())
    {
        return "";
    }
    comment.trim()
}

fn schema(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        Kind::Let(_, _, inner) | Kind::Unwrap(inner) | Kind::Field(inner, _) => schema(inner),
        Kind::Stage(_, input, _) => schema(input),
        Kind::Call(id, args) if id.text == "cli" => args.first().map(|arg| arg.ty.as_str()),
        Kind::Call(_, args) => args.iter().find_map(schema),
        _ => None,
    }
}

fn parameters(module: &Module, f: &Function) -> Vec<Parameter> {
    if !f.params.is_empty() || f.name.text != "main" {
        return f.params.clone();
    }
    let Some(name) = f.body.iter().flatten().find_map(schema) else {
        return vec![];
    };
    let Some(TypeKind::Record(fields)) = module
        .types
        .iter()
        .find(|t| t.name.text == name)
        .map(|t| &t.kind)
    else {
        return vec![];
    };
    let mut params: Vec<_> = fields
        .iter()
        .map(|(key, ty)| Parameter {
            name: key.clone(),
            ty: ty.clone(),
            flag: (key.text != "command").then(|| format!("--{}", key.text)),
            short: None,
            rest: false,
        })
        .collect();
    params.sort_by_key(|p| p.flag.is_some());
    params
}

fn label(p: &Parameter, detailed: bool) -> String {
    let ty = base(&p.ty.text);
    let ty = source_name(ty);
    let repeated = p.ty.text.starts_with("List<");
    let mut label = match &p.flag {
        Some(long) => {
            let mut s = match &p.short {
                Some(short) if detailed => format!("{short}, {long}"),
                _ => long.clone(),
            };
            if ty != "Bool" || repeated {
                s.push_str(&format!(" <{ty}>"))
            }
            s
        }
        None => format!("<{}: {ty}>", p.name.text),
    };
    if p.rest {
        label.insert_str(0, "...")
    } else if repeated {
        label.push_str("...")
    }
    if !detailed && optional(p) {
        format!("[{label}]")
    } else {
        label
    }
}

fn choices<'a>(module: &'a Module, ty: &str) -> Vec<&'a str> {
    let Some(TypeKind::Enum(tags)) = module
        .types
        .iter()
        .find(|t| t.name.text == ty)
        .map(|t| &t.kind)
    else {
        return vec![];
    };
    let mut names: Vec<_> = tags
        .iter()
        .filter(|(_, payload)| payload.is_none())
        .map(|(tag, _)| source_name(&tag.text))
        .collect();
    names.sort_unstable();
    names
}

struct Help<'a> {
    name: &'a str,
    usage: String,
    description: String,
    params: &'a [Parameter],
    module: &'a Module,
    source: &'a str,
    file: &'a str,
}

fn details<'a>(
    module: &'a Module,
    f: &'a Function,
    name: &'a str,
    source: &'a str,
    params: &'a [Parameter],
) -> Help<'a> {
    let mut usage = format!("clot {name}");
    for p in params {
        usage.push(' ');
        usage.push_str(&label(p, false));
    }
    Help {
        name,
        usage,
        description: description(source, f.name.span.start),
        params,
        module,
        source,
        file: &f.name.span.file,
    }
}

fn summary<'a>(info: &'a Help) -> &'a str {
    info.description
        .split_once('\n')
        .map_or(&info.description, |(first, _)| first)
}

fn comment<'a>(info: &Help<'a>, p: &Parameter) -> &'a str {
    if p.name.span.file.as_ref() == info.file {
        inline(info.source, p.name.span.start)
    } else {
        ""
    }
}

fn json(info: &Help) -> serde_json::Value {
    let arguments: Vec<_> = info
        .params
        .iter()
        .map(|p| {
            let ty = base(&p.ty.text);
            json!({
                "name":p.name.text,
                "ty":source_name(ty),
                "flag":p.flag.as_deref().unwrap_or(""),
                "short":p.short.as_deref().unwrap_or(""),
                "required":!optional(p),
                "repeatable":p.ty.text.starts_with("List<"),
                "rest":p.rest,
                "choices":choices(info.module,ty),
                "description":comment(info,p)
            })
        })
        .collect();
    json!({"name":info.name,"usage":info.usage,"description":info.description,"summary":summary(info),"arguments":arguments})
}

fn print_help(info: &Help) {
    if !info.description.is_empty() {
        println!("{}\n", info.description)
    }
    println!("Usage: {}", info.usage);
    for p in info.params {
        print!("\n  {}", label(p, true));
        let comment = comment(info, p);
        if !comment.is_empty() {
            print!("  {comment}")
        }
        let choices = choices(info.module, base(&p.ty.text));
        if !choices.is_empty() {
            print!("  [{}]", choices.join(", "))
        }
    }
    println!("\n  -h, --help  Show help (add --json for structured output)");
}

fn source(f: &Function) -> Checked<String> {
    let path = &f.name.span.file;
    fs::read_to_string(path.as_ref())
        .map_err(|e| super::problem(format!("cannot read {path}: {e}")))
}

pub(super) fn show(module: &Module, f: &Function, name: &str, args: &[String]) -> Checked<()> {
    let source = source(f)?;
    let params = parameters(module, f);
    let info = details(module, f, name, &source, &params);
    if args.iter().any(|a| a == "--json") {
        println!("{}", json(&info));
    } else {
        print_help(&info);
    }
    Ok(())
}

pub(super) fn list(module: &Module, args: &[String]) -> Checked<()> {
    let structured = args.iter().any(|a| a == "--json");
    let mut tasks: Vec<_> = module
        .functions
        .iter()
        .filter(|f| super::exported(f))
        .collect();
    tasks.sort_by_key(|f| &f.name.text);
    let mut commands = Vec::new();
    let mut sources = std::collections::BTreeMap::new();
    for f in tasks {
        let path = &f.name.span.file;
        if !sources.contains_key(path) {
            sources.insert(path, source(f)?);
        }
        let name = f.name.text.replace('_', "-");
        let info = details(module, f, &name, &sources[path], &f.params);
        commands.push(if structured {
            json(&info).to_string()
        } else {
            let mut line = format!("  {}", &info.usage[5..]);
            let summary = summary(&info);
            if !summary.is_empty() {
                line.push_str(&format!("  {summary}"))
            }
            line
        });
    }
    if structured {
        println!("[{}]", commands.join(","));
    } else {
        println!("{USAGE}");
        for command in commands {
            println!("{command}");
        }
    }
    Ok(())
}

const USAGE: &str = "Usage: clot [--effects|--dry-run|--confirm] TASK [ARG...]
       clot [--effects|--dry-run|--confirm] run FILE [-- ARGS...]
       clot FILE [ARG...]
       clot check [--changed] [FILE|DIR] [--json] [--strict]
       clot explain CODE
       clot graph FILE --json
       clot inspect|callers|dependencies|impact|context FILE PATH::NAME --json
       clot effects|fingerprint FILE --json
       clot test FILE|DIR [--coverage] [--allow COMMAND]
       clot fmt FILE
       clot fmt --check FILE|DIR
       clot vm|emit-c FILE
       clot doc [FILE] [--json|--html|--test] [--check] [--coverage] [--search TEXT]
       clot diff OLD.clot NEW.clot [--json]
       clot merge BASE OURS THEIRS [--apply]
       clot --version
       Directory checks and tests recurse through .clot files.
       Add --json for structured help or effect previews.";
