use super::*;

pub(super) fn validate(ctx: &mut Context, body: &mut Block) -> Checked<()> {
    let mut scope = Scope::default();
    let mut http = HashSet::new();
    for statement in body {
        if let Kind::MockHttp(verb, url, status, ..) = &statement.kind {
            if !matches!(verb.as_str(), "GET" | "POST" | "PATCH" | "PUT" | "DELETE") {
                return Err(error(&statement.span, "unsupported HTTP method"));
            }
            if !(100..=599).contains(status) {
                return Err(error(&statement.span, "invalid HTTP status"));
            }
            if !http.insert((verb.clone(), url.clone())) {
                return Err(error(&statement.span, "duplicate HTTP mock"));
            }
        }
        infer(ctx, &mut scope, statement, "")?;
    }
    Ok(())
}

pub(super) fn target(ctx: &mut Context, scope: &mut Scope, target: &mut Target) -> Checked<String> {
    let id = &target.name;
    let Some(f) = ctx.functions.get(&id.text) else {
        return Err(error(&id.span, format!("unknown function: {}", id.text)));
    };
    calls::arity(id, target.args.len(), f.params.len())?;
    let result = f
        .result
        .clone()
        .ok_or_else(|| error(&id.span, "missing function result"))?;
    let params = f.params.clone();
    for (arg, ty) in target.args.iter_mut().zip(params) {
        if let Some(value) = arg {
            expected(ctx, scope, value, &ty)?;
        }
    }
    Ok(result)
}

pub(super) fn function(
    ctx: &mut Context,
    scope: &mut Scope,
    call: &mut Target,
    value: &mut Expr,
) -> Checked<()> {
    let result = target(ctx, scope, call)?;
    let mut body = Scope {
        locals: scope.locals.clone(),
        fallible: false,
    };
    infer(ctx, &mut body, value, success(&result).unwrap_or(&result))?;
    if body.fallible && success(&result).is_none() {
        return Err(error(
            &value.span,
            format!("mock must return {result} without failure"),
        ));
    }
    if success(&result) != Some(&value.ty) {
        require(&value.span, &value.ty, &result)?;
    }
    Ok(())
}
