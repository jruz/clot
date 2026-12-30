use super::{inner, json::number, kind};
use crate::model::{Module, TypeKind, Value};

pub(super) fn json(module: &Module, ty: &str, input: &Value) -> Result<String, String> {
    let mut output = String::new();
    write(&mut output, module, ty, input)?;
    Ok(output)
}

fn quoted(text: &str) -> Result<String, String> {
    serde_json::to_string(text).map_err(|e| e.to_string())
}

fn write(output: &mut String, module: &Module, ty: &str, input: &Value) -> Result<(), String> {
    match input {
        Value::Unit | Value::Err(..) => return Err("expected a JSON value".into()),
        Value::Bool(flag) => output.push_str(if *flag { "true" } else { "false" }),
        Value::Int(i) => output.push_str(&i.to_string()),
        Value::Number(n) if number(n) => output.push_str(n),
        Value::Number(_) => return Err("expected a JSON number".into()),
        Value::Text(s) => output.push_str(&quoted(s)?),
        Value::Variant(tag, None) if tag == "None" => output.push_str("null"),
        Value::Variant(tag, Some(item)) if tag == "Some" => {
            let ty = inner(ty, "Option").ok_or("expected Option type")?;
            write(output, module, ty, item)?;
        }
        Value::Variant(..) => return Err("expected a JSON value".into()),
        Value::List(items) => {
            let ty = inner(ty, "List").ok_or("expected List type")?;
            output.push('[');
            for (i, item) in items.iter().enumerate() {
                if i != 0 {
                    output.push(',')
                }
                write(output, module, ty, item)?;
            }
            output.push(']');
        }
        Value::Record(record) => {
            let Some(TypeKind::Record(fields)) = kind(module, ty) else {
                return Err(format!("expected record: {ty}"));
            };
            output.push('{');
            for (i, (key, ty)) in fields.iter().enumerate() {
                let field = record
                    .get(&key.text)
                    .ok_or_else(|| format!("missing field {}", key.text))?;
                if i != 0 {
                    output.push(',')
                }
                output.push_str(&quoted(&key.text)?);
                output.push(':');
                write(output, module, &ty.text, field)?;
            }
            output.push('}');
        }
    }
    Ok(())
}
