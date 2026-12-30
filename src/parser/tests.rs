use super::*;
use expressions::{binding, expression, pipeline};

pub(super) fn test(p: &mut Parser) -> Checked<Test> {
    let title = literal(p)?;
    expect(p, "{")?;
    let mut body = Vec::new();
    while !accept(p, "}") {
        if current(p) == "let" {
            body.push(binding(p)?);
            continue;
        }
        let start = peek(p).span.start;
        let kind = if accept(p, "mock") {
            mock(p)?
        } else {
            expect(p, "assert")?;
            assertion(p)?
        };
        body.push(expr(p, start, kind));
    }
    Ok(Test { title, body })
}

fn target(p: &mut Parser, name: Token) -> Checked<Target> {
    expect(p, "(")?;
    let args = comma_list(p, ")", |p| {
        if accept(p, "_") {
            Ok(None)
        } else {
            expression(p).map(Some)
        }
    })?;
    Ok(Target { name, args })
}

fn assertion(p: &mut Parser) -> Checked<Kind> {
    if current(p) == "called" && ahead(p, 1) != Some("(") {
        p.pos += 1;
        let name = qualified(p)?;
        let target = target(p, name)?;
        let count = accept(p, "==").then(|| number(p)).transpose()?;
        return Ok(Kind::Called(target, count));
    }
    let actual = Box::new(pipeline(p)?);
    let expected = if accept(p, "is") {
        expect(p, "Err")?;
        None
    } else {
        expect(p, "==")?;
        Some(Box::new(expression(p)?))
    };
    Ok(Kind::Assert(actual, expected))
}

fn mock(p: &mut Parser) -> Checked<Kind> {
    let id = qualified(p)?;
    if current(p) == "(" {
        return rule(p, id);
    }
    if p.aliases.contains(id.text.as_str()) {
        return module_mock(p, id);
    }
    if !p.externs.contains(id.text.as_str()) {
        let verb = match id.text.as_str() {
            "http_request" => literal(p)?.text,
            "http_get" | "http_download" | "http_pages" => "GET".into(),
            "http_post" | "http_post_response" => "POST".into(),
            _ => return process(p, id),
        };
        if !matches!(verb.as_str(), "GET" | "POST" | "PATCH" | "PUT" | "DELETE") {
            return Err(error(&id.span, "unsupported HTTP method"));
        }
        return http(p, verb);
    }
    process(p, id)
}

fn rule(p: &mut Parser, id: Token) -> Checked<Kind> {
    let target = target(p, id)?;
    expect(p, "=>")?;
    Ok(Kind::Mock(target, Box::new(expression(p)?)))
}

fn module_mock(p: &mut Parser, id: Token) -> Checked<Kind> {
    if accept(p, "=") {
        return Ok(Kind::MockModule(id, Some(name(p)?), Vec::new()));
    }
    expect(p, "{")?;
    let mut rules = Vec::new();
    while !accept(p, "}") {
        let member = name(p)?;
        let start = member.span.start;
        let kind = rule(p, member)?;
        rules.push(expr(p, start, kind));
        accept(p, ",");
    }
    Ok(Kind::MockModule(id, None, rules))
}

fn status(p: &mut Parser) -> Checked<Token> {
    expect(p, "{")?;
    expect(p, "status")?;
    expect(p, ":")?;
    if current(p).is_empty() {
        return Err(error(&peek(p).span, "expected status"));
    }
    Ok(take(p))
}

fn process(p: &mut Parser, id: Token) -> Checked<Kind> {
    if accept(p, "=>") {
        return Ok(Kind::MockProcess(id, 0, literal(p)?.text, String::new()));
    }
    let t = status(p)?;
    let code = t
        .text
        .parse()
        .map_err(|_| error(&t.span, "expected exit status from 0 to 255"))?;
    let mut stdout = String::new();
    let mut stderr = String::new();
    while !accept(p, "}") {
        let out = if accept(p, "stderr") {
            &mut stderr
        } else {
            expect(p, "stdout")?;
            &mut stdout
        };
        expect(p, ":")?;
        *out = literal(p)?.text;
    }
    Ok(Kind::MockProcess(id, code, stdout, stderr))
}

fn http(p: &mut Parser, verb: String) -> Checked<Kind> {
    let url = literal(p)?.text;
    let t = status(p)?;
    let code = t
        .text
        .parse()
        .ok()
        .filter(|n| (100..=599).contains(n))
        .ok_or_else(|| error(&t.span, "expected HTTP status 100–599"))?;
    let mut headers = Vec::new();
    while accept(p, "header") {
        expect(p, ":")?;
        let key = literal(p)?.text;
        expect(p, "=>")?;
        headers.push((key, literal(p)?.text))
    }
    expect(p, "body")?;
    expect(p, ":")?;
    let body = literal(p)?.text;
    expect(p, "}")?;
    Ok(Kind::MockHttp(verb, url, code, body, headers))
}
