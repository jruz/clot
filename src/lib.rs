mod api;
mod check;
pub mod cli;
mod contracts;
mod data;
mod diagnostics;
mod effects;
pub mod embed;
mod emit;
mod eval;
pub mod format;
mod graph;
mod host;
mod http;
mod incremental;
mod merge;
pub mod model;
mod modules;
mod parallel;
mod parser;
mod process;
mod review;
mod runtime;
pub mod snapshot;
mod system;
mod tasks;
mod testing;
mod vm;
mod worker;

pub use model::{Checked, Diagnostic, Failure, Outcome, Value};
use model::{Module, Span, error};
use runtime::Runtime;

#[derive(Clone, Debug)]
pub struct Program {
    pub(crate) module: Module,
}

pub fn compile(file: &str, source: &str) -> Checked<Program> {
    compile_module(file, source, false)
}

fn compile_module(file: &str, source: &str, allow_missing: bool) -> Checked<Program> {
    let mut module = modules::link(file, source)?;
    contracts::validate(&mut module, allow_missing)?;
    check::check(&mut module)?;
    effects::validate(&module)?;
    Ok(Program { module })
}

fn load(file: &str, allow_missing: bool) -> Checked<Program> {
    let source = std::fs::read_to_string(file).map_err(|cause| {
        let message = if cause.kind() == std::io::ErrorKind::InvalidData {
            "expected UTF-8"
        } else {
            "cannot read source"
        };
        error(
            &Span {
                file: file.into(),
                ..Span::default()
            },
            message,
        )
    })?;
    compile_module(file, &source, allow_missing)
}

pub fn invoke(program: &Program, name: &str, args: Vec<Value>) -> Outcome {
    embed::validate(&program.module, name, &args)?;
    eval::invoke(&program.module, name, args, &mut Runtime::default())
}

fn run(program: &Program, name: &str, args: Vec<Value>, runtime: &mut Runtime) -> u8 {
    match eval::invoke(&program.module, name, args, runtime) {
        Ok(Value::Unit) => 0,
        Err(Failure::Exit(code)) => code,
        Err(Failure::Raised(reason, code)) | Ok(Value::Err(reason, code)) => {
            diagnostics::report(&reason);
            code
        }
        Err(Failure::Invalid(reason)) => {
            diagnostics::report(&reason);
            1
        }
        Ok(value) => {
            let text = display(&value);
            if !text.is_empty() {
                println!("{text}");
            }
            0
        }
    }
}

pub fn display(value: &Value) -> String {
    match value {
        Value::Unit => "()".into(),
        Value::Int(n) => n.to_string(),
        Value::Number(n) | Value::Text(n) => n.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Err(e, _) => format!("Err({e})"),
        Value::Variant(tag, payload) => {
            let label = tag.rsplit('.').next().unwrap_or(tag);
            match payload {
                None => label.into(),
                Some(inner) => format!("{label}({})", display(inner)),
            }
        }
        Value::Record(fields) => {
            let parts: Vec<_> = fields
                .iter()
                .map(|(key, value)| format!("{key}: {}", display(value)))
                .collect();
            format!("{{ {} }}", parts.join(", "))
        }
        Value::List(items) => {
            let parts: Vec<_> = items.iter().map(display).collect();
            format!("[{}]", parts.join(", "))
        }
    }
}
