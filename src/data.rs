mod decode;
mod encode;
mod flat;
mod json;
mod pattern;
mod text;

use crate::model::{Expr, Kind, Module, Outcome, Token, TypeKind, Value, error};

pub fn stage(module: &Module, expr: &Expr, name: &str, input: Value, args: Vec<Value>) -> Outcome {
    let Kind::Stage(token, source, _) = &expr.kind else {
        return Err(error(&expr.span, "expected pipeline input").into());
    };
    let span = &token.span;
    if name == "to json" {
        return encode::json(module, &source.ty, &input)
            .map(Value::Text)
            .map_err(|message| error(span, message).into());
    }
    if let Some(format) = name.strip_prefix("from ") {
        let Value::Text(source) = input else {
            return Err(error(span, "expected text").into());
        };
        let ty = inner(&expr.ty, "Result")
            .ok_or_else(|| error(span, format!("{name} needs a declared result type")))?;
        return Ok(result(span, decode::input(module, format, &source, ty)));
    }
    Ok(text::apply(name, input, &args, span)?)
}
fn result(span: &crate::model::Span, result: Decoded) -> Value {
    match result {
        Ok(value) => value,
        Err(message) => Value::Err(error(span, message), 1),
    }
}

fn inner<'a>(ty: &'a str, wrapper: &str) -> Option<&'a str> {
    ty.strip_prefix(wrapper)?
        .strip_prefix('<')?
        .strip_suffix('>')
}

fn kind<'a>(module: &'a Module, ty: &str) -> Option<&'a TypeKind> {
    module
        .types
        .iter()
        .find(|decl| decl.name.text == ty)
        .map(|decl| &decl.kind)
}

type Fields = [(Token, Token)];
type Decoded = Result<Value, String>;
