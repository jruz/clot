use crate::model::{Expr, Module, Outcome, Value, error};
use crate::runtime::Runtime;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::sync::atomic::Ordering;
use std::time::Instant;

mod transport;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("unmocked HTTP request")]
    Unmocked,

    #[error("HTTP status {0}")]
    Status(u16),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("cannot write HTTP download")]
    Download(#[source] std::io::Error),
    #[error("expected UTF-8 HTTP payload")]
    Encoding(#[from] std::string::FromUtf8Error),
    #[error("HTTP transport failed")]
    Transport,
}
use Error::Invalid;

enum Operation<'a> {
    Strict,
    Inspect,
    Download(&'a str),
    Pages(u64),
}
struct Request<'a> {
    verb: &'a str,
    url: &'a str,
    body: &'a str,
    headers: Vec<CString>,
    timeout_ms: u64,
    operation: Operation<'a>,
}
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

pub fn call(
    _module: &Module,
    expr: &Expr,
    name: &str,
    args: Vec<Value>,
    runtime: &mut Runtime,
) -> Outcome {
    if !runtime.testing && !runtime.allowed.contains("*") {
        return Err(error(&expr.span, format!("effect not granted: {name}")).into());
    }
    match parse(name, &args).and_then(|request| execute(request, runtime)) {
        Ok(value) => Ok(value),
        Err(e @ Error::Unmocked) => Err(error(&expr.span, e.to_string()).into()),
        Err(e) => Ok(Value::Err(error(&expr.span, e.to_string()), 1)),
    }
}

fn parse<'a>(name: &str, args: &'a [Value]) -> Result<Request<'a>, Error> {
    use Value::{Int, List, Text};
    let (args, timeout_ms) = match (name, args) {
        ("http_request" | "http_post_response", [.., List(_), Int(ms @ 1..=2147483647)]) => {
            (&args[..args.len() - 1], *ms)
        }
        ("http_request" | "http_post_response", _) => {
            return Err(Invalid("invalid HTTP request arguments"));
        }
        _ => (args, 60000),
    };
    let (args, headers) = match args {
        [args @ .., List(items)] => (args, items.iter().map(header).collect::<Result<_, _>>()?),
        _ => (args, Vec::new()),
    };
    let (verb, url, body, operation) = match (name, args) {
        ("http_get", [Text(url)]) => ("GET", url, "", Operation::Strict),
        ("http_post", [Text(url), Text(body)]) => ("POST", url, body.as_str(), Operation::Strict),
        ("http_post_response", [Text(url), Text(body)]) => {
            ("POST", url, body.as_str(), Operation::Inspect)
        }
        ("http_request", [Text(verb), Text(url), Text(body)]) => {
            if !matches!(verb.as_str(), "GET" | "POST" | "PATCH" | "PUT" | "DELETE") {
                return Err(Invalid("unsupported HTTP method"));
            }
            (verb.as_str(), url, body.as_str(), Operation::Inspect)
        }
        ("http_download", [Text(url), Text(path)]) => ("GET", url, "", Operation::Download(path)),
        ("http_pages", [Text(url), Int(limit @ 1..=100)]) => {
            ("GET", url, "", Operation::Pages(*limit))
        }
        _ => return Err(Invalid("invalid HTTP request arguments")),
    };
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(Invalid("expected HTTP or HTTPS URL"));
    }
    Ok(Request {
        verb,
        url,
        body,
        headers,
        timeout_ms,
        operation,
    })
}

fn header(value: &Value) -> Result<CString, Error> {
    let Value::Record(fields) = value else {
        return Err(Invalid("expected HTTP header"));
    };
    let (Some(Value::Text(name)), Some(Value::Text(value))) =
        (fields.get("name"), fields.get("value"))
    else {
        return Err(Invalid("expected HTTP header"));
    };
    if name.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^`|~".contains(&c))
        || value.contains(['\r', '\n'])
    {
        return Err(Invalid("invalid HTTP header"));
    }
    let line = if value.is_empty() {
        format!("{name};")
    } else {
        format!("{name}: {value}")
    };
    CString::new(line).map_err(|_| Invalid("invalid HTTP header"))
}

fn fetch(request: &Request<'_>, url: &str, runtime: &Runtime) -> Result<Reply, Error> {
    if runtime.testing {
        let key = format!("{} {url}", request.verb);
        let mock = runtime.http.get(&key).ok_or(Error::Unmocked)?;
        return Ok(Reply {
            status: mock.status,
            headers: mock.headers.clone(),
            body: mock.body.as_bytes().to_vec(),
        });
    }

    let timeout = if let Some(deadline) = runtime.deadline {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        remaining.min(request.timeout_ms.into()) as u64
    } else {
        request.timeout_ms
    };
    if timeout == 0 || runtime.cancelled.load(Ordering::Relaxed) {
        return Err(Error::Transport);
    }
    transport::send(request, url, timeout)
}

fn execute(request: Request<'_>, runtime: &Runtime) -> Result<Value, Error> {
    if let Operation::Pages(limit) = request.operation {
        return pages(&request, limit, runtime);
    }
    let reply = fetch(&request, request.url, runtime)?;
    if !matches!(request.operation, Operation::Inspect) && !(200..300).contains(&reply.status) {
        return Err(Error::Status(reply.status));
    }
    if let Operation::Download(path) = request.operation {
        if !runtime.testing {
            std::fs::write(path, &reply.body).map_err(Error::Download)?;
        }
        return Ok(response(reply.status, reply.headers, None));
    }
    Ok(response(
        reply.status,
        reply.headers,
        Some(String::from_utf8(reply.body)?),
    ))
}
fn pages(request: &Request<'_>, limit: u64, runtime: &Runtime) -> Result<Value, Error> {
    let mut pages = Vec::new();
    let mut seen = BTreeSet::new();
    let mut url = request.url.to_owned();
    let mut total = 0;
    for _ in 0..limit {
        if !seen.insert(url.clone()) {
            return Err(Invalid("HTTP pagination cycle"));
        }
        let reply = fetch(request, &url, runtime)?;
        total += reply.body.len();
        if total > 64 * 1024 * 1024 {
            return Err(Invalid("HTTP pages exceed 64 MiB"));
        }
        if !(200..300).contains(&reply.status) {
            return Err(Error::Status(reply.status));
        }
        let body = String::from_utf8(reply.body)?;
        let next = next_page(request.url, &body)?;
        pages.push(response(reply.status, reply.headers, Some(body)));
        let Some(link) = next else {
            return Ok(Value::List(pages));
        };
        url = link;
    }
    Err(Invalid("HTTP page limit exceeded"))
}

fn response(status: u16, headers: Vec<(String, String)>, body: Option<String>) -> Value {
    let headers = headers
        .into_iter()
        .map(|(name, value)| {
            Value::Record(BTreeMap::from([
                ("name".into(), Value::Text(name)),
                ("value".into(), Value::Text(value)),
            ]))
        })
        .collect();
    let mut fields = BTreeMap::from([
        ("status".into(), Value::Text(status.to_string())),
        ("headers".into(), Value::List(headers)),
    ]);
    if let Some(text) = body {
        fields.insert("body".into(), Value::Text(text));
    }
    Value::Record(fields)
}

fn next_page(url: &str, body: &str) -> Result<Option<String>, Error> {
    let Ok(serde_json::Value::Object(page)) = serde_json::from_str(body) else {
        return Err(Invalid("expected JSON object for HTTP pagination"));
    };
    let next = page
        .get("next_page_uri")
        .or_else(|| page.get("next_page_url"))
        .or_else(|| page.get("meta")?.get("next_page_url"));
    let Some(node) = next.filter(|n| !n.is_null()) else {
        return Ok(None);
    };
    let bad = Invalid("expected same-origin HTTP page link");
    let Some(link) = node.as_str() else {
        return Err(bad);
    };
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(bad);
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .ok_or(Invalid("invalid HTTP URL"))?;
    if authority.is_empty()
        || authority
            .bytes()
            .any(|c| c <= 32 || matches!(c, b'@' | b'\\'))
        || link.contains(['\\', '#'])
        || link.starts_with("//")
    {
        return Err(bad);
    }
    let origin = format!("{scheme}://{authority}");
    if link.starts_with('/') {
        return Ok(Some(format!("{origin}{link}")));
    }
    if link.starts_with(&format!("{origin}/")) {
        return Ok(Some(link.to_owned()));
    }
    Err(bad)
}
