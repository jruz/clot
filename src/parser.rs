use crate::model::*;
use std::collections::HashSet;
mod declarations;
mod expressions;
mod lexer;
mod tests;
pub use lexer::lex;

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    aliases: HashSet<&'a str>,
    externs: HashSet<&'a str>,
    records: HashSet<&'a str>,
    functions: HashSet<&'a str>,
}

pub fn parse(file: &str, source: &str) -> Checked<Module> {
    let mut tokens = lex(file, source)?;
    let end = source.len();
    tokens.push(Token {
        text: String::new(),
        span: Span {
            file: file.into(),
            start: end,
            end,
        },
    });
    let mut p = Parser {
        tokens: &tokens,
        pos: 0,
        depth: 0,
        aliases: HashSet::new(),
        externs: HashSet::new(),
        records: HashSet::new(),
        functions: HashSet::new(),
    };
    let mut braces = 0usize;
    for (i, t) in tokens.iter().enumerate() {
        match t.text.as_str() {
            "{" => braces += 1,
            "}" => braces = braces.saturating_sub(1),
            "extern" if braces == 0 => {
                p.externs.insert(&tokens[i + 1].text);
            }
            "type" if braces == 0 => {
                p.records.insert(&tokens[i + 1].text);
            }
            "fn" if braces == 0 => {
                p.functions.insert(&tokens[i + 1].text);
            }
            "import" if braces == 0 && tokens.get(i + 2).is_some_and(|t| t.text == "as") => {
                p.aliases.insert(&tokens[i + 3].text);
            }
            _ => {}
        }
    }
    declarations::module(&mut p)
}

fn peek<'a>(p: &Parser<'a>) -> &'a Token {
    &p.tokens[p.pos]
}

fn current<'a>(p: &Parser<'a>) -> &'a str {
    &peek(p).text
}

fn ahead<'a>(p: &Parser<'a>, n: usize) -> Option<&'a str> {
    p.tokens.get(p.pos + n).map(|t| t.text.as_str())
}

fn take(p: &mut Parser) -> Token {
    let token = peek(p).clone();
    p.pos += 1;
    token
}

fn accept(p: &mut Parser, s: &str) -> bool {
    if current(p) != s {
        return false;
    }
    p.pos += 1;
    true
}

fn expect(p: &mut Parser, s: &str) -> Checked<()> {
    if accept(p, s) {
        Ok(())
    } else {
        Err(error(&peek(p).span, format!("expected '{s}'")))
    }
}

fn span(p: &Parser, start: usize) -> Span {
    Span {
        start,
        ..p.tokens[p.pos - 1].span.clone()
    }
}

fn expr(p: &Parser, start: usize, kind: Kind) -> Expr {
    Expr {
        span: span(p, start),
        ty: String::new(),
        kind,
    }
}

fn identifier(s: &str) -> bool {
    s != "_"
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn name(p: &mut Parser) -> Checked<Token> {
    if !identifier(current(p)) {
        return Err(error(&peek(p).span, "expected identifier"));
    }
    Ok(take(p))
}

fn qualified(p: &mut Parser) -> Checked<Token> {
    let mut id = name(p)?;
    if p.aliases.contains(id.text.as_str()) && accept(p, ".") {
        append(&mut id, ".", name(p)?)
    }
    Ok(id)
}

fn append(id: &mut Token, separator: &str, suffix: Token) {
    id.span.end = suffix.span.end;
    id.text.push_str(separator);
    id.text.push_str(&suffix.text)
}

fn literal(p: &mut Parser) -> Checked<Token> {
    if !current(p).starts_with('"') {
        return Err(error(&peek(p).span, "expected string"));
    }
    lexer::decode(take(p))
}

fn key(p: &mut Parser) -> Checked<Token> {
    if current(p).starts_with('"') {
        literal(p)
    } else {
        name(p)
    }
}

fn number(p: &mut Parser) -> Checked<u64> {
    let t = peek(p);
    let n = t
        .text
        .parse()
        .map_err(|_| error(&t.span, "expected integer"))?;
    p.pos += 1;
    Ok(n)
}

fn comma_list<T>(
    p: &mut Parser,
    end: &str,
    item: fn(&mut Parser) -> Checked<T>,
) -> Checked<Vec<T>> {
    let mut items = Vec::new();
    while current(p) != end {
        items.push(item(p)?);
        if !accept(p, ",") {
            break;
        }
    }
    expect(p, end)?;
    Ok(items)
}

fn annotation(p: &mut Parser) -> Checked<Option<Token>> {
    accept(p, ":").then(|| type_ref(p)).transpose()
}

fn type_ref(p: &mut Parser) -> Checked<Token> {
    let start = p.pos;
    let mut levels = 0;
    loop {
        let id = name(p)?;
        if accept(p, ".") {
            name(p)?;
        }
        if !matches!(id.text.as_str(), "List" | "Option" | "Result") {
            break;
        }
        expect(p, "<")?;
        levels += 1;
    }
    for _ in 0..levels {
        expect(p, ">")?;
    }
    let text = p.tokens[start..p.pos]
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    Ok(Token {
        span: span(p, p.tokens[start].span.start),
        text,
    })
}
