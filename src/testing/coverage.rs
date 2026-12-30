use crate::model::*;
use std::collections::BTreeSet;
use std::fs;

enum Point<'a> {
    Statement(&'a Span),
    Branch(&'a Span, &'a Span),
}

pub(super) fn report(module: &Module, hits: &BTreeSet<Span>) -> Checked<()> {
    let mut points = Vec::new();
    for expr in module
        .functions
        .iter()
        .filter_map(|f| f.body.as_ref())
        .flatten()
    {
        points.push(Point::Statement(&expr.span));
        nested(expr, &mut points);
    }
    for expr in module.tests.iter().flat_map(|test| &test.body) {
        nested(expr, &mut points);
    }
    let (mut statements, mut branches) = (0, 0);
    let (mut covered_statements, mut covered_branches) = (0, 0);
    let mut file = None;
    let mut source = String::new();
    let mut lines = Vec::new();
    for point in points {
        let (at, covered, kind) = match point {
            Point::Statement(at) => {
                statements += 1;
                let covered = hits.contains(at);
                covered_statements += usize::from(covered);
                (at, covered, "statement")
            }
            Point::Branch(at, body) => {
                branches += 1;
                let covered = hits.contains(body);
                covered_branches += usize::from(covered);
                (at, covered, "branch")
            }
        };
        if file != Some(&at.file) {
            source = fs::read_to_string(at.file.as_ref())
                .map_err(|e| error(at, format!("cannot read coverage source: {e}")))?;
            lines.clear();
            lines.push(0);
            lines.extend(source.match_indices('\n').map(|(i, _)| i + 1));
            file = Some(&at.file);
        }
        let line = lines.partition_point(|&offset| offset <= at.start);
        let prefix = source
            .get(lines[line - 1]..at.start)
            .ok_or_else(|| error(at, "invalid coverage location"))?;
        let column = prefix.chars().count() + 1;
        let status = if covered { "covered" } else { "uncovered" };
        println!("{}:{line}:{column}: {status} {kind}", at.file);
    }
    println!(
        "coverage: statements {covered_statements}/{statements}, branches {covered_branches}/{branches}"
    );
    Ok(())
}

fn nested<'a>(expr: &'a Expr, points: &mut Vec<Point<'a>>) {
    use Kind::*;
    match &expr.kind {
        Match(input, arms) => {
            nested(input, points);
            for arm in arms {
                if let Some(Pattern::Text(token) | Pattern::Name(token, _)) = arm.patterns.first() {
                    points.push(Point::Branch(&token.span, &arm.body.span));
                }
                nested(&arm.body, points);
            }
        }
        Transform {
            input,
            body,
            parallel,
            ..
        } => {
            nested(input, points);
            if let Some(config) = parallel {
                nested(&config.jobs, points);
            }
            points.push(Point::Statement(&body.span));
            nested(body, points);
        }
        Field(inner, _) | Unwrap(inner) | Let(_, _, inner) => nested(inner, points),
        Compare(_, left, right) => {
            nested(left, points);
            nested(right, points);
        }
        Assert(left, right) => {
            nested(left, points);
            if let Some(right) = right {
                nested(right, points);
            }
        }
        Stage(_, _, args) | Call(_, args) | MockModule(_, _, args) => {
            if let Stage(_, input, _) = &expr.kind {
                nested(input, points);
            }
            for arg in args {
                nested(arg, points);
            }
        }
        Record(_, fields) | Update(_, fields) => {
            if let Update(input, _) = &expr.kind {
                nested(input, points);
            }
            for (_, field) in fields {
                nested(field, points);
            }
        }
        List(items) => {
            for (_, item) in items {
                nested(item, points);
            }
        }
        Mock(target, _) | Called(target, _) => {
            for arg in target.args.iter().flatten() {
                nested(arg, points);
            }
            if let Mock(_, body) = &expr.kind {
                nested(body, points);
            }
        }
        Text(_) | Int(_) | Bool(_) | Name(_) | MockProcess(..) | MockHttp(..) => {}
    }
}
