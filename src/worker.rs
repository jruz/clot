use crate::model::{Failure, Function, Module, Value};
use crate::runtime::Runtime;
use crate::{diagnostics, effects, embed, eval};
use serde_json::{Value as Json, json};
use std::io::{self, BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::thread;

const MAX_BYTES: usize = 1024 * 1024;

pub fn command(args: &[String]) -> u8 {
    let serial = args.len() == 4 && args[3] == "--serial";
    let [_, file, name] = (if serial { &args[..3] } else { args }) else {
        eprintln!("usage: clot worker FILE FUNCTION [--serial]");
        return 2;
    };
    let program = match crate::load(file, false) {
        Ok(program) => program,
        Err(error) => {
            diagnostics::report(&error);
            return 1;
        }
    };
    let module = &program.module;
    let Some(function) = module
        .functions
        .iter()
        .find(|f| f.name.text == *name && f.body.is_some())
    else {
        eprintln!("unknown worker function {name}");
        return 1;
    };
    if !effects::required(module, name).is_empty() {
        eprintln!("worker function {name} must be pure");
        return 1;
    }
    match serve(module, function, serial) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("worker pipe: {error}");
            1
        }
    }
}

struct Request {
    id: Option<Json>,
    input: Input,
    cancelled: Arc<AtomicBool>,
}

enum Input {
    Raw(String),
    Typed(Vec<Json>),
    Invalid(String),
}

enum Frame {
    Cancel(Json),
    Call(Option<Json>, Input),
}

#[derive(Clone, Copy)]
enum Signature {
    String,
    Single,
    Positional,
}

fn serve(module: &Module, function: &Function, serial: bool) -> io::Result<()> {
    let signature = match function.params.as_slice() {
        [p] if p.ty.text == "String" => Signature::String,
        [_] => Signature::Single,
        _ => Signature::Positional,
    };
    if serial {
        let mut input = io::stdin().lock();
        let mut output = io::stdout().lock();
        while let Some(frame) = read_frame(&mut input, signature)? {
            let Frame::Call(id, input) = frame else {
                continue;
            };
            let request = Request {
                id,
                input,
                cancelled: Default::default(),
            };
            writeln!(output, "{}", respond(module, function, request))?;
            output.flush()?;
        }
        return Ok(());
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    let reader = thread::Builder::new().spawn(move || read_requests(sender, signature))?;
    let mut output = io::stdout().lock();
    for request in receiver {
        let reply = respond(module, function, request);
        writeln!(output, "{reply}")?;
        output.flush()?;
    }
    reader
        .join()
        .map_err(|_| io::Error::other("request reader failed"))?
}

fn read_requests(sender: mpsc::SyncSender<Request>, signature: Signature) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut pending: Vec<(Option<Json>, Weak<AtomicBool>)> = Vec::new();
    while let Some(frame) = read_frame(&mut input, signature)? {
        pending.retain(|(_, token)| token.strong_count() > 0);
        let (id, input) = match frame {
            Frame::Cancel(target) => {
                for (id, token) in &pending {
                    if (target == true || id.as_ref() == Some(&target))
                        && let Some(flag) = token.upgrade()
                    {
                        flag.store(true, Ordering::Relaxed);
                    }
                }
                continue;
            }
            Frame::Call(id, input) => (id, input),
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        pending.push((id.clone(), Arc::downgrade(&cancelled)));
        if sender
            .send(Request {
                id,
                input,
                cancelled,
            })
            .is_err()
        {
            break;
        }
    }
    Ok(())
}

fn read_frame(input: &mut impl BufRead, signature: Signature) -> io::Result<Option<Frame>> {
    let mut bytes = Vec::new();
    let count = input
        .take((MAX_BYTES + 1) as u64)
        .read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    } else if count > MAX_BYTES {
        input.skip_until(b'\n')?;
        return Ok(Some(Frame::Call(
            None,
            Input::Invalid(format!("request exceeds {MAX_BYTES} bytes")),
        )));
    }
    let frame = parse(bytes, signature).unwrap_or_else(|error| {
        Frame::Call(None, Input::Invalid(format!("invalid JSON: {error}")))
    });
    Ok(Some(frame))
}

fn parse(bytes: Vec<u8>, signature: Signature) -> Result<Frame, serde_json::Error> {
    let mut value: Json = serde_json::from_slice(&bytes)?;
    if let Json::Object(fields) = &mut value {
        if fields.len() == 1
            && let Some(target) = fields.remove("cancel")
        {
            return Ok(Frame::Cancel(target));
        }
        if fields.keys().all(|key| key == "args" || key == "id")
            && let Some(args) = fields.remove("args")
        {
            return Ok(Frame::Call(fields.remove("id"), positional(args)));
        }
    }
    let input = match signature {
        Signature::String if !value.is_string() => match String::from_utf8(bytes) {
            Ok(text) => Input::Raw(text),
            Err(error) => Input::Invalid(error.to_string()),
        },
        Signature::String | Signature::Single => Input::Typed(vec![value]),
        Signature::Positional => positional(value),
    };
    Ok(Frame::Call(None, input))
}

fn positional(value: Json) -> Input {
    match value {
        Json::Array(args) => Input::Typed(args),
        _ => Input::Invalid("expected an argument array".into()),
    }
}

fn respond(module: &Module, function: &Function, request: Request) -> Json {
    let result = execute(module, function, request.input, request.cancelled.clone());
    let result = if request.cancelled.load(Ordering::Relaxed) {
        Err("cancelled".into())
    } else {
        result.map_err(|e| e.to_string())
    };
    match (request.id, result) {
        (None, Ok(value)) => value,
        (None, Err(error)) => json!({"error":error}),
        (Some(id), Ok(value)) => json!({"id":id,"result":value}),
        (Some(id), Err(error)) => json!({"id":id,"error":error}),
    }
}

fn execute(
    module: &Module,
    function: &Function,
    input: Input,
    cancelled: Arc<AtomicBool>,
) -> Result<Json, Failure> {
    let raw = matches!(input, Input::Raw(_));
    let args = match input {
        Input::Invalid(message) => return Err(crate::model::error(&function.span, message).into()),
        Input::Raw(text) => vec![Value::Text(text)],
        Input::Typed(args) => decode(module, function, args)?,
    };
    let mut runtime = Runtime {
        cancelled,
        ..Runtime::default()
    };
    let name = &function.name.text;
    embed::validate(module, name, &args)?;
    let value = eval::invoke(module, name, args, &mut runtime)?;
    if let Value::Err(error, code) = value {
        return Err(Failure::Raised(error, code));
    }
    if raw
        && let Value::Text(text) = &value
        && let Ok(json) = serde_json::from_str(text)
    {
        return Ok(json);
    }
    Ok(embed::encode(&value)?)
}

fn decode(
    module: &Module,
    function: &Function,
    args: Vec<Json>,
) -> crate::model::Checked<Vec<Value>> {
    if args.len() != function.params.len() {
        let message = format!("expected {} arguments", function.params.len());
        return Err(crate::model::error(&function.span, message));
    }
    function
        .params
        .iter()
        .zip(args)
        .map(|(p, value)| embed::decode(module, &p.ty.text, &value))
        .collect()
}
