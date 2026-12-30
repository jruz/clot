use super::*;

pub(super) fn branches(
    ctx: &mut Context,
    scope: &mut Scope,
    span: &Span,
    input: &str,
    arms: &mut [Arm],
    target: &str,
) -> Checked<String> {
    let mut seen = HashSet::new();
    let mut wildcard = false;
    let mut result = String::new();
    for arm in arms {
        let mut branch = scope.clone();
        for pattern in &arm.patterns {
            let id = match pattern {
                Pattern::Name(t, _) | Pattern::Text(t) => t,
            };
            if wildcard {
                return Err(error(&id.span, "unreachable match arm"));
            }
            wildcard = bind(ctx, &mut branch, input, pattern, arm.patterns.len() > 1)?;
            if !wildcard && !seen.insert(id.text.clone()) {
                return Err(error(&id.span, "duplicate match arm"));
            }
        }
        if target == "IpAddress"
            && let Kind::Text(value) = &arm.body.kind
        {
            calls::ipv4(&arm.body.span, value)?;
            arm.body.ty = target.into();
        } else {
            infer(ctx, &mut branch, &mut arm.body, target)?;
        }
        scope.fallible |= branch.fallible;
        if result.is_empty() {
            result.clone_from(&arm.body.ty);
        }
        require(&arm.body.span, &arm.body.ty, &result)?;
    }
    if !wildcard {
        exhaustive(ctx, span, input, &seen)?;
    }
    Ok(result)
}
fn exhaustive(ctx: &Context, span: &Span, input: &str, seen: &HashSet<String>) -> Checked<()> {
    if input == "Bool" && seen.contains("true") && seen.contains("false") {
        return Ok(());
    }
    if let Some(TypeKind::Enum(tags)) = declarations::kind(ctx, input) {
        for (tag, _) in tags {
            if !seen.contains(&tag.text) {
                return Err(error(span, format!("missing match arm: {}", tag.text)));
            }
        }
        if !tags.is_empty() {
            return Ok(());
        }
    }
    Err(error(span, "missing match arm: _"))
}
fn bind(
    ctx: &Context,
    scope: &mut Scope,
    input: &str,
    pattern: &Pattern,
    grouped: bool,
) -> Checked<bool> {
    let (id, payload) = match pattern {
        Pattern::Text(t) => {
            if input == "IpAddress" {
                calls::ipv4(&t.span, &t.text)?;
            } else {
                require(&t.span, input, "String")?;
            }
            return Ok(false);
        }
        Pattern::Name(id, payload) => (id, payload),
    };
    if let Some((owner, ty)) = ctx.variants.get(&id.text) {
        require(&id.span, owner, input)?;
        match (payload, ty) {
            (Some(arg), Some(ty)) => {
                if arg.text != "_" {
                    binding(scope, arg, ty, grouped)?;
                }
            }
            (None, None) => {}
            _ => return Err(error(&id.span, "incorrect variant payload")),
        }
        return Ok(false);
    }
    if payload.is_some() || id.text.starts_with(|c: char| c.is_ascii_uppercase()) {
        return Err(error(&id.span, "unknown variant"));
    }
    if matches!(id.text.as_str(), "true" | "false") {
        require(&id.span, input, "Bool")?;
        return Ok(false);
    }
    binding(scope, id, input, grouped)?;
    Ok(true)
}
fn binding(scope: &mut Scope, id: &Token, ty: &str, grouped: bool) -> Checked<()> {
    if grouped {
        return Err(error(&id.span, "binding needs its own arm"));
    }
    if id.text != "_" {
        scope.locals.insert(id.text.clone(), ty.into());
    }
    Ok(())
}
