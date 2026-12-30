use super::*;

pub(super) fn module(p: &mut Parser) -> Checked<Module> {
    let mut m = Module::default();
    while !current(p).is_empty() {
        let start = peek(p).span.start;
        let public = accept(p, "pub");
        match current(p) {
            "import" if !public => {
                p.pos += 1;
                imports(p, &mut m)?;
            }
            "extern" if !public => {
                p.pos += 1;
                let id = key(p)?;
                if id.text.is_empty() || id.text.contains('\0') {
                    return Err(error(&id.span, "invalid command name"));
                }
                m.externs.push(id);
            }
            "fn" => {
                p.pos += 1;
                m.functions.push(function(p, start, public)?)
            }
            "test" if !public => {
                p.pos += 1;
                m.tests.push(tests::test(p)?)
            }
            "type" | "enum" | "newtype" => m.types.push(declaration(p, public)?),
            _ => return Err(error(&peek(p).span, "expected declaration")),
        }
    }
    Ok(m)
}

fn imports(p: &mut Parser, m: &mut Module) -> Checked<()> {
    let path = literal(p)?;
    if accept(p, "as") {
        m.imports.push(Import {
            path,
            alias: name(p)?,
        });
        return Ok(());
    }
    expect(p, "{")?;
    if current(p) == "}" {
        return Err(error(&peek(p).span, "expected identifier"));
    }
    for mut alias in comma_list(p, "}", name)? {
        alias.text.insert(0, '.');
        m.imports.push(Import {
            path: path.clone(),
            alias,
        })
    }
    Ok(())
}

fn declaration(p: &mut Parser, public: bool) -> Checked<TypeDecl> {
    let keyword = take(p);
    let name = name(p)?;
    let kind = match keyword.text.as_str() {
        "newtype" => {
            expect(p, "(")?;
            expect(p, "String")?;
            expect(p, ")")?;
            let ipv4 = accept(p, "where");
            if ipv4 {
                expect(p, "valid_ip")?
            }
            TypeKind::Newtype { ipv4 }
        }
        "enum" => {
            expect(p, "{")?;
            if current(p) == "}" {
                return Err(error(&peek(p).span, "expected variant"));
            }
            TypeKind::Enum(comma_list(p, "}", variant)?)
        }
        _ => TypeKind::Record(fields(p, type_ref)?),
    };
    Ok(TypeDecl { public, name, kind })
}

fn variant(p: &mut Parser) -> Checked<(Token, Option<Token>)> {
    let id = name(p)?;
    let payload = if accept(p, "(") {
        let ty = type_ref(p)?;
        expect(p, ")")?;
        Some(ty)
    } else {
        None
    };
    Ok((id, payload))
}

pub(super) fn fields<T>(
    p: &mut Parser,
    value: fn(&mut Parser) -> Checked<T>,
) -> Checked<Vec<(Token, T)>> {
    expect(p, "{")?;
    let mut fields = Vec::new();
    while !accept(p, "}") {
        let id = key(p)?;
        expect(p, ":")?;
        fields.push((id, value(p)?));
        accept(p, ",");
    }
    Ok(fields)
}

fn function(p: &mut Parser, start: usize, public: bool) -> Checked<Function> {
    let name = name(p)?;
    expect(p, "(")?;
    let params = comma_list(p, ")", parameter)?;
    let raw = accept(p, "raw");
    let output = accept(p, "->").then(|| type_ref(p)).transpose()?;
    let needs = accept(p, "needs").then(|| capabilities(p)).transpose()?;
    let body = if accept(p, "{") {
        Some(body(p)?)
    } else if public && output.is_some() {
        None
    } else {
        return Err(error(
            &peek(p).span,
            "expected function body or typed public contract",
        ));
    };
    Ok(Function {
        span: span(p, start),
        name,
        public,
        params,
        raw,
        output,
        needs,
        body,
        result: String::new(),
    })
}

fn body(p: &mut Parser) -> Checked<Block> {
    let mut body = Vec::new();
    while current(p) == "let" {
        body.push(expressions::binding(p)?)
    }
    let result = expressions::expression(p)?;
    if let Kind::Name(id) = &result.kind
        && current(p).starts_with('-')
    {
        return Err(error(
            &id.span,
            format!("unknown binding or undeclared command: {}", id.text),
        ));
    }
    body.push(result);
    expect(p, "}")?;
    Ok(body)
}

fn parameter(p: &mut Parser) -> Checked<Parameter> {
    let rest = accept(p, "...");
    let mut flag = None;
    let mut short = None;
    let name = if !rest && current(p).starts_with("--") {
        let mut t = take(p);
        let id = t.text[2..].replace('-', "_");
        if !identifier(&id) || id == "help" || t.text.starts_with("---") {
            return Err(error(&t.span, "expected a flag name other than --help"));
        }
        flag = Some(t.text);
        t.text = id;
        if accept(p, "(") {
            let s = current(p);
            if s.len() != 2
                || !s.starts_with('-')
                || !s.as_bytes()[1].is_ascii_alphabetic()
                || s == "-h"
            {
                return Err(error(&peek(p).span, "expected a short flag other than -h"));
            }
            short = Some(take(p).text);
            expect(p, ")")?;
        }
        t
    } else {
        name(p)?
    };
    expect(p, ":")?;
    let ty = type_ref(p)?;
    Ok(Parameter {
        name,
        ty,
        flag,
        short,
        rest,
    })
}

fn capabilities(p: &mut Parser) -> Checked<Vec<Token>> {
    expect(p, "{")?;
    let mut needs = comma_list(p, "}", name)?;
    let mut seen = HashSet::new();
    for t in &needs {
        if !matches!(
            t.text.as_str(),
            "process" | "http" | "stdio" | "fs" | "env" | "cli" | "system"
        ) {
            return Err(error(
                &t.span,
                format!(
                    "unknown capability: {}; expected process, http, stdio, fs, env, cli or system",
                    t.text
                ),
            ));
        }
        if !seen.insert(&t.text) {
            return Err(error(&t.span, format!("duplicate capability: {}", t.text)));
        }
    }
    needs.sort_by(|a, b| a.text.cmp(&b.text));
    Ok(needs)
}
