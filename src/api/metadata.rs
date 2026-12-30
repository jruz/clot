use super::{Entry, Source};
use crate::model::*;
use serde_json::{Value, json};

pub(super) struct Argument {
    pub name: String,
    ty: String,
    flag: Option<String>,
    short: Option<String>,
    required: bool,
    repeatable: bool,
    rest: bool,
    pub choices: Vec<String>,
    pub description: String,
}

pub(super) fn json_argument(arg: &Argument) -> Value {
    json!({
        "name": arg.name,
        "ty": arg.ty,
        "flag": arg.flag.as_deref().unwrap_or(""),
        "short": arg.short.as_deref().unwrap_or(""),
        "required": arg.required,
        "repeatable": arg.repeatable,
        "rest": arg.rest,
        "choices": arg.choices,
        "description": arg.description,
    })
}

fn local(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, name)| name)
}

fn kind<'a>(module: &'a Module, ty: &str) -> Option<&'a TypeKind> {
    module
        .types
        .iter()
        .find(|t| t.name.text == ty)
        .map(|t| &t.kind)
}

fn api_type(module: &Module, ty: &str) -> String {
    if let Some((outer, inner)) = ty.strip_suffix('>').and_then(|ty| ty.split_once('<')) {
        return format!("{outer}<{}>", api_type(module, inner));
    }
    if ty.starts_with("record@")
        && let Some(TypeKind::Record(fields)) = kind(module, ty)
    {
        let mut parts: Vec<_> = fields
            .iter()
            .map(|(name, field)| format!("{}: {}", name.text, api_type(module, &field.text)))
            .collect();
        parts.sort();
        return format!("{{ {} }}", parts.join(", "));
    }
    local(ty).into()
}

fn description(prefix: &str) -> String {
    let mut lines: Vec<_> = prefix
        .rsplit('\n')
        .skip(1)
        .map_while(|line| line.trim().strip_prefix("///").map(str::trim))
        .collect();
    lines.reverse();
    lines.join("\n")
}

fn comment(source: &str) -> Option<&str> {
    let (tail, comment) = source.lines().next()?.split_once("//")?;
    if tail.contains('{')
        || tail
            .split_once(',')
            .is_some_and(|(_, rest)| !rest.trim().is_empty())
    {
        return None;
    }
    Some(comment.trim())
}

fn argument(source: &Source, param: &Parameter) -> Argument {
    let ty = param.ty.text.as_str();
    let repeatable = ty.starts_with("List<");
    let optional = ty.starts_with("Option<");
    let base = ty
        .strip_prefix("List<")
        .or_else(|| ty.strip_prefix("Option<"))
        .and_then(|inner| inner.strip_suffix('>'))
        .unwrap_or(ty);
    let mut choices = Vec::new();
    if let Some(TypeKind::Enum(variants)) = kind(&source.module, base) {
        choices.extend(
            variants
                .iter()
                .filter(|(_, payload)| payload.is_none())
                .map(|(tag, _)| local(&tag.text).to_owned()),
        );
        choices.sort();
    }
    Argument {
        name: param.name.text.clone(),
        ty: local(base).into(),
        flag: param.flag.clone(),
        short: param.short.clone(),
        required: !(optional || repeatable || param.flag.is_some() && ty == "Bool"),
        repeatable,
        rest: param.rest,
        choices,
        description: comment(&source.text[param.name.span.start..])
            .unwrap_or("")
            .into(),
    }
}

fn signature(f: &Function, types: &[String], result: &str) -> String {
    let params: Vec<_> = f
        .params
        .iter()
        .zip(types)
        .map(|(param, ty)| {
            let mut label = param.flag.as_ref().unwrap_or(&param.name.text).clone();
            if param.rest {
                label.insert_str(0, "...");
            }
            if let Some(short) = &param.short {
                label.push_str(&format!(" ({short})"));
            }
            format!("{label}: {ty}")
        })
        .collect();
    let mut text = format!("{}({})", f.name.text, params.join(", "));
    if f.raw {
        text.push_str(" raw");
    }
    if !result.is_empty() {
        text.push_str(" -> ");
        text.push_str(result);
    }
    text
}

pub(super) fn entry(source: &Source, f: &Function, query: &str) -> Option<Entry> {
    let prefix = &source.text[..f.name.span.start];
    let description = description(prefix);
    let mut types: Vec<_> = f
        .params
        .iter()
        .map(|p| api_type(&source.module, &p.ty.text))
        .collect();
    let result = api_type(&source.module, &f.result);
    let signature = signature(f, &types, &result);
    if !signature.contains(query) && !description.contains(query) {
        types.push(result.clone());
        if !types.join(" -> ").contains(query) {
            return None;
        }
    }
    let line = prefix.matches('\n').count() + 1;
    let column = prefix.chars().rev().take_while(|&ch| ch != '\n').count() + 1;
    Some(Entry {
        name: f.name.text.clone(),
        signature,
        result,
        description,
        arguments: f.params.iter().map(|p| argument(source, p)).collect(),
        location: format!("{}:{line}:{column}", source.path),
    })
}
