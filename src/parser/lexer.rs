use crate::model::{Checked, Span, Token, error};
use std::sync::Arc;

pub fn lex(file: &str, source: &str) -> Checked<Vec<Token>> {
    let file: Arc<str> = file.into();
    let mut tokens: Vec<Token> = Vec::new();
    let mut start = 0;
    let mut signature = false;
    while start < source.len() {
        let rest = &source[start..];
        if rest.starts_with("//") || (start == 0 && rest.starts_with("#!")) {
            start += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        if rest.as_bytes()[0].is_ascii_whitespace() {
            start += 1;
            continue;
        }
        if rest.starts_with('(') && tokens.len() >= 2 && tokens[tokens.len() - 2].text == "fn" {
            signature = true
        }
        if rest.starts_with('{') {
            signature = false
        }
        let mut span = Span {
            file: file.clone(),
            start,
            end: start,
        };
        let len = token_len(rest, &span, signature)?;
        span.end = start + len;
        tokens.push(Token {
            span,
            text: rest[..len].to_owned(),
        });
        start += len;
    }
    Ok(tokens)
}

fn token_len(s: &str, span: &Span, signature: bool) -> Checked<usize> {
    if let Some(inner) = s.strip_prefix("\"\"\"") {
        return inner.find("\"\"\"").map(|i| i + 6).ok_or_else(|| {
            error(
                &Span {
                    end: span.start + 3,
                    ..span.clone()
                },
                "unterminated multiline string",
            )
        });
    }
    if s.starts_with('"') {
        return quoted(s, span).map(|(len, _)| len);
    }
    for symbol in ["...", "->", "=>", "==", "!="] {
        if s.starts_with(symbol) {
            return Ok(symbol.len());
        }
    }
    let first = s.as_bytes()[0];
    if s.starts_with("https://") || s.starts_with("http://") || (first == b'-' && !signature) {
        return Ok(s.find([' ', '\t', '\n', '\r', '|', '}']).unwrap_or(s.len()));
    }
    if first.is_ascii_digit() {
        return Ok(s.bytes().take_while(u8::is_ascii_digit).count());
    }
    if first.is_ascii_alphabetic() || matches!(first, b'_' | b'-') {
        return Ok(s
            .bytes()
            .take_while(|&b| b.is_ascii_alphanumeric() || b == b'_' || (first == b'-' && b == b'-'))
            .count());
    }
    if b"{}[](),:.?|=<>".contains(&first) {
        return Ok(1);
    }
    Err(at(s, span, 0, "unexpected character"))
}

fn at(s: &str, span: &Span, i: usize, msg: &str) -> crate::model::Diagnostic {
    let start = span.start + i;
    let end = start + s[i..].chars().next().map_or(0, char::len_utf8);
    error(
        &Span {
            start,
            end,
            ..span.clone()
        },
        msg,
    )
}

fn quoted(s: &str, span: &Span) -> Checked<(usize, String)> {
    let mut value = String::new();
    let mut i = 1;
    while let Some(c) = s[i..].chars().next() {
        match c {
            '"' => return Ok((i + 1, value)),
            '\\' => {
                i += 1;
                let tail = &s[i..];
                match tail.as_bytes().first() {
                    None => break,
                    Some(b'x') => {
                        let code = tail
                            .get(1..3)
                            .and_then(|hex| {
                                u8::from_str_radix(hex, 16)
                                    .ok()
                                    .filter(|n| n.is_ascii() && !hex.starts_with('+'))
                            })
                            .ok_or_else(|| {
                                at(s, span, i, "expected two hex digits after \\x (00-7F)")
                            })?;
                        value.push(code.into());
                        i += 2;
                    }
                    Some(b'u') if tail.starts_with("u001b") || tail.starts_with("u001B") => {
                        value.push('\x1b');
                        i += 4
                    }
                    Some(b'e') => value.push('\x1b'),
                    Some(b'n') => value.push('\n'),
                    Some(b'r') => value.push('\r'),
                    Some(b't') => value.push('\t'),
                    Some(b'"') => value.push('"'),
                    Some(b'\\') => value.push('\\'),
                    _ => return Err(at(s, span, i, "unsupported escape")),
                }
            }
            c if c < ' ' => break,
            _ => value.push(c),
        }
        i += c.len_utf8();
    }
    Err(at(s, span, 0, "unterminated string"))
}

pub(super) fn decode(mut t: Token) -> Checked<Token> {
    t.text = if t.text.starts_with("\"\"\"") {
        t.text[3..t.text.len() - 3].to_owned()
    } else {
        quoted(&t.text, &t.span)?.1
    };
    Ok(t)
}
