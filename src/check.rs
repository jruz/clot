use crate::model::*;
use std::collections::{HashMap, HashSet};

mod calls;
mod declarations;
mod mocks;
mod patterns;
mod schemas;

struct Signature {
    params: Vec<String>,
    result: Option<String>,
}
struct Context<'a> {
    types: &'a mut Vec<TypeDecl>,
    functions: HashMap<String, Signature>,
    variants: HashMap<String, (String, Option<String>)>,
    externs: &'a [Token],
}
#[derive(Default, Clone)]
struct Scope {
    locals: HashMap<String, String>,
    fallible: bool,
}

pub fn check(module: &mut Module) -> Checked<()> {
    let mut ctx = declarations::collect(&mut module.types, &module.functions, &module.externs)?;
    for function in &mut module.functions {
        function.result = routine(&mut ctx, function)?;
        let signature = ctx
            .functions
            .get_mut(&function.name.text)
            .ok_or_else(|| error(&function.name.span, "missing function signature"))?;
        signature.result = Some(function.result.clone());
    }
    for test in &mut module.tests {
        mocks::validate(&mut ctx, &mut test.body)?;
    }
    for test in &module.tests {
        crate::modules::substitutions(module, test, &mut Default::default())?;
    }
    Ok(())
}

fn inner<'a>(ty: &'a str, prefix: &str) -> Option<&'a str> {
    ty.strip_prefix(prefix)?.strip_suffix('>')
}

fn success(ty: &str) -> Option<&str> {
    inner(ty, "Result<")
}

fn element<'a>(span: &Span, ty: &'a str) -> Checked<&'a str> {
    inner(ty, "List<").ok_or_else(|| error(span, format!("expected List<T>, found {ty}")))
}

fn require(span: &Span, actual: &str, expected: &str) -> Checked<()> {
    if actual != expected {
        return Err(error(span, format!("expected {expected}, found {actual}")));
    }
    Ok(())
}

fn expected(ctx: &mut Context, scope: &mut Scope, e: &mut Expr, ty: &str) -> Checked<()> {
    infer(ctx, scope, e, ty)?;
    require(&e.span, &e.ty, ty)
}

fn routine(ctx: &mut Context, f: &mut Function) -> Checked<String> {
    let declared = f.output.as_ref().map(|t| t.text.as_str());
    let Some(body) = &mut f.body else {
        return declared
            .map(String::from)
            .ok_or_else(|| error(&f.name.span, "contract needs a declared return type"));
    };
    let Some((last, bindings)) = body.split_last_mut() else {
        return Err(error(&f.span, "expected expression"));
    };
    let mut scope = Scope {
        locals: f
            .params
            .iter()
            .map(|p| (p.name.text.clone(), p.ty.text.clone()))
            .collect(),
        fallible: false,
    };
    for binding in bindings {
        infer(ctx, &mut scope, binding, "")?;
    }
    let target = declared.unwrap_or("");
    infer(ctx, &mut scope, last, success(target).unwrap_or(target))?;
    if let Some(result) = declared {
        if scope.fallible && success(result).is_none() {
            return Err(error(&last.span, "function must return Result"));
        }
        if success(result) != Some(&last.ty) {
            require(&last.span, &last.ty, result)?;
        }
        return Ok(result.into());
    }
    if scope.fallible && success(&last.ty).is_none() {
        return Ok(format!("Result<{}>", last.ty));
    }
    Ok(last.ty.clone())
}

fn infer(ctx: &mut Context, scope: &mut Scope, e: &mut Expr, target: &str) -> Checked<()> {
    let span = &e.span;
    e.ty = match &mut e.kind {
        Kind::Text(_) => "String".into(),
        Kind::Int(_) => "Int".into(),
        Kind::Bool(_) => "Bool".into(),
        Kind::Name(id) => calls::binding(ctx, scope, id)?,
        Kind::Call(id, args) => calls::call(ctx, scope, id, args)?,
        Kind::Stage(id, input, args) => calls::stage(ctx, scope, id, input, args, target)?,
        Kind::Field(input, key) => {
            infer(ctx, scope, input, target)?;
            schemas::field(ctx, &input.ty, key)?
        }
        Kind::Unwrap(input) => {
            infer(ctx, scope, input, target)?;
            scope.fallible = true;
            success(&input.ty)
                .ok_or_else(|| error(span, "expected Result"))?
                .into()
        }
        Kind::Compare(op, left, right) => {
            if matches!(op.as_str(), "<" | ">") {
                expected(ctx, scope, left, "Int")?;
            } else {
                infer(ctx, scope, left, "")?;
            }
            expected(ctx, scope, right, &left.ty)?;
            "Bool".into()
        }
        Kind::Record(name, fields) => {
            let owner = name.as_ref().map(|n| n.text.as_str()).or_else(|| {
                matches!(declarations::kind(ctx, target), Some(TypeKind::Record(_)))
                    .then_some(target)
            });
            schemas::record(ctx, scope, span, owner, fields, false)?
        }
        Kind::Update(input, fields) => {
            infer(ctx, scope, input, target)?;
            schemas::record(ctx, scope, span, Some(&input.ty), fields, true)?
        }
        Kind::List(items) => list(ctx, scope, span, items, target)?,
        Kind::Match(input, arms) => {
            infer(ctx, scope, input, target)?;
            patterns::branches(ctx, scope, span, &input.ty, arms, target)?
        }
        Kind::Transform {
            input,
            param,
            annotation,
            body,
            filter,
            parallel,
        } => {
            infer(ctx, scope, input, target)?;
            let item = element(&input.span, &input.ty)?;
            if let Some(ty) = annotation {
                require(&ty.span, &ty.text, item)?;
            }
            if let Some(options) = parallel {
                jobs(ctx, scope, options)?;
            }
            let mut child = Scope {
                locals: scope.locals.clone(),
                fallible: false,
            };
            child.locals.insert(param.text.clone(), item.into());
            infer(ctx, &mut child, body, "")?;
            if *filter {
                require(&body.span, &body.ty, "Bool")?;
            }
            let output = transformed(scope, child.fallible, &body.ty, parallel.as_ref());
            if *filter {
                input.ty.clone()
            } else {
                format!("List<{output}>")
            }
        }
        Kind::Let(id, annotation, value) => {
            if let Some(ty) = annotation {
                declarations::known(ctx, ty, &ty.text)?;
                expected(ctx, scope, value, &ty.text)?;
            } else {
                infer(ctx, scope, value, "")?;
            }
            scope.locals.insert(id.text.clone(), value.ty.clone());
            "()".into()
        }
        Kind::Assert(left, right) => {
            infer(ctx, scope, left, "")?;
            if let Some(rhs) = right {
                expected(ctx, scope, rhs, &left.ty)?;
            } else if success(&left.ty).is_none() {
                return Err(error(&left.span, "expected Result"));
            }
            "()".into()
        }
        Kind::Called(target, _) => {
            mocks::target(ctx, scope, target)?;
            "()".into()
        }
        Kind::Mock(target, value) => {
            mocks::function(ctx, scope, target, value)?;
            "()".into()
        }
        Kind::MockModule(_, _, body) => {
            for item in body {
                infer(ctx, scope, item, "")?;
            }
            "()".into()
        }
        Kind::MockProcess(id, ..) => {
            if !external(ctx, id) {
                return Err(error(&id.span, format!("undeclared command: {}", id.text)));
            }
            "()".into()
        }
        Kind::MockHttp(..) => "()".into(),
    };
    Ok(())
}

fn list(
    ctx: &mut Context,
    scope: &mut Scope,
    span: &Span,
    items: &mut [(bool, Expr)],
    target: &str,
) -> Checked<String> {
    let hint = inner(target, "List<");
    let Some(((spread, first), rest)) = items.split_first_mut() else {
        return hint
            .map(|_| target.into())
            .ok_or_else(|| error(span, "cannot infer empty list element type"));
    };
    infer(
        ctx,
        scope,
        first,
        if *spread { target } else { hint.unwrap_or("") },
    )?;
    let item = if *spread {
        element(&first.span, &first.ty)?
    } else {
        &first.ty
    };
    let ty = format!("List<{item}>");
    for (spread, value) in rest {
        expected(ctx, scope, value, if *spread { &ty } else { item })?;
    }
    Ok(ty)
}

fn jobs(ctx: &mut Context, scope: &mut Scope, options: &mut Parallel) -> Checked<()> {
    let count = &mut options.jobs;
    match count.kind {
        Kind::Int(0) => return Err(error(&count.span, "job count must be positive")),
        Kind::Int(_) => infer(ctx, scope, count, "")?,
        _ => expected(ctx, scope, count, "String")?,
    }
    if !(1..=i64::MAX as u64 / 1_000_000).contains(&options.timeout_ms) {
        return Err(error(&count.span, "invalid timeout in milliseconds"));
    }
    Ok(())
}

fn transformed(scope: &mut Scope, fallible: bool, ty: &str, options: Option<&Parallel>) -> String {
    if let Some(options) = options {
        if options.settled {
            return if success(ty).is_some() {
                ty.into()
            } else {
                format!("Result<{ty}>")
            };
        }
        scope.fallible |= success(ty).is_some() || fallible;
        return success(ty).unwrap_or(ty).into();
    }
    scope.fallible |= fallible;
    ty.into()
}

fn external(ctx: &Context, id: &Token) -> bool {
    ctx.externs
        .iter()
        .any(|e| e.text == id.text && e.span.file == id.span.file)
}
