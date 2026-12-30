use crate::model::{Checked, Span, Token, error};
use crate::{cli, diagnostics, parser};
use std::{fs, path::Path};

pub fn command(args: &[String]) -> u8 {
    let (path, check) = match args {
        [_, path] if path != "--check" => (path, false),
        [_, flag, path] if flag == "--check" => (path, true),
        _ => {
            eprintln!("Usage: clot fmt FILE\n       clot fmt --check FILE|DIR");
            return 1;
        }
    };
    if !check && Path::new(path).is_dir() {
        eprintln!("use clot fmt --check {path} for a directory");
        return 1;
    }
    let files = match cli::files(path) {
        Ok(files) => files,
        Err(err) => {
            diagnostics::report(&err);
            return 1;
        }
    };
    let mut status = 0;
    for file in files {
        match format_file(&file, check) {
            Ok(true) => (),
            Ok(false) => status = 1,
            Err(err) => {
                diagnostics::report(&err);
                status = 1;
            }
        }
    }
    status
}

fn format_file(file: &str, check: bool) -> Checked<bool> {
    let span = Span {
        file: file.into(),
        ..Span::default()
    };
    let source = fs::read_to_string(file).map_err(|_| error(&span, "cannot read source"))?;
    let formatted = format_source(file, &source)?;
    if !check {
        print!("{formatted}");
    } else if formatted != source {
        eprintln!("{file}: needs formatting");
        return Ok(false);
    }
    Ok(true)
}

pub fn format(source: &str) -> Checked<String> {
    format_source("<input>", source)
}

fn format_source(file: &str, source: &str) -> Checked<String> {
    let module = parser::parse(file, source)?;
    let tokens = parser::lex(file, source)?;
    let mut contracts = module
        .functions
        .iter()
        .filter(|f| f.body.is_none())
        .map(|f| f.span.end)
        .peekable();
    let mut out = String::with_capacity(source.len());
    if source.starts_with("#!") {
        out.push_str(source.split('\n').next().unwrap());
    }
    let mut end = out.len();
    let mut layout = Layout {
        previous: "",
        kind: "",
        declaration: true,
        depth: 0,
        multiline_pipe: false,
    };
    for (i, token) in tokens.iter().enumerate() {
        let gap = &source[end..token.span.start];
        let word = token.text.as_str();
        let next = tokens.get(i + 1).map(|t| t.text.as_str());
        let record = word == "{" && tokens.get(i + 2).is_some_and(|t| t.text == ":");
        separate(&mut out, &layout, gap, word, next, record);
        out.push_str(word);
        advance(&mut layout, word, next, &module.externs);
        end = token.span.end;
        if contracts.next_if_eq(&end).is_some() {
            layout.declaration = true;
        }
    }
    let trailing = &source[end..];
    if trailing.contains("//") {
        comments(&mut out, trailing, layout.depth);
    } else {
        out.push('\n');
    }
    Ok(out)
}

struct Layout<'a> {
    previous: &'a str,
    kind: &'a str,
    declaration: bool,
    depth: usize,
    multiline_pipe: bool,
}

fn advance<'a>(layout: &mut Layout<'a>, word: &'a str, next: Option<&'a str>, externs: &[Token]) {
    if layout.declaration {
        layout.kind = if word == "pub" { next.unwrap() } else { word };
        layout.multiline_pipe = false;
    } else if layout.depth == 1 && layout.previous == "{" && layout.kind == "fn" {
        layout.multiline_pipe = externs.iter().any(|t| t.text == word);
    }
    if !matches!(layout.kind, "enum" | "import") {
        match word {
            "{" => layout.depth += 1,
            "}" => layout.depth -= 1,
            _ => (),
        }
    }
    let finished = match layout.kind {
        "extern" => !layout.declaration,
        "import" => layout.previous == "as" || word == "}",
        "newtype" => {
            (word == "valid_ip" && layout.previous == "where")
                || (word == ")" && next != Some("where"))
        }
        "fn" => word == "}" && next != Some("{"),
        _ => word == "}",
    };
    layout.declaration = layout.depth == 0 && finished;
    layout.previous = word;
}

fn separate(
    out: &mut String,
    layout: &Layout,
    gap: &str,
    word: &str,
    next: Option<&str>,
    record: bool,
) {
    let depth = layout.depth;
    let previous = layout.previous;
    if gap.contains("//") {
        comments(out, gap, depth);
        indent(out, depth.saturating_sub(usize::from(word == "}")));
    } else if layout.declaration {
        if !out.is_empty() {
            let grouped = layout.kind == word && matches!(word, "extern" | "import");
            out.push_str(if grouped { "\n" } else { "\n\n" });
        }
    } else if depth == 1 && record && matches!(previous, "?" | ")") {
        out.push_str("\n\n  ");
    } else if depth > 0 && word == "}" {
        out.push('\n');
        indent(out, depth - 1);
    } else if depth > 0 && line_break(layout, word, next, gap) {
        out.push('\n');
        indent(out, depth);
    } else if !matches!(previous, "(" | "." | "..." | "<") && !"().?:,<>".contains(word) {
        out.push(' ');
    }
}

fn line_break(layout: &Layout, word: &str, next: Option<&str>, gap: &str) -> bool {
    layout.previous == "{"
        || gap.contains('\n')
        || (layout.depth == 1 && matches!(word, "let" | "mock" | "assert"))
        || next == Some(":")
        || (layout.depth > 1 && layout.previous == ",")
        || (word == "|" && layout.multiline_pipe)
}

fn indent(out: &mut String, depth: usize) {
    out.extend(std::iter::repeat_n(' ', depth * 2));
}

fn comments(out: &mut String, gap: &str, depth: usize) {
    for line in gap.split('\n') {
        if let Some(start) = line.find("//") {
            if out.ends_with('\n') {
                indent(out, depth);
            } else if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&line[start..]);
            out.push('\n');
        } else if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    }
}
