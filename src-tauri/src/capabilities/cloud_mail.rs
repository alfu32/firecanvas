//! Mail of signed-in accounts (D-047): Gmail's interface and Microsoft Graph.

use std::time::Duration;

use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use serde_json::{json, Value};

use super::mail::{describe, Account, Filter, Provider, MAX_MESSAGES, MAX_TEXT};

const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_ANSWER: u64 = 12 * 1024 * 1024;

fn agent() -> ureq::Agent {
    // the token goes to the provider only: redirects are not followed
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .build()
        .into()
}

fn finish(mut response: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string()
        .map_err(|e| format!("cannot read the answer: {e}"))?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let detail = body["error"]["message"].as_str().unwrap_or("no details");
        return Err(format!("the provider answered {status}: {}", detail.chars().take(300).collect::<String>()));
    }
    Ok(body)
}

fn get(url: url::Url, token: &str) -> Result<Value, String> {
    let response = agent()
        .get(url.as_str())
        .header("authorization", &format!("Bearer {token}"))
        .header("prefer", "outlook.body-content-type=\"text\"")
        .call()
        .map_err(|e| format!("cannot reach the provider: {e}"))?;
    finish(response)
}

fn post(url: &str, token: &str, body: &Value) -> Result<(), String> {
    let response = agent()
        .post(url)
        .header("authorization", &format!("Bearer {token}"))
        .header("content-type", "application/json")
        .send(body.to_string())
        .map_err(|e| format!("cannot reach the provider: {e}"))?;
    finish(response).map(drop)
}

fn address(base: &str, path: &[&str], query: &[(&str, String)]) -> Result<url::Url, String> {
    let mut url = url::Url::parse(base).map_err(|e| format!("invalid address: {e}"))?;
    url.path_segments_mut().map_err(|()| "invalid address")?.pop_if_empty().extend(path);
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(url)
}

/// The signed-in user's address.
pub fn who(account: &Account, api: &str, token: &str) -> Result<String, String> {
    let found = if account.provider == Provider::Microsoft {
        let me = get(address(api, &["v1.0", "me"], &[])?, token)?;
        me["mail"].as_str().or_else(|| me["userPrincipalName"].as_str()).map(str::to_string)
    } else {
        let me = get(address(api, &["gmail", "v1", "users", "me", "profile"], &[])?, token)?;
        me["emailAddress"].as_str().map(str::to_string)
    };
    found.ok_or_else(|| "the provider did not say who signed in".into())
}

/// A search term kept to words: no quotes that would end it early.
fn plain(term: &str) -> String {
    term.chars().filter(|c| !matches!(c, '"' | '\\' | '\r' | '\n')).collect::<String>().trim().to_string()
}

fn gmail_query(filter: &Filter) -> String {
    let mut terms = Vec::new();
    for (operator, value) in [("from:", &filter.from), ("subject:", &filter.subject), ("", &filter.contains)] {
        let value = plain(value);
        if !value.is_empty() {
            terms.push(format!("{operator}\"{value}\""));
        }
    }
    if filter.unread {
        terms.push("is:unread".into());
    }
    if filter.days > 0 {
        terms.push(format!("newer_than:{}d", filter.days));
    }
    terms.join(" ")
}

fn limit(filter: &Filter) -> u64 {
    match filter.limit {
        0 => 10,
        n => n.min(MAX_MESSAGES),
    }
}

fn gmail(api: &str, token: &str, filter: &Filter) -> Result<Vec<Value>, String> {
    let folder = match filter.folder.trim() {
        "" => "INBOX".to_string(),
        f if f.eq_ignore_ascii_case("inbox") => "INBOX".to_string(),
        f => plain(f),
    };
    let mut terms = gmail_query(filter);
    let mut query = vec![("maxResults", limit(filter).to_string())];
    if folder == "INBOX" {
        query.push(("labelIds", folder));
    } else {
        terms = format!("label:\"{folder}\" {terms}").trim().to_string();
    }
    if !terms.is_empty() {
        query.push(("q", terms));
    }
    let found = get(address(api, &["gmail", "v1", "users", "me", "messages"], &query)?, token)?;
    let mut out = Vec::new();
    for id in found["messages"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()) {
        let url = address(api, &["gmail", "v1", "users", "me", "messages", id], &[("format", "raw".into())])?;
        let message = get(url, token)?;
        let raw = message["raw"].as_str().unwrap_or("");
        let bytes = URL_SAFE_NO_PAD
            .decode(raw.trim_end_matches('='))
            .map_err(|_| "a message arrived unreadable".to_string())?;
        let unread = message["labelIds"].as_array().is_some_and(|l| l.iter().any(|v| v == "UNREAD"));
        let mut described = describe(0, unread, &bytes);
        described["uid"] = json!(id);
        out.push(described);
    }
    Ok(out)
}

/// `yyyy-mm-dd` of a day counted from 1970.
fn iso_day(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn graph(api: &str, token: &str, filter: &Filter, today: i64) -> Result<Vec<Value>, String> {
    let folder = match filter.folder.trim() {
        "" => "inbox".to_string(),
        f => f.to_ascii_lowercase().replace(' ', ""),
    };
    let terms: Vec<String> = [("from:", &filter.from), ("subject:", &filter.subject), ("", &filter.contains)]
        .into_iter()
        .map(|(property, value)| (property, plain(value)))
        .filter(|(_, v)| !v.is_empty())
        .map(|(property, v)| format!("\"{property}{v}\""))
        .collect();
    let since = (filter.days > 0).then(|| iso_day(today - filter.days as i64));
    let searching = !terms.is_empty();
    // a search cannot be combined with a filter: the rest is checked here
    let wanted = if searching { MAX_MESSAGES } else { limit(filter) };
    let mut query = vec![
        ("$top", wanted.to_string()),
        ("$select", "id,subject,from,toRecipients,receivedDateTime,isRead,body".to_string()),
    ];
    if searching {
        query.push(("$search", terms.join(" AND ")));
    } else {
        // the property that orders must lead the filter
        let from = since.clone().unwrap_or_else(|| "1970-01-01".into());
        let mut condition = format!("receivedDateTime ge {from}T00:00:00Z");
        if filter.unread {
            condition.push_str(" and isRead eq false");
        }
        query.push(("$filter", condition));
        query.push(("$orderby", "receivedDateTime desc".into()));
    }
    let found = get(address(api, &["v1.0", "me", "mailFolders", &folder, "messages"], &query)?, token)?;
    let person = |v: &Value| {
        let (name, address) = (v["emailAddress"]["name"].as_str().unwrap_or(""), v["emailAddress"]["address"].as_str().unwrap_or(""));
        if name.is_empty() || name == address { address.to_string() } else { format!("{name} <{address}>") }
    };
    Ok(found["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| !filter.unread || m["isRead"] == false)
        .filter(|m| since.as_ref().is_none_or(|d| m["receivedDateTime"].as_str().is_some_and(|r| r >= d.as_str())))
        .take(limit(filter) as usize)
        .map(|m| {
            let text: String = m["body"]["content"].as_str().unwrap_or("").trim().chars().take(MAX_TEXT).collect();
            json!({
                "uid": m["id"],
                "from": person(&m["from"]),
                "to": m["toRecipients"].as_array().into_iter().flatten().map(person).collect::<Vec<_>>().join(", "),
                "subject": m["subject"].as_str().unwrap_or(""),
                "date": m["receivedDateTime"],
                "unread": m["isRead"] == false,
                "text": text,
            })
        })
        .collect())
}

pub fn search(account: &Account, api: &str, token: &str, filter: &Filter, today: i64) -> Result<Vec<Value>, String> {
    match account.provider {
        Provider::Microsoft => graph(api, token, filter, today),
        _ => gmail(api, token, filter),
    }
}

/// A message to hand to a provider.
pub struct Outgoing<'a> {
    pub to: &'a [String],
    pub subject: &'a str,
    pub text: &'a str,
    /// Name, content type, content.
    pub attachments: Vec<(&'a str, &'a str, Vec<u8>)>,
    /// The whole message as MIME, for Gmail.
    pub mime: Vec<u8>,
}

pub fn send(account: &Account, api: &str, token: &str, message: &Outgoing) -> Result<(), String> {
    if account.provider == Provider::Microsoft {
        if message.attachments.iter().map(|a| a.2.len()).sum::<usize>() > 3 * 1024 * 1024 {
            return Err("Microsoft accepts at most 3 MB of attachments this way".into());
        }
        let body = json!({ "message": {
            "subject": message.subject,
            "body": { "contentType": "Text", "content": message.text },
            "toRecipients": message.to.iter().map(|a| json!({ "emailAddress": { "address": a } })).collect::<Vec<_>>(),
            "attachments": message.attachments.iter().map(|(name, kind, content)| json!({
                "@odata.type": "#microsoft.graph.fileAttachment",
                "name": name,
                "contentType": kind,
                "contentBytes": STANDARD.encode(content),
            })).collect::<Vec<_>>(),
        } });
        post(address(api, &["v1.0", "me", "sendMail"], &[])?.as_str(), token, &body)
    } else {
        let body = json!({ "raw": URL_SAFE.encode(&message.mime) });
        post(address(api, &["gmail", "v1", "users", "me", "messages", "send"], &[])?.as_str(), token, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_become_each_providers_search() {
        let filter = Filter { from: "ana\" OR is:starred".into(), subject: "Menu".into(), unread: true, days: 7, ..Default::default() };
        assert_eq!(gmail_query(&filter), "from:\"ana OR is:starred\" subject:\"Menu\" is:unread newer_than:7d");
        assert_eq!(iso_day(0), "1970-01-01");
        assert_eq!(iso_day(20_787), "2026-11-30");
        assert_eq!(address("https://x.example", &["v1.0", "me", "mailFolders", "a/b"], &[]).unwrap().path(), "/v1.0/me/mailFolders/a%2Fb");
    }
}
