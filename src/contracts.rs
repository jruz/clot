use crate::model::*;
use std::collections::{HashMap, HashSet};

pub fn validate(module: &mut Module, allow_missing: bool) -> Checked<()> {
    let matched = match_contracts(&module.functions, allow_missing)?;
    if matched.is_empty() {
        return Ok(());
    }
    let mut headers: HashMap<_, _> = module
        .functions
        .extract_if(.., |f| f.body.is_none() && matched.contains(&f.name.text))
        .map(|header| (header.name.text.clone(), header))
        .collect();
    for function in &mut module.functions {
        if let Some(header) = headers.remove(&function.name.text) {
            function.name = header.name;
            function.params = header.params;
            function.needs = header.needs.or(function.needs.take());
        }
    }
    Ok(())
}

fn match_contracts(functions: &[Function], allow_missing: bool) -> Checked<HashSet<String>> {
    let mut implementations = HashMap::new();
    for function in functions.iter().filter(|f| f.body.is_some()) {
        if implementations
            .insert(&function.name.text, function)
            .is_some()
        {
            return Err(error(&function.name.span, "duplicate or reserved function"));
        }
    }
    let mut declared = HashSet::new();
    let mut matched = HashSet::new();
    for contract in functions.iter().filter(|f| f.body.is_none()) {
        let output = check_contract(contract)?;
        let key = &contract.name.text;
        if !declared.insert(key) {
            return Err(error(&contract.name.span, "duplicate public contract"));
        }
        if let Some(actual) = implementations.get(key) {
            check_implementation(contract, output, actual)?;
            matched.insert(key.clone());
        } else if !allow_missing {
            let name = source_name(contract);
            return Err(error(
                &contract.name.span,
                format!("missing implementation for {name}"),
            ));
        }
    }
    for function in functions {
        if function.name.span.file.ends_with(".impl.clot")
            && (function.public || source_name(function) == "main")
            && !declared.contains(&function.name.text)
        {
            let name = source_name(function);
            return Err(error(
                &function.name.span,
                format!("no public contract for {name}"),
            ));
        }
    }
    Ok(matched)
}

fn source_name(function: &Function) -> &str {
    let name = &function.name.text;
    name.rsplit_once([':', '.'])
        .map_or(name, |(_, local)| local)
}

fn check_contract(function: &Function) -> Checked<&str> {
    let Some(output) = function
        .output
        .as_ref()
        .filter(|_| function.public && !function.name.span.file.ends_with(".impl.clot"))
    else {
        return Err(error(
            &function.name.span,
            "expected function body or typed public contract",
        ));
    };
    if matches!(source_name(function), "print" | "read_line") {
        return Err(error(&function.name.span, "reserved function"));
    }
    Ok(&output.text)
}

fn check_implementation(expected: &Function, output: &str, actual: &Function) -> Checked<()> {
    if !actual.public {
        return Err(error(
            &actual.name.span,
            "expected public function implementation",
        ));
    }
    let name = source_name(expected);
    let incompatible = |span: &Span, reason: &str| {
        error(
            span,
            format!("incompatible implementation of {name}: {reason}"),
        )
    };
    let span = &actual.name.span;
    if actual.output.as_ref().map(|ty| ty.text.as_str()) != Some(output) {
        return Err(incompatible(
            span,
            &format!("expected return type {output}"),
        ));
    }
    if expected.params.len() != actual.params.len() {
        return Err(incompatible(
            span,
            &format!("expected {} parameters", expected.params.len()),
        ));
    }
    for (a, b) in expected.params.iter().zip(&actual.params) {
        if a.name.text != b.name.text
            || a.ty.text != b.ty.text
            || a.flag != b.flag
            || a.short != b.short
            || a.rest != b.rest
        {
            return Err(incompatible(
                &b.name.span,
                &format!("expected parameter {}: {}", a.name.text, a.ty.text),
            ));
        }
    }
    if expected.raw != actual.raw {
        return Err(incompatible(span, "raw must match the public contract"));
    }
    if let (Some(a), Some(b)) = (&expected.needs, &actual.needs)
        && capabilities(a) != capabilities(b)
    {
        return Err(incompatible(span, "needs must match the public contract"));
    }
    Ok(())
}

fn capabilities(needs: &[Token]) -> Vec<&str> {
    let mut names: Vec<_> = needs.iter().map(|token| token.text.as_str()).collect();
    names.sort_unstable();
    names
}
