use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub(super) enum Node {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Object(BTreeMap<String, Node>),
    Array(Vec<Node>),
}

pub(super) fn number(text: &str) -> bool {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?$")
            .expect("JSON number grammar")
    });
    NUMBER.is_match(text)
}

pub(super) fn parse(mut input: &str) -> Option<Node> {
    let node = value(&mut input, 0)?;
    whitespace(&mut input);
    input.is_empty().then_some(node)
}

fn whitespace(input: &mut &str) {
    *input = input.trim_start_matches([' ', '\t', '\n', '\r']);
}

fn take(input: &mut &str, ch: char) -> bool {
    whitespace(input);
    let Some(rest) = input.strip_prefix(ch) else {
        return false;
    };
    *input = rest;
    true
}

fn string(input: &mut &str) -> Option<String> {
    let mut stream = serde_json::Deserializer::from_str(input).into_iter::<String>();
    let text = stream.next()?.ok()?;
    *input = &input[stream.byte_offset()..];
    Some(text)
}

fn value(input: &mut &str, depth: usize) -> Option<Node> {
    if depth > 128 {
        return None;
    }
    whitespace(input);
    match input.as_bytes().first()? {
        b'"' => string(input).map(Node::String),
        b'{' => object(input, depth + 1),
        b'[' => array(input, depth + 1),
        _ => {
            let end = input
                .find([',', ']', '}', ' ', '\t', '\r', '\n'])
                .unwrap_or(input.len());
            let token = &input[..end];
            *input = &input[end..];
            match token {
                "true" => Some(Node::Bool(true)),
                "false" => Some(Node::Bool(false)),
                "null" => Some(Node::Null),
                n if number(n) => Some(Node::Number(n.to_owned())),
                _ => None,
            }
        }
    }
}

fn object(input: &mut &str, depth: usize) -> Option<Node> {
    *input = &input[1..];
    let mut fields = BTreeMap::new();
    if !take(input, '}') {
        loop {
            let key = string(input)?;
            if !take(input, ':') {
                return None;
            }
            let child = value(input, depth)?;
            fields.entry(key).or_insert(child);
            if take(input, '}') {
                break;
            }
            if !take(input, ',') {
                return None;
            }
        }
    }
    Some(Node::Object(fields))
}

fn array(input: &mut &str, depth: usize) -> Option<Node> {
    *input = &input[1..];
    let mut items = Vec::new();
    if !take(input, ']') {
        loop {
            items.push(value(input, depth)?);
            if take(input, ']') {
                break;
            }
            if !take(input, ',') {
                return None;
            }
        }
    }
    Some(Node::Array(items))
}
