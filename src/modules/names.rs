use super::{Exports, Scope, exported};
use crate::model::*;
use std::collections::BTreeSet;

struct Context<'a> {
    scope: &'a Scope,
    roots: &'a BTreeSet<String>,
    locals: Vec<String>,
}

pub(super) fn qualify(module: &mut Module, scope: &Scope, roots: &BTreeSet<String>) -> Checked<()> {
    let mut ctx = Context {
        scope,
        roots,
        locals: Vec::new(),
    };
    for decl in &mut module.types {
        reference(&ctx, &mut decl.name)?;
        match &mut decl.kind {
            TypeKind::Record(fields) => {
                for (_, ty) in fields {
                    annotation(&ctx, ty)?;
                }
            }
            TypeKind::Enum(variants) => {
                for (name, ty) in variants {
                    reference(&ctx, name)?;
                    if let Some(ty) = ty {
                        annotation(&ctx, ty)?;
                    }
                }
            }
            TypeKind::Newtype { .. } => {}
        }
    }
    for function in &mut module.functions {
        reference(&ctx, &mut function.name)?;
        ctx.locals.clear();
        for param in &mut function.params {
            annotation(&ctx, &mut param.ty)?;
            ctx.locals.push(param.name.text.clone());
        }
        if let Some(ty) = &mut function.output {
            annotation(&ctx, ty)?;
        }
        if let Some(body) = &mut function.body {
            block(&mut ctx, body)?;
        }
    }
    for test in &mut module.tests {
        ctx.locals.clear();
        block(&mut ctx, &mut test.body)?;
    }
    Ok(())
}

fn lookup(ctx: &Context, name: &str, span: &Span) -> Checked<String> {
    if let Some((alias, member)) = name.split_once('.') {
        let exports = ctx
            .scope
            .aliases
            .get(alias)
            .ok_or_else(|| error(span, format!("unknown module: {alias}")))?;
        return exported(exports, member, span);
    }
    if let Some(key) = ctx.scope.names.get(name) {
        return Ok(key.clone());
    }
    if ctx.roots.contains(name) {
        return Err(error(span, format!("unknown name: {name}")));
    }
    Ok(name.to_owned())
}

fn reference(ctx: &Context, id: &mut Token) -> Checked<()> {
    id.text = if let Some(ty) = id
        .text
        .strip_suffix(".parse")
        .filter(|ty| !ctx.scope.aliases.contains_key(*ty))
    {
        format!("{}.parse", lookup(ctx, ty, &id.span)?)
    } else {
        lookup(ctx, &id.text, &id.span)?
    };
    Ok(())
}

fn annotation(ctx: &Context, ty: &mut Token) -> Checked<()> {
    let start = ty.text.rfind('<').map_or(0, |i| i + 1);
    let end = ty.text.trim_end_matches('>').len();
    let name = lookup(ctx, &ty.text[start..end], &ty.span)?;
    ty.text.replace_range(start..end, &name);
    Ok(())
}

fn block(ctx: &mut Context, body: &mut [Expr]) -> Checked<()> {
    for expr in body {
        expression(ctx, expr)?;
        if let Kind::Let(id, ..) = &expr.kind {
            ctx.locals.push(id.text.clone());
        }
    }
    Ok(())
}

fn expression(ctx: &mut Context, expr: &mut Expr) -> Checked<()> {
    match &mut expr.kind {
        Kind::Name(id) => {
            if ctx.locals.contains(&id.text) {
                return Ok(());
            }
            if let Some((local, field)) = id.text.split_once('.')
                && ctx.locals.iter().any(|name| name == local)
            {
                let mut base = id.clone();
                base.text = local.into();
                base.span.end = base.span.start + local.len();
                let mut key = id.clone();
                key.text = field.into();
                key.span.start = key.span.end - field.len();
                expr.kind = Kind::Field(
                    Box::new(Expr {
                        span: base.span.clone(),
                        ty: String::new(),
                        kind: Kind::Name(base),
                    }),
                    key,
                );
            } else {
                reference(ctx, id)?;
            }
        }
        Kind::Stage(name, input, args) => {
            expression(ctx, input)?;
            reference(ctx, name)?;
            block(ctx, args)?;
        }
        Kind::Call(name, args) => {
            reference(ctx, name)?;
            block(ctx, args)?;
        }
        Kind::Field(base, _) | Kind::Unwrap(base) => expression(ctx, base)?,
        Kind::Compare(_, a, b) => {
            expression(ctx, a)?;
            expression(ctx, b)?;
        }
        Kind::Assert(a, b) => {
            expression(ctx, a)?;
            if let Some(b) = b {
                expression(ctx, b)?;
            }
        }
        Kind::Record(name, fields) => {
            if let Some(ty) = name {
                reference(ctx, ty)?;
            }
            for (_, value) in fields {
                expression(ctx, value)?;
            }
        }
        Kind::Update(base, fields) => {
            expression(ctx, base)?;
            for (_, value) in fields {
                expression(ctx, value)?;
            }
        }
        Kind::List(items) => {
            for (_, item) in items {
                expression(ctx, item)?;
            }
        }
        Kind::Match(input, arms) => {
            expression(ctx, input)?;
            for arm in arms {
                let saved = ctx.locals.len();
                for pattern in &mut arm.patterns {
                    if let Pattern::Name(id, payload) = pattern {
                        if id.text.contains('.') || ctx.scope.names.contains_key(&id.text) {
                            reference(ctx, id)?;
                        } else {
                            ctx.locals.push(id.text.clone());
                        }
                        if let Some(binding) = payload {
                            ctx.locals.push(binding.text.clone());
                        }
                    }
                }
                expression(ctx, &mut arm.body)?;
                ctx.locals.truncate(saved);
            }
        }
        Kind::Transform {
            input,
            param,
            annotation: ty,
            body,
            parallel,
            ..
        } => {
            expression(ctx, input)?;
            if let Some(spec) = parallel {
                expression(ctx, &mut spec.jobs)?;
            }
            if let Some(ty) = ty {
                annotation(ctx, ty)?;
            }
            ctx.locals.push(param.text.clone());
            expression(ctx, body)?;
            ctx.locals.pop();
        }
        Kind::Let(_, ty, value) => {
            if let Some(ty) = ty {
                annotation(ctx, ty)?;
            }
            expression(ctx, value)?;
        }
        Kind::Called(target, _) => resolve_target(ctx, target, None)?,
        Kind::Mock(target, value) => {
            resolve_target(ctx, target, None)?;
            expression(ctx, value)?;
        }
        Kind::MockModule(alias, replacement, body) => {
            let exports = ctx
                .scope
                .aliases
                .get(&alias.text)
                .ok_or_else(|| error(&alias.span, "unknown module"))?
                .clone();
            alias.text.clone_from(&exports.prefix);
            if let Some(fake) = replacement {
                let other = ctx
                    .scope
                    .aliases
                    .get(&fake.text)
                    .ok_or_else(|| error(&fake.span, "unknown replacement module"))?;
                fake.text.clone_from(&other.prefix);
            }
            for rule in body {
                let Kind::Mock(target, value) = &mut rule.kind else {
                    return Err(error(&rule.span, "expected function mock"));
                };
                resolve_target(ctx, target, Some(&exports))?;
                expression(ctx, value)?;
            }
        }
        Kind::Text(_)
        | Kind::Int(_)
        | Kind::Bool(_)
        | Kind::MockProcess(..)
        | Kind::MockHttp(..) => {}
    }
    Ok(())
}

fn resolve_target(ctx: &mut Context, target: &mut Target, module: Option<&Exports>) -> Checked<()> {
    if let Some(exports) = module {
        target.name.text = exported(exports, &target.name.text, &target.name.span)?;
    } else {
        reference(ctx, &mut target.name)?;
    }
    for arg in target.args.iter_mut().flatten() {
        expression(ctx, arg)?;
    }
    Ok(())
}
