use super::{Frame, call, eval, lookup, sequence};
use crate::model::*;
use crate::runtime::{HttpReply, Rule, Runtime};

fn matches(expected: &[Option<Value>], actual: &[Value]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .zip(actual)
            .all(|(pattern, value)| pattern.as_ref().is_none_or(|p| p == value))
}

fn rule_for(runtime: &Runtime, name: &str, args: &[Value], site: &Span) -> Checked<Option<Rule>> {
    let mut mocked = false;
    for rule in runtime.rules.iter().filter(|rule| rule.name == name) {
        mocked = true;
        if matches(&rule.args, args) {
            return Ok(Some(rule.clone()));
        }
    }
    if mocked {
        return Err(error(site, format!("no matching mock for {name}")));
    }
    Ok(None)
}

pub(super) fn intercept(
    module: &Module,
    name: &str,
    args: &[Value],
    site: &Span,
    depth: usize,
    runtime: &mut Runtime,
) -> Result<Option<Value>, Failure> {
    let rule = rule_for(runtime, name, args, site)?;
    runtime.calls.push((name.to_owned(), args.to_vec()));
    if let Some(rule) = rule {
        let mut frame = Frame {
            module,
            depth,
            locals: rule.locals,
        };
        return eval(&mut frame, &rule.body, runtime).map(Some);
    }
    if let Some(target) = runtime.overrides.get(name) {
        let function = lookup(module, target)
            .ok_or_else(|| error(site, format!("unknown function {target}")))?;
        return call(module, function, args.to_vec(), site, depth, runtime).map(Some);
    }
    if runtime.blocked.contains(name) {
        return Err(error(site, format!("unmocked module function: {name}")).into());
    }
    Ok(None)
}

fn expected(
    frame: &mut Frame,
    target: &Target,
    runtime: &mut Runtime,
) -> Result<Vec<Option<Value>>, Failure> {
    target
        .args
        .iter()
        .map(|arg| {
            arg.as_ref()
                .map(|expr| eval(frame, expr, runtime))
                .transpose()
        })
        .collect()
}

pub(super) fn statement(frame: &mut Frame, expr: &Expr, runtime: &mut Runtime) -> Outcome {
    match &expr.kind {
        Kind::Assert(left, right) => {
            let actual = eval(frame, left, runtime)?;
            if let Some(right) = right {
                let expected = eval(frame, right, runtime)?;
                if actual != expected {
                    return Err(error(
                        &expr.span,
                        format!(
                            "assertion failed: {} != {}",
                            crate::display(&actual),
                            crate::display(&expected)
                        ),
                    )
                    .into());
                }
            } else if !matches!(actual, Value::Err(..)) {
                return Err(error(&expr.span, "assertion failed: expected Err").into());
            }
        }
        Kind::Called(target, count) => {
            let name = &target.name.text;
            let args = expected(frame, target, runtime)?;
            let actual = runtime
                .calls
                .iter()
                .filter(|(id, values)| id == name && matches(&args, values))
                .count() as u64;
            match count {
                Some(n) if *n != actual => {
                    return Err(error(
                        &target.name.span,
                        format!("expected {n} matching calls to {name}, found {actual}"),
                    )
                    .into());
                }
                None if actual == 0 => {
                    return Err(error(
                        &target.name.span,
                        format!("expected a matching call to {name}"),
                    )
                    .into());
                }
                _ => {}
            }
        }
        Kind::Mock(target, body) => {
            let args = expected(frame, target, runtime)?;
            runtime.rules.push(Rule {
                name: target.name.text.clone(),
                args,
                body: *body.clone(),
                locals: frame.locals.clone(),
            });
        }
        Kind::MockProcess(id, status, stdout, stderr) => {
            runtime
                .mocks
                .insert(id.text.clone(), (*status, stdout.clone(), stderr.clone()));
        }
        Kind::MockHttp(verb, url, status, body, headers) => {
            runtime.http.insert(
                format!("{verb} {url}"),
                HttpReply {
                    status: *status,
                    body: body.clone(),
                    headers: headers.clone(),
                },
            );
        }
        Kind::MockModule(_, _, body) => {
            sequence(frame, body, runtime)?;
        }
        _ => unreachable!(),
    }
    Ok(Value::Unit)
}
