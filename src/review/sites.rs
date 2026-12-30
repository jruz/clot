use crate::model::{Span, error};
use serde_json::json;
use std::collections::HashMap;
use std::fmt::Write;

pub(super) const DYNAMIC: &str = "<dynamic>";

struct Site {
    kind: String,
    target: String,
    location: String,
    conditional: bool,
}

#[derive(Default)]
pub(super) struct Sites {
    entries: Vec<Site>,
    seen: HashMap<(Span, String, String), usize>,
}

pub(super) fn note(sites: &mut Sites, span: &Span, conditional: bool, kind: &str, target: &str) {
    let key = (span.clone(), kind.to_owned(), target.to_owned());
    if let Some(&i) = sites.seen.get(&key) {
        sites.entries[i].conditional &= conditional;
        return;
    }
    sites.seen.insert(key, sites.entries.len());
    let info = crate::diagnostics::json(&error(span, "effect site"));
    let start = &info["range"]["start"];
    let location = match (start["line"].as_u64(), start["column"].as_u64()) {
        (Some(line), Some(column)) => format!("{}:{line}:{column}", span.file),
        _ => format!("{}:byte {}", span.file, span.start),
    };
    sites.entries.push(Site {
        kind: kind.to_owned(),
        target: target.to_owned(),
        location,
        conditional,
    });
}

pub(super) fn origin(url: &str) -> &str {
    let Some(("https" | "http", rest)) = url.split_once("://") else {
        return DYNAMIC;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap();
    if authority
        .bytes()
        .any(|b| matches!(b, b'@' | b'\\' | 0..=32))
    {
        return "<redacted>";
    }
    &url[..url.len() - rest.len() + authority.len()]
}

pub(super) fn render(sites: Sites, json: bool) -> String {
    if json {
        let entries: Vec<_> = sites
            .entries
            .iter()
            .map(|s| {
                json!({
                    "kind": s.kind,
                    "target": s.target,
                    "location": s.location,
                    "conditional": s.conditional,
                    "dynamic": s.target == DYNAMIC,
                })
            })
            .collect();
        return serde_json::Value::Array(entries).to_string();
    }
    let mut text = String::from("Effect preview (external commands are opaque):\n");
    for site in &sites.entries {
        let certainty = if site.conditional {
            "Conditional"
        } else {
            "Expected"
        };
        let label = if site.target == DYNAMIC {
            DYNAMIC.to_owned()
        } else {
            json!(site.target).to_string()
        };
        writeln!(
            text,
            "  {certainty}  {}  {label}  {}",
            site.kind,
            json!(site.location)
        )
        .unwrap();
    }
    write!(
        text,
        "{} potential effects. No script effects executed.",
        sites.entries.len()
    )
    .unwrap();
    text
}
