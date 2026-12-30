use super::*;
use declarations::fields;

pub(super) fn binding(p: &mut Parser) -> Checked<Expr> {
    let start = take(p).span.start;
    let id = name(p)?;
    let ty = annotation(p)?;
    expect(p, "=")?;
    let value = expression(p)?;
    Ok(expr(p, start, Kind::Let(id, ty, Box::new(value))))
}

pub(super) fn expression(p: &mut Parser) -> Checked<Expr> {
    if p.depth >= 64 {
        return Err(error(&peek(p).span, "expression nested too deeply"));
    }
    p.depth += 1;
    let left = pipeline(p)?;
    let result = if matches!(current(p), "==" | "!=" | "<" | ">") {
        let op = take(p);
        let right = pipeline(p)?;
        expr(
            p,
            left.span.start,
            Kind::Compare(op.text, Box::new(left), Box::new(right)),
        )
    } else {
        left
    };
    p.depth -= 1;
    Ok(result)
}

pub(super) fn pipeline(p: &mut Parser) -> Checked<Expr> {
    let start = peek(p).span.start;
    let mut value = primary(p)?;
    for _ in 0..512 {
        let kind = match current(p) {
            "?" => {
                p.pos += 1;
                Kind::Unwrap(Box::new(value))
            }
            "." => {
                p.pos += 1;
                Kind::Field(Box::new(value), key(p)?)
            }
            "|" => {
                p.pos += 1;
                stage(p, Box::new(value))?
            }
            _ => return Ok(value),
        };
        value = expr(p, start, kind);
    }
    Err(error(&peek(p).span, "pipeline too long"))
}

fn primary(p: &mut Parser) -> Checked<Expr> {
    let start = peek(p).span.start;
    let kind = match current(p) {
        "[" => {
            p.pos += 1;
            Kind::List(comma_list(p, "]", |p| {
                Ok((accept(p, "..."), expression(p)?))
            })?)
        }
        "{" => Kind::Record(None, fields(p, expression)?),
        "match" => {
            p.pos += 1;
            match_arms(p)?
        }
        "true" | "false" => Kind::Bool(take(p).text == "true"),
        s if s.starts_with('"') => Kind::Text(literal(p)?.text),
        s if s.starts_with(|c: char| c.is_ascii_digit()) => Kind::Int(number(p)?),
        _ => reference(p)?,
    };
    Ok(expr(p, start, kind))
}

fn reference(p: &mut Parser) -> Checked<Kind> {
    let mut id = qualified(p)?;
    if current(p) == "." && ahead(p, 1) == Some("parse") && ahead(p, 2) == Some("(") {
        p.pos += 1;
        append(&mut id, ".", take(p));
    }
    if accept(p, "(") {
        return Ok(Kind::Call(id, comma_list(p, ")", expression)?));
    }
    let record = p.records.contains(id.text.as_str())
        || id.text.contains('.')
        || id.text.starts_with(|c: char| c.is_ascii_uppercase());
    if record && current(p) == "{" && (ahead(p, 2) == Some(":") || ahead(p, 1) == Some("}")) {
        return Ok(Kind::Record(Some(id), fields(p, expression)?));
    }
    if p.externs.contains(id.text.as_str()) {
        return command(p, id);
    }
    Ok(Kind::Name(id))
}

fn command(p: &mut Parser, id: Token) -> Checked<Kind> {
    let mut args = Vec::new();
    while !matches!(
        current(p),
        "|" | "}" | "" | "," | ")" | "]" | "==" | "!=" | "{"
    ) {
        let start = peek(p).span.start;
        let text = if current(p).starts_with('"') {
            literal(p)?.text
        } else {
            let mut word = take(p);
            while word.span.end == peek(p).span.start
                && !matches!(current(p), "" | "|" | "}" | ")" | "]" | "," | "{")
            {
                append(&mut word, "", take(p));
            }
            word.text
        };
        args.push(expr(p, start, Kind::Text(text)));
    }
    Ok(Kind::Call(id, args))
}

fn match_arms(p: &mut Parser) -> Checked<Kind> {
    let input = Box::new(expression(p)?);
    expect(p, "{")?;
    if current(p) == "}" {
        return Err(error(&peek(p).span, "expected match arm"));
    }
    let arms = comma_list(p, "}", arm)?;
    Ok(Kind::Match(input, arms))
}

fn arm(p: &mut Parser) -> Checked<Arm> {
    let mut patterns = vec![pattern(p)?];
    while accept(p, "|") {
        patterns.push(pattern(p)?)
    }
    expect(p, "=>")?;
    let body = expression(p)?;
    Ok(Arm { patterns, body })
}

fn pattern(p: &mut Parser) -> Checked<Pattern> {
    if current(p).starts_with('"') {
        return Ok(Pattern::Text(literal(p)?));
    }
    if current(p) == "_" {
        return Ok(Pattern::Name(take(p), None));
    }
    let id = qualified(p)?;
    let payload = if accept(p, "(") {
        let t = if current(p) == "_" { take(p) } else { name(p)? };
        expect(p, ")")?;
        Some(t)
    } else {
        None
    };
    Ok(Pattern::Name(id, payload))
}

fn stage(p: &mut Parser, input: Box<Expr>) -> Checked<Kind> {
    let mut id = qualified(p)?;
    if p.functions.contains(id.text.as_str()) {
        return Ok(Kind::Stage(id, input, Vec::new()));
    }
    match id.text.as_str() {
        "update" => return Ok(Kind::Update(input, fields(p, expression)?)),
        "map" | "filter" | "par_map" | "par_map_settled" => return transform(p, input, &id.text),
        "from" | "to" => append(&mut id, " ", name(p)?),
        _ if current(p) == "." && ahead(p, 1) == Some("parse") => {
            p.pos += 1;
            append(&mut id, ".", take(p));
        }
        _ => {}
    }
    let args = if accept(p, "(") {
        comma_list(p, ")", expression)?
    } else {
        match id.text.as_str() {
            "replace" => vec![primary(p)?, primary(p)?],
            "split" | "join" | "contains" | "starts_with" | "ends_with" | "regex_captures" => {
                vec![primary(p)?]
            }
            _ => Vec::new(),
        }
    };
    Ok(Kind::Stage(id, input, args))
}

fn transform(p: &mut Parser, input: Box<Expr>, op: &str) -> Checked<Kind> {
    let parallel = if op.starts_with("par_map") {
        let jobs = Box::new(expression(p)?);
        if matches!(jobs.kind, Kind::Int(0)) {
            return Err(error(&jobs.span, "expected positive job count"));
        }
        expect(p, "timeout")?;
        let limit = peek(p);
        let timeout_ms = number(p)?;
        if !(1..=i64::MAX as u64 / 1_000_000).contains(&timeout_ms) {
            return Err(error(
                &limit.span,
                "expected timeout in milliseconds between 1 and 9223372036854",
            ));
        }
        Some(Parallel {
            jobs,
            timeout_ms,
            settled: op == "par_map_settled",
        })
    } else {
        None
    };
    expect(p, "{")?;
    let param = name(p)?;
    let annotation = annotation(p)?;
    expect(p, "=>")?;
    let body = Box::new(expression(p)?);
    expect(p, "}")?;
    Ok(Kind::Transform {
        input,
        param,
        annotation,
        body,
        filter: op == "filter",
        parallel,
    })
}
