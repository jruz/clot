mod child;

use crate::model::*;
use crate::{modules, runtime::Runtime};
use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::Command;

#[derive(Clone, Copy)]
enum Mode {
    Exec,
    Capture,
    Inherit,
    InheritStatus,
}

struct Request<'a> {
    mode: Mode,
    program: &'a str,
    command: Command,
    input: &'a str,
}

pub fn call(
    module: &Module,
    expr: &Expr,
    name: &str,
    args: Vec<Value>,
    runtime: &mut Runtime,
) -> Outcome {
    let span = &expr.span;
    let mut request = prepare(module, span, name, &args)?;
    let program = request.program;
    if let Some((code, stdout, stderr)) = runtime.mocks.get(program) {
        return response(span, &request, *code, stdout.clone(), stderr.clone(), true);
    }
    let permitted =
        runtime.allowed.contains(program) || (!runtime.testing && runtime.allowed.contains("*"));
    if !permitted {
        return Err(error(
            span,
            format!("unmocked command: {program}; mock it or pass --allow {program}"),
        )
        .into());
    }
    execute(span, &mut request, runtime)
}

fn execute(span: &Span, request: &mut Request, runtime: &Runtime) -> Outcome {
    let program = request.program;
    let output = child::run(request, runtime).map_err(|cause| {
        let message = match cause.kind() {
            io::ErrorKind::TimedOut => format!("{program} timed out"),
            io::ErrorKind::Interrupted => format!("{program} cancelled"),
            _ => format!("could not execute {program}"),
        };
        Failure::Raised(error(span, message), 1)
    })?;
    let Some(code) = output.status.code() else {
        let reason = match output.status.signal() {
            Some(signal) => format!("{program} terminated by signal {signal}"),
            None => format!("{program} ended with unknown status"),
        };
        return failed(
            span,
            reason,
            String::from_utf8_lossy(&output.stderr).into_owned(),
            1,
        );
    };
    if matches!(request.mode, Mode::Exec) && code == 0 {
        io::stderr()
            .write_all(&output.stderr)
            .map_err(|_| error(span, "cannot write command stderr"))?;
    }
    let decode = |bytes| {
        String::from_utf8(bytes)
            .map_err(|_| Failure::Raised(error(span, format!("could not execute {program}")), 1))
    };
    response(
        span,
        request,
        code as u8,
        decode(output.stdout)?,
        decode(output.stderr)?,
        false,
    )
}

fn text<'a>(value: &'a Value, span: &Span) -> Checked<&'a str> {
    match value {
        Value::Text(s) => Ok(s),
        _ => Err(error(span, "expected text")),
    }
}

fn prepare<'a>(
    module: &Module,
    span: &Span,
    name: &'a str,
    values: &'a [Value],
) -> Checked<Request<'a>> {
    let mode = match name {
        "exec" => Mode::Exec,
        "capture" | "capture_in" => Mode::Capture,
        "inherit" => Mode::Inherit,
        "inherit_status" => Mode::InheritStatus,
        _ => return command(module, span, name, values, Mode::Exec),
    };
    let [Value::List(argv), options @ ..] = values else {
        return Err(error(span, "expected List<String>"));
    };
    let Some((first, args)) = argv.split_first() else {
        return Err(error(span, "expected a command name"));
    };
    let program = text(first, span)?;
    let mut request = command(module, span, program, args, mode)?;
    let mut options = options.iter();
    if let Some(dir) = options.next() {
        let dir = text(dir, span)?;
        if dir.contains('\0') {
            return Err(error(span, "working directory cannot contain NUL"));
        }
        if !dir.is_empty() {
            request.command.current_dir(dir);
        }
    }
    if name == "capture_in" {
        request.input = text(
            options.next().ok_or_else(|| error(span, "expected text"))?,
            span,
        )?;
    }
    if let Some(env) = options.next() {
        environment(&mut request.command, env, span)?;
    }
    Ok(request)
}

fn command<'a>(
    module: &Module,
    span: &Span,
    program: &'a str,
    values: &[Value],
    mode: Mode,
) -> Checked<Request<'a>> {
    if !modules::commands(module, span)
        .iter()
        .any(|id| id == program)
    {
        return Err(error(span, format!("undeclared command: {program}")));
    }
    let mut command = Command::new(program);
    for value in values {
        let arg = text(value, span)?;
        if arg.contains('\0') {
            return Err(error(span, "command arguments cannot contain NUL"));
        }
        command.arg(arg);
    }
    Ok(Request {
        mode,
        program,
        command,
        input: "",
    })
}

fn environment(command: &mut Command, env: &Value, span: &Span) -> Checked<()> {
    let Value::List(entries) = env else {
        return Err(error(span, "expected List<String>"));
    };
    if !entries.is_empty() {
        command
            .env_remove("BLOOD_PROFILE_STATS_FD")
            .env_remove("BLOOD_PROFILE_ALLOC_SITES")
            .env_remove("BLOOD_PROFILE_STATS_PPID");
    }
    for entry in entries {
        let entry = text(entry, span)?;
        let (key, value) = entry
            .split_once('=')
            .filter(|(key, _)| !key.is_empty() && !entry.contains('\0'))
            .ok_or_else(|| {
                error(
                    span,
                    "expected NAME=VALUE without NUL in command environment",
                )
            })?;
        command.env(key, value);
    }
    Ok(())
}

fn response(
    span: &Span,
    request: &Request,
    code: u8,
    stdout: String,
    stderr: String,
    mocked: bool,
) -> Outcome {
    let name = request.program;
    let status = Value::Int(code.into());
    match request.mode {
        Mode::Capture => Ok(Value::Record(
            [
                ("status".into(), status),
                ("stdout".into(), Value::Text(stdout)),
                ("stderr".into(), Value::Text(stderr)),
            ]
            .into(),
        )),
        Mode::InheritStatus => Ok(status),
        _ if code != 0 => {
            let message = if mocked {
                format!("exit status {code}")
            } else {
                format!("{name} exited with status {code}")
            };
            failed(span, message, stderr, code)
        }
        Mode::Inherit => Ok(Value::Text(String::new())),
        Mode::Exec => Ok(Value::Text(stdout)),
    }
}

fn failed(span: &Span, mut message: String, stderr: String, code: u8) -> Outcome {
    if !stderr.is_empty() {
        message.push_str(": ");
        message.push_str(&stderr);
    }
    Err(Failure::Raised(error(span, message), code))
}
