use super::*;
use declarations::kind;

pub(super) fn field(ctx: &Context, owner: &str, key: &Token) -> Checked<String> {
    if let Some(TypeKind::Record(fields)) = kind(ctx, owner)
        && let Some((_, ty)) = fields.iter().find(|(k, _)| k.text == key.text)
    {
        return Ok(ty.text.clone());
    }
    Err(error(
        &key.span,
        format!("unknown field {} on {owner}", key.text),
    ))
}

pub(super) fn record(
    ctx: &mut Context,
    scope: &mut Scope,
    span: &Span,
    owner: Option<&str>,
    fields: &mut [(Token, Expr)],
    update: bool,
) -> Checked<String> {
    let mut keys = HashSet::new();
    let mut schema = Vec::new();
    for (key, value) in fields.iter_mut() {
        if !keys.insert(&key.text) {
            return Err(error(&key.span, "duplicate field"));
        }
        if let Some(owner) = owner {
            let ty = field(ctx, owner, key)?;
            expected(ctx, scope, value, &ty)?;
        } else {
            infer(ctx, scope, value, "")?;
            schema.push((
                key.clone(),
                Token {
                    text: value.ty.clone(),
                    span: value.span.clone(),
                },
            ));
        }
    }
    if let Some(owner) = owner {
        let Some(TypeKind::Record(declared)) = kind(ctx, owner) else {
            return Err(error(span, format!("expected record, found {owner}")));
        };
        if !update && declared.len() != fields.len() {
            return Err(error(span, format!("incomplete {owner} record")));
        }
        return Ok(owner.into());
    }
    let mut text = format!("record@{}", span.start);
    if kind(ctx, &text).is_some() {
        text.push_str(&format!(":{}", ctx.types.len()));
    }
    ctx.types.push(TypeDecl {
        public: false,
        name: Token {
            text: text.clone(),
            span: span.clone(),
        },
        kind: TypeKind::Record(schema),
    });
    Ok(text)
}

pub(super) fn json(
    ctx: &Context,
    span: &Span,
    ty: &str,
    seen: &mut HashSet<String>,
) -> Checked<()> {
    if declarations::primitive(ty) || matches!(kind(ctx, ty), Some(TypeKind::Newtype { .. })) {
        return Ok(());
    }
    if let Some(item) = inner(ty, "List<").or_else(|| inner(ty, "Option<")) {
        return json(ctx, span, item, seen);
    }
    if !seen.insert(ty.into()) {
        return Ok(());
    }
    let Some(TypeKind::Record(fields)) = kind(ctx, ty) else {
        return Err(error(span, format!("unsupported JSON type: {ty}")));
    };
    for (_, field) in fields {
        json(ctx, &field.span, &field.text, seen)?;
    }
    Ok(())
}
pub(super) fn flat(ctx: &Context, id: &Token, ty: &str) -> Checked<()> {
    let name = id.text.strip_prefix("from ").unwrap_or(&id.text);
    let Some(TypeKind::Record(fields)) = kind(ctx, ty) else {
        return Err(error(
            &id.span,
            format!("{name} expects a record, found {ty}"),
        ));
    };
    for (key, field) in fields {
        let scalar = inner(&field.text, "Option<").unwrap_or(&field.text);
        if scalar != "String" && !matches!(kind(ctx, scalar), Some(TypeKind::Newtype { .. })) {
            return Err(error(
                &field.span,
                format!(
                    "{name} expects strings or optional strings, found {} at {ty}.{}",
                    field.text, key.text
                ),
            ));
        }
    }
    Ok(())
}
pub(super) fn decode(ctx: &Context, id: &Token, format: &str, target: &str) -> Checked<String> {
    if target.is_empty() {
        return Err(error(
            &id.span,
            format!("from {format} needs a declared result type"),
        ));
    }
    let ty = if matches!(format, "jsonl" | "csv") {
        element(&id.span, target)?
    } else {
        target
    };
    match format {
        "json" | "jsonl" => json(ctx, &id.span, ty, &mut HashSet::new())?,
        "csv" | "yaml" | "toml" => flat(ctx, id, ty)?,
        _ => return Err(error(&id.span, "expected json, toml, yaml, csv or jsonl")),
    }
    Ok(format!("Result<{target}>"))
}
pub(super) fn cli(ctx: &Context, id: &Token) -> Checked<()> {
    let Some(TypeKind::Record(fields)) = kind(ctx, &id.text) else {
        return Err(error(&id.span, "cli expects a record type"));
    };
    for (key, field) in fields {
        if key.text != "command" && matches!(field.text.as_str(), "String" | "IpAddress" | "Bool") {
            continue;
        }
        let Some(TypeKind::Enum(tags)) = kind(ctx, &field.text) else {
            return Err(error(
                &field.span,
                format!("expected an enum for {}", key.text),
            ));
        };
        if tags.iter().any(|(_, ty)| ty.is_some()) {
            return Err(error(&field.span, "CLI variants cannot take arguments"));
        }
    }
    Ok(())
}
