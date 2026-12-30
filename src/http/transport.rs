use super::{Error, Reply, Request};
use std::time::Duration;
use ureq::Agent;

pub(super) fn send(request: &Request<'_>, url: &str, timeout_ms: u64) -> Result<Reply, Error> {
    let config = Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_response_header_size(256 * 1024)
        .timeout_global(Some(Duration::from_millis(timeout_ms)))
        .build();
    let agent = Agent::new_with_config(config);
    let mut builder = ureq::http::Request::builder().method(request.verb).uri(url);
    for &(name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    let mut response = if request.verb == "GET" && request.body.is_empty() {
        agent.run(builder.body(()).map_err(|_| Error::Transport)?)
    } else {
        if !request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        {
            builder = builder.header("content-type", "application/x-www-form-urlencoded");
        }
        agent.run(
            builder
                .body(request.body.as_bytes())
                .map_err(|_| Error::Transport)?,
        )
    }
    .map_err(|_| Error::Transport)?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            let value = std::str::from_utf8(value.as_bytes())
                .map_err(|_| Error::Invalid("invalid HTTP metadata encoding"))?;
            Ok((name.to_string(), value.to_owned()))
        })
        .collect::<Result<_, Error>>()?;
    let body = response
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| Error::Transport)?;
    Ok(Reply {
        status,
        headers,
        body,
    })
}
