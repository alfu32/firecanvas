//! `mail.send` (D-046): send a message through the SMTP server of one of the
//! user's mail accounts. The first message of a document to a set of
//! recipients asks the user; the password stays in the backend.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};
use serde::Deserialize;
use serde_json::{json, Value};

use super::mail::{Account, Provider};
use super::{require, Grant};
use crate::script::env::HostEnv;

const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RECIPIENTS: usize = 10;
const MAX_TEXT: usize = 500 * 1024;
const MAX_ATTACHED: usize = 10 * 1024 * 1024;
/// Messages allowed per hour: a runaway pipeline must not flood anyone.
pub const PER_HOUR: usize = 20;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Request {
    account: String,
    /// One address, several separated by commas, or a list.
    to: Value,
    subject: String,
    text: String,
    attachments: Vec<Attached>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Attached {
    name: String,
    /// The content type, e.g. `text/calendar`.
    r#type: String,
    content: String,
    /// The content as bytes, for files that are not text.
    base64: String,
}

impl Attached {
    fn bytes(&self) -> Result<Vec<u8>, String> {
        if self.base64.is_empty() {
            return Ok(self.content.clone().into_bytes());
        }
        use base64::{engine::general_purpose::STANDARD, Engine};
        STANDARD.decode(&self.base64).map_err(|e| format!("attachment '{}' is not base64: {e}", self.name))
    }
}

fn recipients(to: &Value) -> Result<Vec<Mailbox>, String> {
    let listed: Vec<&str> = match to {
        Value::String(s) => s.split([',', ';', '\n']).collect(),
        Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for address in listed.into_iter().map(str::trim).filter(|a| !a.is_empty()) {
        let mailbox: Mailbox = address.parse().map_err(|e| format!("'{address}' is not an address: {e}"))?;
        out.push(mailbox);
    }
    match out.len() {
        0 => Err("say who the message is for".into()),
        n if n > MAX_RECIPIENTS => Err(format!("a message goes to at most {MAX_RECIPIENTS} addresses")),
        _ => Ok(out),
    }
}

fn compose(from: Mailbox, to: &[Mailbox], request: &Request) -> Result<Message, String> {
    if request.subject.len() > 200 || request.subject.contains(['\r', '\n']) {
        return Err("the subject is one line of at most 200 characters".into());
    }
    if request.text.len() > MAX_TEXT {
        return Err("the message is longer than 500 KB".into());
    }
    // base64 is about a third larger than what it holds
    if request.attachments.iter().map(|a| a.content.len() + a.base64.len() / 4 * 3).sum::<usize>() > MAX_ATTACHED || request.attachments.len() > 5 {
        return Err("at most five attachments of 10 MB together".into());
    }
    let mut builder = Message::builder().from(from).subject(request.subject.clone());
    for mailbox in to {
        builder = builder.to(mailbox.clone());
    }
    let body = SinglePart::plain(request.text.clone());
    let message = if request.attachments.is_empty() {
        builder.singlepart(body)
    } else {
        let mut parts = MultiPart::mixed().singlepart(body);
        for a in &request.attachments {
            if a.name.is_empty() || a.name.contains(['/', '\\', '\r', '\n', '"']) {
                return Err("an attachment needs a plain file name".into());
            }
            let kind = ContentType::parse(if a.r#type.is_empty() { "text/plain; charset=utf-8" } else { &a.r#type })
                .map_err(|_| format!("'{}' is not a content type", a.r#type))?;
            parts = parts.singlepart(Attachment::new(a.name.clone()).body(a.bytes()?, kind));
        }
        builder.multipart(parts)
    };
    message.map_err(|e| format!("cannot write the message: {e}"))
}

fn transport(account: &Account) -> Result<SmtpTransport, String> {
    let (host, port) = account.smtp();
    // without encryption only to a server on this computer
    let builder = if matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1") && !matches!(port, 465 | 587) {
        SmtpTransport::builder_dangerous(host.clone())
    } else if port == 465 {
        SmtpTransport::relay(&host).map_err(|e| format!("cannot reach {host}: {e}"))?
    } else {
        // any other port must switch to TLS before signing in
        SmtpTransport::starttls_relay(&host).map_err(|e| format!("cannot reach {host}: {e}"))?
    };
    Ok(builder
        .port(port)
        .timeout(Some(TIMEOUT))
        .credentials(Credentials::new(account.user.clone(), account.password.clone()))
        .build())
}

/// When messages left, for the hourly limit.
#[derive(Debug, Default)]
pub struct Sent(Mutex<VecDeque<Instant>>);

impl Sent {
    pub fn count(&self) -> Result<(), String> {
        let mut recent = self.0.lock().expect("mail rate mutex poisoned");
        let now = Instant::now();
        while recent.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(3600)) {
            recent.pop_front();
        }
        if recent.len() >= PER_HOUR {
            return Err(format!("more than {PER_HOUR} messages in an hour: wait a while"));
        }
        recent.push_back(now);
        Ok(())
    }
}

pub fn send(env: &dyn HostEnv, params: &Value) -> Result<Value, String> {
    let request: Request = serde_json::from_value(params.clone()).map_err(|e| format!("invalid message: {e}"))?;
    let mut found: Result<Account, String> = Err("no application state".into());
    env.with_app_state(&mut |state| {
        found = state.mail.lock().expect("mail mutex poisoned").find(request.account.trim());
    });
    let account = found?;
    let to = recipients(&request.to)?;
    let from: Mailbox = account
        .sender()
        .parse()
        .map_err(|_| format!("the account '{}' needs a sender address (Objects ▸ Mail accounts)", account.name))?;
    let message = compose(from, &to, &request)?;
    let mut addresses: Vec<String> = to.iter().map(|m| m.email.to_string().to_lowercase()).collect();
    addresses.sort();
    addresses.dedup();
    let list = addresses.join(", ");
    let (host, port) = account.smtp();
    let server = match account.provider {
        Provider::Imap => format!("{}@{host}:{port}", account.user),
        _ => format!("{}@{}", account.user, account.host),
    };
    require(
        env,
        Grant::Send { account: account.name.clone(), server, to: list.clone() },
        format!("send e-mail from '{}' ({}) to {list}", account.name, account.sender()),
    )?;
    let mut allowed = Ok(());
    env.with_app_state(&mut |state| allowed = state.sent.count());
    allowed?;
    if account.provider == Provider::Imap {
        transport(&account)?.send(&message).map_err(|e| format!("sending through {host} failed: {e}"))?;
    } else {
        let token = super::mail::access(env, &account)?;
        let api = super::oauth::endpoints(&account).api;
        let attachments = request
            .attachments
            .iter()
            .map(|a| Ok((a.name.as_str(), if a.r#type.is_empty() { "text/plain; charset=utf-8" } else { a.r#type.as_str() }, a.bytes()?)))
            .collect::<Result<Vec<_>, String>>()?;
        let outgoing = super::cloud_mail::Outgoing { to: &addresses, subject: &request.subject, text: &request.text, attachments, mime: message.formatted() };
        super::cloud_mail::send(&account, &api, &token, &outgoing)?;
    }
    Ok(json!({ "to": addresses }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_limits() {
        let to = recipients(&json!("Ana <ana@example.com>, ben@example.com;")).unwrap();
        assert_eq!(to.len(), 2);
        assert!(recipients(&json!("")).unwrap_err().contains("who"));
        assert!(recipients(&json!("nobody")).unwrap_err().contains("not an address"));
        assert!(recipients(&json!(vec!["a@b.example"; 11])).is_err());
        let from: Mailbox = "me@example.com".parse().unwrap();
        let mut request = Request { subject: "a\r\nBcc: x@y.example".into(), ..Default::default() };
        assert!(compose(from.clone(), &to, &request).is_err(), "no headers through the subject");
        request.subject = "Menu".into();
        request.attachments = vec![Attached { name: "../x".into(), ..Default::default() }];
        assert!(compose(from.clone(), &to, &request).is_err());
        request.attachments = vec![Attached { name: "menu.ics".into(), r#type: "text/calendar; charset=utf-8".into(), content: "BEGIN:VCALENDAR".into(), ..Default::default() }];
        let written = String::from_utf8(compose(from, &to, &request).unwrap().formatted()).unwrap();
        assert!(written.contains("filename=\"menu.ics\"") && written.contains("text/calendar"), "{written}");
    }

    #[test]
    fn an_hour_holds_only_so_many_messages() {
        let sent = Sent::default();
        for _ in 0..PER_HOUR {
            sent.count().unwrap();
        }
        assert!(sent.count().is_err());
    }
}
