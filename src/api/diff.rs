use super::{Api, public_api, read};
use serde_json::json;

#[derive(Default)]
struct Changes {
    removed: Vec<String>,
    changed: Vec<String>,
    added: Vec<String>,
    dependencies: Vec<String>,
}

fn compare(before: Api, after: Api) -> Changes {
    let mut diff = Changes::default();
    for old in &before.functions {
        let Some(current) = after.functions.iter().find(|f| f.name == old.name) else {
            diff.removed.push(old.signature.clone());
            continue;
        };
        if old.signature != current.signature {
            diff.changed
                .push(format!("{} => {}", old.signature, current.signature));
            continue;
        }
        for (a, b) in old.arguments.iter().zip(&current.arguments) {
            if a.choices != b.choices {
                diff.changed
                    .push(format!("{}: {} choices changed", old.name, a.name));
            }
        }
    }
    diff.added = after
        .functions
        .into_iter()
        .filter(|f| !before.functions.iter().any(|old| old.name == f.name))
        .map(|f| f.signature)
        .collect();
    diff.dependencies = after
        .externs
        .into_iter()
        .filter(|cmd| !before.externs.contains(cmd))
        .collect();
    diff
}

fn show(diff: Changes, machine: bool) {
    let suggestion =
        if !diff.removed.is_empty() || !diff.changed.is_empty() || !diff.dependencies.is_empty() {
            "major"
        } else if !diff.added.is_empty() {
            "minor"
        } else {
            "patch"
        };
    if machine {
        let result = json!({
            "removed": diff.removed,
            "changed": diff.changed,
            "added": diff.added,
            "dependencies": diff.dependencies,
            "suggestion": suggestion,
        });
        println!("{result}");
        return;
    }
    for (label, items) in [
        ("Removed", diff.removed),
        ("Changed", diff.changed),
        ("Added", diff.added),
        ("New external", diff.dependencies),
    ] {
        for item in items {
            println!("{label}: {item}");
        }
    }
    println!("Suggested bump (functions and declared commands): {suggestion}");
}

pub(super) fn command(args: &[String]) -> Result<(), u8> {
    if args.len() != 3 && !(args.len() == 4 && args[3] == "--json") {
        eprintln!("usage: clot diff OLD.clot NEW.clot [--json]");
        if args.len() == 2 && matches!(args[1].as_str(), "--help" | "-h") {
            return Ok(());
        }
        return Err(1);
    }
    let before = public_api(read(&args[1])?, "");
    let after = public_api(read(&args[2])?, "");
    show(compare(before, after), args.len() == 4);
    Ok(())
}
