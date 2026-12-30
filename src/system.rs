mod files;
mod inputs;
pub(crate) mod sri;
mod terminal;

use crate::model::*;
use crate::runtime::Runtime;
use std::io::{self, IsTerminal};
use std::path::Path;

pub fn call(
    module: &Module,
    expr: &Expr,
    name: &str,
    args: Vec<Value>,
    runtime: &mut Runtime,
) -> Outcome {
    let span = &expr.span;
    let invalid = |msg: &str| Failure::Invalid(error(span, msg));
    let arg = |i: usize| match args.get(i) {
        Some(Value::Text(s)) => Ok(s.as_str()),
        _ => Err(invalid("expected string argument")),
    };
    let host = runtime.allowed.contains("*");
    let result = match name {
        "path_join" => Ok(Value::Text(
            Path::new(arg(0)?)
                .join(arg(1)?)
                .to_string_lossy()
                .into_owned(),
        )),
        "path_parent" | "path_name" | "path_extension" | "path_stem" => component(name, arg(0)?),
        "env" | "env_optional" => inputs::environment(runtime, arg(0)?, name == "env_optional"),
        "env_config" | "cli" => inputs::record(module, expr, name, runtime),
        _ if !host && !runtime.testing => return Err(invalid("system access disabled")),
        "pid" => Ok(Value::Int(std::process::id().into())),
        "cpu_count" => Ok(Value::Text(
            std::thread::available_parallelism()
                .map_err(|_| invalid("cannot determine CPU count"))?
                .to_string(),
        )),
        "script_path" => {
            if runtime.script.is_empty() {
                return Err(invalid("cannot resolve entry script path"));
            }
            Ok(Value::Text(runtime.script.clone()))
        }
        "is_terminal" => Ok(Value::Bool(match arg(0)? {
            "stdin" => io::stdin().is_terminal(),
            "stdout" => io::stdout().is_terminal(),
            "stderr" => io::stderr().is_terminal(),
            _ => return Err(invalid("is_terminal expects stdin, stdout or stderr")),
        })),
        "terminal_event" => {
            if runtime.testing {
                return Err(invalid("terminal input disabled in tests"));
            }
            if runtime.deadline.is_some() {
                return Err(invalid("terminal input disabled in parallel jobs"));
            }
            terminal::event().map(Value::Text).map_err(String::from)
        }
        _ if runtime.testing => return Err(invalid("file access disabled in tests")),
        "install_executable" => files::install(arg(0)?, arg(1)?),
        "write_file" => files::write(arg(0)?, arg(1)?),
        _ => files::single(name, arg(0)?),
    };
    Ok(result.unwrap_or_else(|message| Value::Err(error(span, message), 1)))
}

fn component(name: &str, input: &str) -> Result<Value, String> {
    let path = Path::new(input);
    let part = match name {
        "path_parent" => path
            .parent()
            .map(Path::as_os_str)
            .ok_or_else(|| format!("path has no parent: {input}"))?,
        "path_extension" => path.extension().unwrap_or_default(),
        _ => if name == "path_name" {
            path.file_name()
        } else {
            path.file_stem()
        }
        .ok_or_else(|| format!("path has no file name: {input}"))?,
    };
    Ok(Value::Text(part.to_string_lossy().into_owned()))
}
