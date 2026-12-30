use crate::model::*;
use std::io::{self, Write};

pub fn command(args: &[String]) -> u8 {
    let [_, file] = args else {
        eprintln!("Usage: clot emit-c FILE");
        return 1;
    };
    let code = match generate(file) {
        Ok(code) => code,
        Err(diagnostic) => {
            crate::diagnostics::report(&diagnostic);
            return 1;
        }
    };
    if let Err(e) = io::stdout().lock().write_all(code.as_bytes()) {
        eprintln!("cannot write C source: {e}");
        return 1;
    }
    0
}

fn generate(file: &str) -> Checked<String> {
    let source = std::fs::read_to_string(file).map_err(|e| {
        let message = if e.kind() == io::ErrorKind::InvalidData {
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
    crate::parser::parse(file, &source)
        .and_then(|module| {
            crate::vm::subset(&module)?;
            emit(&module)
        })
        .map_err(|mut diagnostic| {
            if diagnostic.span.file.is_empty() {
                diagnostic.span = Span {
                    file: file.into(),
                    start: source.len(),
                    end: source.len(),
                };
            }
            diagnostic.message = format!("C subset: {}", diagnostic.message);
            diagnostic
        })
}

fn literal(value: &str) -> String {
    let mut result = String::from("\"");
    for c in value.chars() {
        match c {
            '"' | '\\' | '?' => {
                result.push('\\');
                result.push(c);
            }
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c.is_ascii_control() => result.push_str(&format!("\\{:03o}", c as u8)),
            _ => result.push(c),
        }
    }
    result.push('"');
    result
}

fn c_type(name: &str) -> &'static str {
    match name {
        "String" | "IpAddress" => "const char *",
        _ => "int",
    }
}

fn variant(module: &Module, ty: &str, name: &Token) -> Checked<String> {
    let declaration = module.types.iter().find(|t| t.name.text == ty);
    if let Some(TypeKind::Enum(items)) = declaration.map(|t| &t.kind)
        && let Some(index) = items.iter().position(|(id, _)| id.text == name.text)
    {
        return Ok(index.to_string());
    }
    Err(error(
        &name.span,
        format!("expected {ty}, found {}", name.text),
    ))
}

fn body(f: &Function) -> Checked<&Kind> {
    match f.body.as_deref() {
        Some([expr]) => Ok(&expr.kind),
        _ => Err(error(&f.span, "expected a single expression")),
    }
}

fn matcher(module: &Module, f: &Function) -> Checked<String> {
    let ([param], Some(output), Kind::Match(_, arms)) = (f.params.as_slice(), &f.output, body(f)?)
    else {
        return Err(error(&f.span, "expected a match function"));
    };
    let input = &param.ty.text;
    let mut code = format!(
        "{} clot_{}({} x) {{\n",
        c_type(&output.text),
        f.name.text,
        c_type(input)
    );
    for arm in arms {
        let value = match &arm.body.kind {
            Kind::Text(s) => literal(s),
            Kind::Name(id) => variant(module, &output.text, id)?,
            _ => return Err(error(&arm.body.span, "expected a constant")),
        };
        for pattern in &arm.patterns {
            let condition = match pattern {
                Pattern::Text(s) => format!("strcmp(x, {}) == 0", literal(&s.text)),
                Pattern::Name(id, _) if id.text == "_" => {
                    code.push_str(&format!("    return {value};\n}}\n\n"));
                    return Ok(code);
                }
                Pattern::Name(id, _) => format!("x == {}", variant(module, input, id)?),
            };
            code.push_str(&format!("    if ({condition}) return {value};\n"));
        }
    }
    code.push_str("    abort();\n}\n\n");
    Ok(code)
}

enum Source<'a> {
    Line,
    Parsed,
    Address(&'a str),
}

fn pipeline(main: &Function) -> Checked<(Source<'_>, String)> {
    let Kind::Stage(_, input, _) = body(main)? else {
        return Err(error(&main.span, "expected a pipeline ending in print"));
    };
    let mut expr = input.as_ref();
    let mut calls = String::new();
    let mut depth = 0;
    while let Kind::Stage(id, previous, _) = &expr.kind {
        calls.push_str(&format!("clot_{}(", id.text));
        depth += 1;
        expr = previous;
    }
    let source = match &expr.kind {
        Kind::Call(id, _) if id.text == "read_line" => Source::Line,
        Kind::Unwrap(_) => Source::Parsed,
        Kind::Call(_, args)
            if let [arg] = args.as_slice()
                && let Kind::Text(ip) = &arg.kind =>
        {
            Source::Address(ip)
        }
        _ => return Err(error(&expr.span, "expected read_line() or an IPv4 address")),
    };
    match source {
        Source::Address(ip) => calls.push_str(&literal(ip)),
        _ => calls.push_str("line"),
    }
    calls.push_str(&")".repeat(depth));
    Ok((source, calls))
}

fn emit(module: &Module) -> Checked<String> {
    let main = module
        .functions
        .iter()
        .find(|f| f.name.text == "main")
        .ok_or_else(|| error(&Span::default(), "missing main"))?;
    let (source, calls) = pipeline(main)?;
    let mut code = String::from("#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\n");
    let reads_line = !matches!(source, Source::Address(_));
    if reads_line {
        code.push_str(LINE_READER);
    }
    if matches!(source, Source::Parsed) {
        code.push_str(IP_VALIDATOR);
    }
    for f in &module.functions {
        if f.name.text != "main" {
            code.push_str(&matcher(module, f)?);
        }
    }
    code.push_str("int main(void) {\n");
    if reads_line {
        code.push_str("    char *line = read_line();\n    if (!line) return 1;\n");
    }
    if matches!(source, Source::Parsed) {
        code.push_str("    if (!valid_ip(line)) { free(line); return 1; }\n");
    }
    code.push_str(&format!("    int status = puts({calls}) == EOF;\n"));
    if reads_line {
        code.push_str("    free(line);\n");
    }
    code.push_str("    return status;\n}\n");
    Ok(code)
}

const LINE_READER: &str = r#"static char *read_line(void) {
    size_t len = 0, cap = 128;
    char *s = malloc(cap);
    if (!s) return NULL;
    int c;
    while ((c = getchar()) != EOF && c != '\n') {
        if (c == 0) goto invalid;
        if (len + 1 == cap) {
            if (cap > (size_t)-1 / 2) goto invalid;
            cap *= 2;
            char *next = realloc(s, cap);
            if (!next) goto invalid;
            s = next;
        }
        s[len++] = (char)c;
    }
    if (ferror(stdin) || (c == EOF && !len)) goto invalid;
    if (c == '\n' && len && s[len-1] == '\r') --len;
    s[len] = 0;
    return s;
invalid:
    free(s);
    return NULL;
}

"#;

const IP_VALIDATOR: &str = r#"static int valid_ip(const char *p) {
    for (int i = 0; i < 4; ++i) {
        if (i && *p++ != '.') return 0;
        if (*p < '0' || *p > '9') return 0;
        if (*p == '0' && p[1] >= '0' && p[1] <= '9') return 0;
        int value = 0;
        while (*p >= '0' && *p <= '9') {
            value = value * 10 + (*p++ - '0');
            if (value > 255) return 0;
        }
    }
    return *p == 0;
}

"#;
