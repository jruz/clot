use crate::model::Value;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn single(name: &str, path: &str) -> Result<Value, String> {
    match name {
        "list_dir" | "walk_files" => paths(path, name == "walk_files"),
        "make_dir_all" | "create_dir_all" => fs::create_dir_all(path)
            .map(|()| Value::Unit)
            .map_err(|_| format!("cannot create directory: {path}")),
        "path_exists" => Path::new(path)
            .try_exists()
            .map(Value::Bool)
            .map_err(|_| format!("cannot check path: {path}")),
        "is_file" | "is_dir" => {
            let info = fs::metadata(path).map_err(|_| format!("cannot inspect path: {path}"))?;
            Ok(Value::Bool(if name == "is_file" {
                info.is_file()
            } else {
                info.is_dir()
            }))
        }
        "read_file" | "sha256_sri" => {
            let bytes = fs::read(path).map_err(|_| format!("cannot read file: {path}"))?;
            if name == "sha256_sri" {
                return Ok(Value::Text(super::sri::digest(bytes)));
            }
            String::from_utf8(bytes)
                .map(Value::Text)
                .map_err(|_| format!("expected UTF-8 in {path}"))
        }
        _ => Err(format!("unknown system operation: {name}")),
    }
}

fn paths(root: &str, recursive: bool) -> Result<Value, String> {
    let mut pending = vec![root.to_owned()];
    let mut paths = Vec::new();
    while let Some(dir) = pending.pop() {
        let failed = |_: io::Error| format!("cannot list directory: {dir}");
        for entry in fs::read_dir(&dir).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let path = entry
                .path()
                .into_os_string()
                .into_string()
                .map_err(|_| format!("expected UTF-8 in {dir}"))?;
            if recursive {
                let kind = entry.file_type().map_err(failed)?;
                if kind.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
            }
            paths.push(Value::Text(path));
        }
    }
    Ok(Value::List(paths))
}

pub(super) fn write(path: &str, text: &str) -> Result<Value, String> {
    fs::write(path, text)
        .map(|()| Value::Unit)
        .map_err(|_| format!("cannot write file: {path}"))
}

pub(super) fn install(source: &str, destination: &str) -> Result<Value, String> {
    copy_atomic(Path::new(source), Path::new(destination))
        .map(|()| Value::Unit)
        .map_err(|_| format!("cannot install executable from {source} to {destination}"))
}

fn copy_atomic(source: &Path, destination: &Path) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut input = File::open(source)?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = destination.with_file_name(format!(".clot-{}-{id}", std::process::id()));
    let mut output = File::options()
        .create_new(true)
        .write(true)
        .mode(0o755)
        .open(&temp)?;
    let result = io::copy(&mut input, &mut output)
        .and_then(|_| output.sync_all())
        .and_then(|()| fs::rename(&temp, destination));
    if result.is_err() {
        fs::remove_file(temp)?;
    }
    result
}
