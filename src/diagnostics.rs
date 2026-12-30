use crate::model::Diagnostic;
use serde_json::{Value, json};
use std::fs;

struct Advice {
    code: &'static str,
    help: &'static str,
}

const ACCESS: Advice = Advice {
    code: "E001",
    help: "Clot cannot access the source. Check the path and read permissions.",
};
const ENCODING: Advice = Advice {
    code: "E002",
    help: "The source is not valid UTF-8. Save the file as UTF-8 and check it again.",
};
const SYNTAX: Advice = Advice {
    code: "E003",
    help: "Clot expected a different token or value. Check the marked token, quotes and delimiters just before it.",
};
const IMPORT: Advice = Advice {
    code: "E004",
    help: "The import cannot be resolved. Check the relative path and public names, and remove any import cycle.",
};
const DUPLICATE: Advice = Advice {
    code: "E005",
    help: "A name or item occurs twice. Rename it or remove the duplicate declaration.",
};
const NAME: Advice = Advice {
    code: "E006",
    help: "The name is not available here. Check spelling, scope and imports. Declare external commands with extern.",
};
const MISMATCH: Advice = Advice {
    code: "E007",
    help: "The value does not match the expected type or shape. Compare the expression with its declaration and argument order.",
};
const CONSTRAINT: Advice = Advice {
    code: "E008",
    help: "The compiler rejected this construct. Check the reported constraint at the marked expression and rerun clot check PATH.",
};

fn advice(message: &str) -> Advice {
    match message {
        "cannot inspect path" | "cannot read source" | "cannot list directory" => ACCESS,
        "expected relative module path" => IMPORT,
        m if m.starts_with("cannot read module:")
            || m.starts_with("import cycle:")
            || m.contains(" does not export ") =>
        {
            IMPORT
        }
        m if m.starts_with("expected UTF-8") => ENCODING,
        m if m.starts_with("duplicate ") => DUPLICATE,
        m if m.starts_with("unknown ") || m.starts_with("undeclared ") => NAME,
        m if (m.starts_with("expected ") || m.contains(": expected "))
            && m.contains(", found ") =>
        {
            MISMATCH
        }
        "unsupported escape" => SYNTAX,
        m if m.starts_with("expected ")
            || m.starts_with("unexpected ")
            || m.starts_with("unterminated ") =>
        {
            SYNTAX
        }
        _ => CONSTRAINT,
    }
}

fn hint(message: &str, advice: &Advice) -> String {
    match message {
        "expected identifier" => "add a name here, for example 'value'",
        "expected string" => "add a quoted string, for example \"example\"",
        "unterminated string" => "close the string with \"",
        "unterminated multiline string" => "close the string with \"\"\"",
        "expected declaration" => "start with extern, type, enum, newtype, fn or test",
        m if m.starts_with("expected '") => return format!("insert {} here", &m[9..]),
        _ => advice.help,
    }
    .to_owned()
}

pub fn explain(args: &[String]) -> u8 {
    let [_, code] = args else {
        eprintln!("usage: clot explain CODE");
        return 1;
    };
    for entry in [
        ACCESS, ENCODING, SYNTAX, IMPORT, DUPLICATE, NAME, MISMATCH, CONSTRAINT,
    ] {
        if code == entry.code {
            println!("{code}: {}", entry.help);
            return 0;
        }
    }
    eprintln!("unknown diagnostic code: {code}; use clot explain CODE with a code from clot check");
    1
}

struct Position {
    line: usize,
    column: usize,
    byte: usize,
}

fn position(prefix: &str) -> Position {
    let line = prefix.matches('\n').count() + 1;
    let column = line_prefix(prefix).chars().count() + 1;
    Position {
        line,
        column,
        byte: prefix.len(),
    }
}

fn line_prefix(prefix: &str) -> &str {
    prefix.rsplit_once('\n').map_or(prefix, |(_, tail)| tail)
}

fn coordinates(p: Position) -> Value {
    json!({"byte": p.byte, "line": p.line, "column": p.column})
}

fn source(d: &Diagnostic) -> Option<String> {
    let path = d.span.file.as_ref();
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn sensitive(source: Option<&str>) -> bool {
    source.is_none_or(|s| s.contains("http_") || s.contains("HttpHeader"))
}

fn message<'a>(d: &'a Diagnostic, source: Option<&str>) -> &'a str {
    if sensitive(source) && d.message.starts_with("assertion failed:") {
        "assertion failed"
    } else {
        &d.message
    }
}

fn range(d: &Diagnostic, source: &str) -> Option<Value> {
    let span = &d.span;
    let token = source.get(span.start..span.end)?;
    let prefix = &source[..span.start];
    let start = position(prefix);
    let mut end = position(token);
    if end.line == 1 {
        end.column += start.column - 1;
    }
    end.line += start.line - 1;
    end.byte = span.end;
    Some(json!({"start": coordinates(start), "end": coordinates(end)}))
}

pub fn json(d: &Diagnostic) -> Value {
    let text = source(d);
    let source = text.as_deref();
    let message = message(d, source);
    let entry = advice(message);
    json!({
        "code": entry.code,
        "path": d.span.file.as_ref(),
        "range": source.and_then(|s| range(d, s)),
        "message": message,
        "help": hint(message, &entry),
    })
}

fn render(d: &Diagnostic, source: Option<&str>) -> String {
    let path = &d.span.file;
    let message = message(d, source);
    let Some((before, after)) = source.and_then(|s| s.split_at_checked(d.span.start)) else {
        return format!("{path}: {message}");
    };
    let Position { line, column, .. } = position(before);
    let header = format!("{path}:{line}:{column}: {message}");
    if sensitive(source) {
        return header;
    }
    let left = line_prefix(before);
    let right = &after[..after.find(['\n', '\r']).unwrap_or(after.len())];
    let padding: String = left
        .chars()
        .map(|c| if c == '\t' { c } else { ' ' })
        .collect();
    format!("{header}\n{left}{right}\n{padding}^")
}

pub fn report(d: &Diagnostic) {
    let entry = advice(&d.message);
    let body = render(d, source(d).as_deref());
    eprintln!(
        "{body}\nhelp: {} (clot explain {})",
        hint(&d.message, &entry),
        entry.code
    );
}
