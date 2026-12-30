use crate::model::{self, Checked, Diagnostic, Span};
use crate::{diagnostics, graph};
use serde_json::{Value, json};
use std::{env, fs};

mod cache;
mod fingerprint;
mod impact;
#[path = "system/sri.rs"]
mod sri;

const VERSION: &str = env!("CARGO_PKG_VERSION");
fn target() -> String {
    format!("{}-{}", env::consts::ARCH, env::consts::OS)
}
fn hash(value: Value) -> String {
    const BASE64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let encoded = sri::digest(value.to_string().into_bytes());
    let mut result = String::with_capacity(64);
    let mut bits = 0u32;
    let mut count = 0;
    for ch in encoded[7..].bytes().take(43) {
        bits = (bits << 6) | BASE64.iter().position(|&b| b == ch).unwrap() as u32;
        count += 6;
        while count >= 4 && result.len() < 64 {
            count -= 4;
            result.push(b"0123456789abcdef"[((bits >> count) & 15) as usize] as char);
        }
    }
    result
}

pub fn command(args: &[String]) -> u8 {
    if args.len() != 3 || args[2] != "--json" {
        eprintln!("usage: clot fingerprint FILE --json");
        return 1;
    }
    match report(&args[1]) {
        Ok(result) => {
            println!("{result}");
            0
        }
        Err(error) => {
            diagnostics::report(&error);
            1
        }
    }
}
fn report(path: &str) -> Checked<Value> {
    let module = crate::load(path, false)?.module;
    let defs = graph::definitions(&module);
    let result = fingerprint::compute(&module, &defs)?;
    Ok(
        json!({"compiler":VERSION,"target":target(),"definitions":result.definitions,"groups":result.groups}),
    )
}

pub fn check(paths: &[String], strict: bool) -> (Vec<Diagnostic>, Vec<Value>) {
    let mut errors = Vec::new();
    let mut changes = Vec::new();
    let cache = cache::open(strict);
    for path in paths {
        let outcome = match &cache {
            Some(cache) => changed(path, strict, cache).map(Some),
            None => crate::load(path, !strict).map(|_| None),
        };
        match outcome {
            Ok(Some(report)) => changes.push(report),
            Ok(None) => (),
            Err(error) => errors.push(error),
        }
    }
    (errors, changes)
}
fn source(file: &str) -> Checked<String> {
    fs::read_to_string(file).map_err(|cause| {
        let message = if cause.kind() == std::io::ErrorKind::InvalidData {
            "expected UTF-8"
        } else {
            "cannot read source"
        };
        model::error(
            &Span {
                file: file.into(),
                ..Span::default()
            },
            message,
        )
    })
}
fn changed(path: &str, strict: bool, cache: &cache::Cache) -> Checked<Value> {
    let text = source(path)?;
    let mut module = crate::modules::link(path, &text)?;
    crate::contracts::validate(&mut module, !strict)?;
    let reused = cache::validate(cache, &mut module, path, &text)?;
    let defs = graph::definitions(&module);
    let report = fingerprint::compute(&module, &defs)?;
    let baseline = cache::baseline(cache, path);
    let previous = cache::read(&baseline);
    let (result, current) = impact::changes(path, &module, &defs, &report.keys, reused, &previous)?;
    if current != previous {
        cache::save(&baseline, &current);
    }
    Ok(result)
}
