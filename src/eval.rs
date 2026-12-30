use crate::model::*;
use crate::runtime::Runtime;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::Instant;

mod operations;
mod testing;

struct Frame<'a> {
    module: &'a Module,
    locals: BTreeMap<String, Value>,
    depth: usize,
}

pub fn invoke(module: &Module, name: &str, args: Vec<Value>, runtime: &mut Runtime) -> Outcome {
    let function = lookup(module, name)
        .ok_or_else(|| error(&Span::default(), format!("unknown function {name}")))?;
    call(module, function, args, &function.name.span, 0, runtime)
}

pub fn block(module: &Module, body: &Block, runtime: &mut Runtime) -> Outcome {
    let mut frame = Frame {
        module,
        locals: BTreeMap::new(),
        depth: 0,
    };
    catch(sequence(&mut frame, body, runtime))
}

fn catch(result: Outcome) -> Outcome {
    match result {
        Err(Failure::Raised(d, code)) => Ok(Value::Err(d, code)),
        other => other,
    }
}

fn lookup<'a>(module: &'a Module, name: &str) -> Option<&'a Function> {
    module.functions.iter().find(|f| f.name.text == name)
}

fn checkpoint(span: &Span, runtime: &Runtime) -> Result<(), Failure> {
    if runtime.cancelled.load(Ordering::Relaxed) {
        return Err(Failure::Raised(error(span, "cancelled"), 1));
    }
    if runtime.deadline.is_some_and(|end| Instant::now() >= end) {
        return Err(Failure::Raised(error(span, "timed out"), 1));
    }
    Ok(())
}

fn call(
    module: &Module,
    function: &Function,
    args: Vec<Value>,
    site: &Span,
    depth: usize,
    runtime: &mut Runtime,
) -> Outcome {
    if depth >= 128 {
        return Err(error(site, "call depth exceeded").into());
    }
    if args.len() != function.params.len() {
        return Err(error(
            site,
            format!(
                "expected {} arguments to {}",
                function.params.len(),
                function.name.text
            ),
        )
        .into());
    }
    catch(run(module, function, args, site, depth + 1, runtime))
}

fn run<'a>(
    module: &'a Module,
    function: &'a Function,
    mut args: Vec<Value>,
    mut site: &'a Span,
    depth: usize,
    runtime: &mut Runtime,
) -> Outcome {
    let name = &function.name.text;
    loop {
        checkpoint(site, runtime)?;
        if runtime.testing
            && let Some(result) = testing::intercept(module, name, &args, site, depth, runtime)?
        {
            return Ok(result);
        }
        let body = function
            .body
            .as_ref()
            .ok_or_else(|| error(site, "missing function body"))?;
        let locals = function
            .params
            .iter()
            .map(|p| p.name.text.clone())
            .zip(args)
            .collect();
        let mut frame = Frame {
            module,
            locals,
            depth,
        };
        let Some((mut tail, prefix)) = body.split_last() else {
            return Ok(Value::Unit);
        };
        sequence(&mut frame, prefix, runtime)?;
        loop {
            match &tail.kind {
                Kind::Unwrap(inner) => {
                    hit(tail, runtime);
                    tail = inner;
                }
                Kind::Match(input, arms) => {
                    hit(tail, runtime);
                    tail = branch(&mut frame, input, arms, runtime)?;
                }
                Kind::Call(id, _) | Kind::Stage(id, _, _) if id.text == *name => {
                    hit(tail, runtime);
                    args = arguments(&mut frame, tail, runtime)?;
                    site = &id.span;
                    break;
                }
                _ => return eval(&mut frame, tail, runtime),
            }
        }
    }
}

fn sequence(frame: &mut Frame, body: &[Expr], runtime: &mut Runtime) -> Outcome {
    let mut value = Value::Unit;
    for expr in body {
        value = eval(frame, expr, runtime)?;
    }
    Ok(value)
}

fn hit(expr: &Expr, runtime: &mut Runtime) {
    if let Some(hits) = &mut runtime.hits {
        hits.insert(expr.span.clone());
    }
}

fn eval(frame: &mut Frame, expr: &Expr, runtime: &mut Runtime) -> Outcome {
    hit(expr, runtime);
    match &expr.kind {
        Kind::Text(s) => Ok(Value::Text(s.clone())),
        Kind::Int(n) => Ok(Value::Int(*n)),
        Kind::Bool(b) => Ok(Value::Bool(*b)),
        Kind::Name(id) => binding(frame, id),
        Kind::Call(id, _) | Kind::Stage(id, _, _) => apply(frame, expr, id, runtime),
        Kind::Unwrap(_) | Kind::Let(..) | Kind::Match(..) | Kind::Compare(..) => {
            control(frame, expr, runtime)
        }
        Kind::Record(..) | Kind::Update(..) | Kind::Field(..) | Kind::Transform { .. } => {
            composite(frame, expr, runtime)
        }
        Kind::List(items) => operations::list(frame, items, runtime),
        _ => testing::statement(frame, expr, runtime),
    }
}

fn binding(frame: &Frame, id: &Token) -> Outcome {
    if let Some(value) = frame.locals.get(&id.text) {
        return Ok(value.clone());
    }
    if variant(frame.module, &id.text) {
        return Ok(Value::Variant(id.text.clone(), None));
    }
    if frame
        .module
        .types
        .iter()
        .any(|ty| ty.name.text == id.text && matches!(ty.kind, TypeKind::Record(_)))
    {
        return Ok(Value::Text(id.text.clone()));
    }
    Err(error(&id.span, format!("unknown binding: {}", id.text)).into())
}

fn apply(frame: &mut Frame, expr: &Expr, id: &Token, runtime: &mut Runtime) -> Outcome {
    let args = arguments(frame, expr, runtime)?;
    if let Some(f) = lookup(frame.module, &id.text) {
        return call(frame.module, f, args, &id.span, frame.depth, runtime);
    }
    checkpoint(&id.span, runtime)?;
    operations::builtin(frame.module, expr, id, args, runtime)
}

fn composite(frame: &mut Frame, expr: &Expr, runtime: &mut Runtime) -> Outcome {
    match &expr.kind {
        Kind::Record(_, fields) => record(frame, BTreeMap::new(), fields, runtime),
        Kind::Update(input, fields) => {
            let Value::Record(base) = eval(frame, input, runtime)? else {
                return Err(error(&input.span, "expected record").into());
            };
            record(frame, base, fields, runtime)
        }
        Kind::Field(input, id) => {
            let Value::Record(mut fields) = eval(frame, input, runtime)? else {
                return Err(error(&input.span, "expected record").into());
            };
            fields
                .remove(&id.text)
                .ok_or_else(|| error(&id.span, format!("unknown field {}", id.text)).into())
        }
        Kind::Transform {
            input,
            param,
            body,
            filter,
            parallel,
            ..
        } => {
            let Value::List(items) = eval(frame, input, runtime)? else {
                return Err(error(&input.span, "expected list").into());
            };
            operations::transform(
                frame,
                items,
                param,
                body,
                *filter,
                parallel.as_ref(),
                runtime,
            )
        }
        _ => unreachable!(),
    }
}

fn control(frame: &mut Frame, expr: &Expr, runtime: &mut Runtime) -> Outcome {
    match &expr.kind {
        Kind::Unwrap(inner) => match eval(frame, inner, runtime)? {
            Value::Err(d, code) => Err(Failure::Raised(d, code)),
            value => Ok(value),
        },
        Kind::Let(id, _, inner) => {
            let value = eval(frame, inner, runtime)?;
            frame.locals.insert(id.text.clone(), value);
            Ok(Value::Unit)
        }
        Kind::Match(input, arms) => {
            let mut scope = Frame {
                locals: frame.locals.clone(),
                ..*frame
            };
            let body = branch(&mut scope, input, arms, runtime)?;
            eval(&mut scope, body, runtime)
        }
        Kind::Compare(op, lhs, rhs) => {
            let a = eval(frame, lhs, runtime)?;
            let b = eval(frame, rhs, runtime)?;
            operations::compare(&expr.span, op, a, b)
        }
        _ => unreachable!(),
    }
}

fn arguments(frame: &mut Frame, expr: &Expr, runtime: &mut Runtime) -> Result<Vec<Value>, Failure> {
    let (input, args) = match &expr.kind {
        Kind::Call(_, args) => (None, args),
        Kind::Stage(_, input, args) => (Some(input.as_ref()), args),
        _ => unreachable!(),
    };
    let mut values = Vec::with_capacity(args.len() + usize::from(input.is_some()));
    for arg in input.into_iter().chain(args) {
        values.push(eval(frame, arg, runtime)?)
    }
    Ok(values)
}

fn record(
    frame: &mut Frame,
    mut base: BTreeMap<String, Value>,
    fields: &[(Token, Expr)],
    runtime: &mut Runtime,
) -> Outcome {
    for (id, expr) in fields {
        base.insert(id.text.clone(), eval(frame, expr, runtime)?);
    }
    Ok(Value::Record(base))
}

fn variant(module: &Module, name: &str) -> bool {
    module.types.iter().any(
        |ty| matches!(&ty.kind,TypeKind::Enum(tags) if tags.iter().any(|(tag,_)|tag.text==name)),
    )
}

fn branch<'a>(
    frame: &mut Frame,
    input: &Expr,
    arms: &'a [Arm],
    runtime: &mut Runtime,
) -> Result<&'a Expr, Failure> {
    let value = eval(frame, input, runtime)?;
    for arm in arms {
        for pattern in &arm.patterns {
            match pattern {
                Pattern::Text(t) if matches!(&value,Value::Text(s) if *s==t.text) => {}
                Pattern::Text(_) => continue,
                Pattern::Name(id, payload) => match id.text.as_str() {
                    "_" => {}
                    "true" | "false" => {
                        if value != Value::Bool(id.text == "true") {
                            continue;
                        }
                    }
                    name if payload.is_some() || variant(frame.module, name) => {
                        let Value::Variant(tag, item) = &value else {
                            continue;
                        };
                        if tag != name {
                            continue;
                        }
                        if let Some(binding) = payload
                            && binding.text != "_"
                        {
                            let item = item
                                .as_deref()
                                .ok_or_else(|| error(&id.span, "missing variant payload"))?;
                            frame.locals.insert(binding.text.clone(), item.clone());
                        }
                    }
                    name => {
                        frame.locals.insert(name.to_owned(), value);
                    }
                },
            }
            return Ok(&arm.body);
        }
    }
    Err(error(&input.span, "no matching pattern").into())
}
