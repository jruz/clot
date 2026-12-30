use crate::model::{Checked, Diagnostic, Function, Module, Token, error};
use crate::review::{Mode, Review};
use crate::{diagnostics, effects, graph, parser};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};

#[derive(thiserror::Error, Debug)]
enum MergeError {
    #[error("{path}: {source}")]
    File { path: String, source: io::Error },
    #[error(transparent)]
    Output(#[from] io::Error),
    #[error(transparent)]
    Invalid(#[from] Diagnostic),
    #[error("ambiguous merge: changes outside function definitions")]
    Outside,
    #[error("conflicting edits")]
    Conflict,
    #[error("merge failed strict check; no changes written")]
    Strict(Diagnostic),
    #[error("{0} changed during merge")]
    Stale(String),
}

#[derive(PartialEq)]
struct Parameter {
    name: String,
    ty: String,
    flag: Option<String>,
    short: Option<String>,
    rest: bool,
}

#[derive(PartialEq)]
struct Contract {
    public: bool,
    explicit: bool,
    raw: bool,
    params: Vec<Parameter>,
    result: String,
    declared: Option<Vec<String>>,
    inferred: Vec<String>,
}

struct Part<'a> {
    start: usize,
    text: &'a str,
    header: String,
    contract: Contract,
    id: String,
}

struct Snapshot<'a> {
    source: &'a str,
    outside: Vec<&'a str>,
    order: Vec<String>,
    parts: BTreeMap<String, Part<'a>>,
    callers: BTreeMap<String, Vec<String>>,
}

fn contract(module: &Module, f: &Function) -> Contract {
    let params = f
        .params
        .iter()
        .map(|p| Parameter {
            name: p.name.text.clone(),
            ty: p.ty.text.clone(),
            flag: p.flag.clone(),
            short: p.short.clone(),
            rest: p.rest,
        })
        .collect();
    let declared = f.needs.as_ref().map(|needs| {
        let mut names: Vec<_> = needs.iter().map(|n| n.text.clone()).collect();
        names.sort();
        names
    });
    Contract {
        public: f.public,
        explicit: f.output.is_some(),
        raw: f.raw,
        params,
        result: f.result.clone(),
        declared,
        inferred: effects::required(module, &f.name.text),
    }
}

fn leading_comments(source: &str, at: usize) -> usize {
    let mut lines = source[..at].rsplit('\n');
    let prefix = lines.next().unwrap();
    if !prefix.trim().is_empty() {
        return at;
    }
    let mut start = at;
    let mut line = at - prefix.len();
    for comment in lines.take_while(|line| line.trim_start().starts_with("//")) {
        line -= comment.len() + 1;
        start = line;
    }
    start
}

fn header_end(tokens: &[Token], f: &Function) -> Checked<usize> {
    if f.body.is_none() {
        return Ok(f.span.end);
    }
    let end = tokens.partition_point(|token| token.span.end <= f.span.end);
    let mut depth = 0;
    for i in (1..end).rev() {
        match tokens[i].text.as_str() {
            "}" => depth += 1,
            "{" if depth == 1 => return Ok(tokens[i - 1].span.end),
            "{" => depth -= 1,
            _ => (),
        }
    }
    Err(error(&f.span, "cannot identify function header"))
}

fn snapshot<'a>(path: &str, source: &'a str) -> Checked<Snapshot<'a>> {
    let module = crate::compile_module(path, source, true)?.module;
    let tokens = parser::lex(path, source)?;
    let callers = graph::definitions(&module)
        .into_iter()
        .map(|d| (d.id, d.callers))
        .collect();
    let mut file = Snapshot {
        source,
        outside: Vec::new(),
        order: Vec::new(),
        parts: BTreeMap::new(),
        callers,
    };
    let mut cursor = 0;
    for f in module
        .functions
        .iter()
        .filter(|f| f.span.file.as_ref() == path)
    {
        let name = &f.name.text;
        let id = format!("{path}::{name}");
        let start = leading_comments(source, f.span.start);
        if start < cursor || !file.callers.contains_key(&id) {
            return Err(error(
                &f.span,
                format!("cannot identify all definitions in {path}"),
            ));
        }
        let mut end = f.span.end;
        let tail = source[end..].split('\n').next().unwrap();
        if tail.trim_start().starts_with("//") {
            end += tail.len();
        }
        let contract = contract(&module, f);
        let mut header = source[f.span.start..header_end(&tokens, f)?].to_owned();
        if !contract.explicit {
            header.push_str(&format!(" (inferred: {})", contract.result));
        }
        if !contract.inferred.is_empty() {
            header.push_str(&format!(" effects: {}", contract.inferred.join(", ")));
        }
        let gap = source[cursor..start].trim();
        if !gap.is_empty() {
            file.outside.push(gap);
        }
        file.order.push(name.clone());
        file.parts.insert(
            name.clone(),
            Part {
                start,
                text: &source[start..end],
                header,
                contract,
                id,
            },
        );
        cursor = end;
    }
    let tail = source[cursor..].trim();
    if !tail.is_empty() {
        file.outside.push(tail);
    }
    Ok(file)
}

fn affected<'a>(file: &'a Snapshot, name: &str) -> BTreeSet<&'a str> {
    let mut callers = BTreeSet::new();
    let Some(part) = file.parts.get(name) else {
        return callers;
    };
    let mut pending = vec![part.id.as_str()];
    while let Some(id) = pending.pop() {
        for caller in file.callers.get(id).into_iter().flatten() {
            if caller != &part.id && callers.insert(caller.as_str()) {
                pending.push(caller);
            }
        }
    }
    callers
}

fn conflicts(name: &str, files: [&Snapshot; 3]) -> bool {
    let parts = files.map(|file| file.parts.get(name));
    let [base, ours, theirs] = parts.map(|part| part.map(|p| p.text));
    let overlap = base != ours && base != theirs && ours != theirs;
    let [original, left, right] = parts.map(|part| part.map(|p| &p.contract));
    let changed = original.is_some() && (original != left || original != right);
    if !overlap && !changed {
        return false;
    }
    let kind = match (overlap, left != right) {
        (true, true) => "incompatible contracts",
        (true, false) => "ambiguous edits",
        (false, _) => "contract changed",
    };
    eprintln!("{name}: {kind}");
    if left != right {
        for (side, part) in [("ours", parts[1]), ("theirs", parts[2])] {
            eprintln!("  {side}: {}", part.map_or("removed", |p| &p.header));
        }
    }
    let callers: BTreeSet<_> = files
        .into_iter()
        .flat_map(|file| affected(file, name))
        .collect();
    for id in callers {
        eprintln!("  affected caller: {id}");
    }
    overlap
}

fn preview(base: &Snapshot, ours: &Snapshot, theirs: &Snapshot) -> Result<String, MergeError> {
    if base.outside != ours.outside || base.outside != theirs.outside {
        return Err(MergeError::Outside);
    }
    let mut seen = BTreeSet::new();
    let mut conflict = false;
    for name in ours.order.iter().chain(&theirs.order).chain(&base.order) {
        if seen.insert(name) {
            conflict |= conflicts(name, [base, ours, theirs]);
        }
    }
    if conflict {
        return Err(MergeError::Conflict);
    }
    let mut merged = String::new();
    let mut cursor = 0;
    for name in &ours.order {
        let part = &ours.parts[name];
        let replacement = theirs.parts.get(name).map(|p| p.text);
        if base.parts.get(name).map(|p| p.text) != Some(part.text) || replacement == Some(part.text)
        {
            continue;
        }
        merged.push_str(&ours.source[cursor..part.start]);
        cursor = part.start + part.text.len();
        if let Some(text) = replacement {
            merged.push_str(text);
            if cursor < ours.source.len() && !ours.source[cursor..].starts_with(['\n', '\r']) {
                merged.push('\n');
            }
        }
    }
    merged.push_str(&ours.source[cursor..]);
    for name in &theirs.order {
        if !base.parts.contains_key(name) && !ours.parts.contains_key(name) {
            merged.push('\n');
            merged.push_str(theirs.parts[name].text);
            merged.push('\n');
        }
    }
    Ok(merged)
}

fn read(path: &str) -> Result<String, MergeError> {
    fs::read_to_string(path).map_err(|source| MergeError::File {
        path: path.into(),
        source,
    })
}

fn merge(args: &[String], apply: bool) -> Result<(), MergeError> {
    let path = &args[2];
    let original = read(&args[1])?;
    let source = read(path)?;
    let incoming = read(&args[3])?;
    let base = snapshot(path, &original)?;
    let ours = snapshot(path, &source)?;
    let theirs = snapshot(path, &incoming)?;
    let merged = preview(&base, &ours, &theirs)?;
    crate::compile(path, &merged).map_err(MergeError::Strict)?;
    if !apply {
        io::stdout().write_all(merged.as_bytes())?;
        return Ok(());
    }
    if read(path)? != source {
        return Err(MergeError::Stale(path.clone()));
    }
    if merged != source {
        fs::write(path, merged).map_err(|source| MergeError::File {
            path: path.clone(),
            source,
        })?;
    }
    Ok(())
}

pub fn command(args: &[String], review: Review) -> u8 {
    let apply = args.len() == 5 && args[4] == "--apply";
    if review.mode != Mode::Run || (args.len() != 4 && !apply) {
        eprintln!("usage: clot merge BASE OURS THEIRS [--apply] (writes OURS only with --apply)");
        return u8::from(!(args.len() == 2 && matches!(args[1].as_str(), "-h" | "--help")));
    }
    match merge(args, apply) {
        Ok(()) => return 0,
        Err(MergeError::Conflict) => (),
        Err(MergeError::Invalid(d)) => diagnostics::report(&d),
        Err(err) => {
            if let MergeError::Strict(d) = &err {
                diagnostics::report(d);
            }
            eprintln!("{err}");
        }
    }
    1
}
