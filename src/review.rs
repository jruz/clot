mod analysis;
mod sites;

use crate::model::*;
use crate::{diagnostics, graph};
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use std::io::{self, IsTerminal, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Run,
    Effects,
    Preview,
    Confirm,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Review {
    pub mode: Mode,
    pub json: bool,
}

fn flag(arg: &str) -> Option<Mode> {
    match arg {
        "--effects" => Some(Mode::Effects),
        "--dry-run" => Some(Mode::Preview),
        "--confirm" => Some(Mode::Confirm),
        _ => None,
    }
}

pub fn options(args: &mut Vec<String>) -> Result<Review, u8> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut modes = args[..end].iter().filter_map(|a| flag(a));
    let Some(mode) = modes.next() else {
        return Ok(Review {
            mode: Mode::Run,
            json: false,
        });
    };
    if modes.next().is_some() {
        eprintln!("choose one of --effects, --dry-run or --confirm");
        return Err(1);
    }
    let json = args[..end].iter().any(|a| a == "--json");
    if mode == Mode::Confirm && json {
        eprintln!("--confirm requires a terminal preview");
        return Err(1);
    }
    let rest: Vec<_> = args[..end]
        .iter()
        .filter(|a| flag(a).is_none() && *a != "--json")
        .chain(&args[end..])
        .cloned()
        .collect();
    if rest.is_empty()
        || rest[0] == "run" && rest.len() < 2
        || rest.len() > 1 && matches!(rest[0].as_str(), "test" | "vm" | "fmt")
    {
        eprintln!("usage: clot --effects|--dry-run|--confirm TASK | run FILE");
        return Err(1);
    }
    *args = rest;
    Ok(Review { mode, json })
}

pub fn inspect(
    module: &Module,
    f: &Function,
    bound: &[Value],
    args: &[String],
    review: Review,
) -> Checked<bool> {
    if review.mode == Mode::Run {
        return Ok(true);
    }
    let plan = analysis::inspect(module, f, bound, args, review.mode == Mode::Effects)?;
    let confirm = review.mode == Mode::Confirm;
    if confirm && review.json {
        return Err(error(&f.name.span, "--confirm requires a terminal preview"));
    }
    let text = sites::render(plan, review.json);
    if !confirm {
        writeln!(io::stdout().lock(), "{text}").map_err(|e| error(&f.name.span, e.to_string()))?;
        return Ok(false);
    }
    if !approve(&text).map_err(|e| error(&f.name.span, e.to_string()))? {
        return Err(error(&f.name.span, "execution cancelled"));
    }
    Ok(true)
}

fn approve(text: &str) -> io::Result<bool> {
    let mut output = io::stderr().lock();
    writeln!(output, "{text}")?;
    if !io::stdin().is_terminal() || !output.is_terminal() {
        writeln!(output, "confirmation requires a terminal")?;
        return Ok(false);
    }
    writeln!(output, "Run now? Type yes to continue:")?;
    output.flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim() == "yes")
}

pub fn command(args: &[String]) -> u8 {
    if args.len() != 3 || args[2] != "--json" {
        eprintln!("usage: clot effects FILE --json");
        return 1;
    }
    let program = match crate::load(&args[1], false) {
        Ok(p) => p,
        Err(e) => {
            diagnostics::report(&e);
            return 1;
        }
    };
    let definitions = graph::definitions(&program.module);
    let indices: HashMap<_, _> = definitions
        .iter()
        .enumerate()
        .map(|(i, d)| (&d.id, i))
        .collect();
    let mut inferred: Vec<BTreeSet<_>> = definitions
        .iter()
        .map(|d| d.direct.iter().collect())
        .collect();
    let mut pending: Vec<_> = (0..definitions.len())
        .filter(|&i| !inferred[i].is_empty())
        .collect();
    while let Some(i) = pending.pop() {
        let effects = inferred[i].clone();
        for caller in &definitions[i].callers {
            let Some(&j) = indices.get(caller) else {
                eprintln!("incomplete effect graph");
                return 1;
            };
            let before = inferred[j].len();
            inferred[j].extend(&effects);
            if inferred[j].len() != before {
                pending.push(j)
            }
        }
    }
    let report: Vec<_> = definitions
        .iter()
        .zip(inferred)
        .map(|(d, effects)| {
            json!({
                "id": d.id,
                "declared": d.declared,
                "direct": d.direct,
                "inferred": effects,
            })
        })
        .collect();
    println!("{}", json!({"definitions":report}));
    0
}
