//! `http.fetch`: one grant per `host:port`, checked again on every redirect.

use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Map, Value};
use url::Url;

use super::{require, text, Grant};
use crate::script::env::HostEnv;

const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_BODY: u64 = 10 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

/// The grant a URL needs.
fn host_of(url: &Url) -> Result<String, String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("only http and https URLs can be fetched, not '{}'", url.scheme()));
    }
    let host = url.host_str().ok_or("the URL has no host")?;
    let port = url.port_or_known_default().ok_or("the URL has no port")?;
    Ok(format!("{host}:{port}"))
}

pub fn fetch(env: &dyn HostEnv, params: &Value) -> Result<Value, String> {
    let init = params.get("init").cloned().unwrap_or_else(|| json!({}));
    let mut url = Url::parse(text(params, "url")?).map_err(|e| format!("invalid URL: {e}"))?;
    let mut method = init.get("method").and_then(Value::as_str).unwrap_or("GET").to_uppercase();
    let mut body = init.get("body").and_then(Value::as_str).map(str::to_string);
    let headers = init.get("headers").and_then(Value::as_object).cloned().unwrap_or_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .build()
        .into();

    let first_host = host_of(&url)?;
    for _ in 0..=MAX_REDIRECTS {
        let host = host_of(&url)?;
        require(env, Grant::Net { host: host.clone() }, format!("network access to {host}"))?;
        let mut request = ureq::http::Request::builder().method(method.as_str()).uri(url.as_str());
        for (name, value) in &headers {
            // credentials stay with the host they were written for
            let sensitive = ["authorization", "cookie"].contains(&name.to_lowercase().as_str());
            if sensitive && host != first_host {
                continue;
            }
            if let Some(value) = value.as_str() {
                request = request.header(name, value);
            }
        }
        let sent = match &body {
            Some(b) => agent.run(request.body(b.clone()).map_err(|e| e.to_string())?),
            None => agent.run(request.body(()).map_err(|e| e.to_string())?),
        };
        let mut response = sent.map_err(|e| format!("request to {host} failed: {e}"))?;
        let status = response.status();
        if status.is_redirection() {
            if let Some(to) = response.headers().get("location").and_then(|l| l.to_str().ok()) {
                url = url.join(to).map_err(|e| format!("invalid redirect: {e}"))?;
                if matches!(status.as_u16(), 301..=303) {
                    method = "GET".into();
                    body = None;
                }
                continue;
            }
        }
        let mut out = Map::new();
        for (name, value) in response.headers() {
            if let Ok(value) = value.to_str() {
                out.insert(name.to_string(), json!(value));
            }
        }
        let unreadable = |e: ureq::Error| format!("reading the response from {host} failed: {e}");
        let reader = response.body_mut().with_config().limit(MAX_BODY);
        // binary bodies (spreadsheets, images) are asked for as base64
        let content = if init.get("encoding").and_then(Value::as_str) == Some("base64") {
            STANDARD.encode(reader.read_to_vec().map_err(unreadable)?)
        } else {
            reader.lossy_utf8(true).read_to_string().map_err(unreadable)?
        };
        return Ok(json!({
            "status": status.as_u16(),
            "statusText": status.canonical_reason().unwrap_or(""),
            "headers": out,
            "body": content,
        }));
    }
    Err(format!("more than {MAX_REDIRECTS} redirects"))
}
