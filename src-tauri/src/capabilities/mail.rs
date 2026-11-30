//! `mail.search` (D-038): read messages of one IMAP folder that match filters.
//! Read only — the folder is opened with EXAMINE and bodies are peeked, so
//! nothing is marked as read, moved or deleted. Passwords stay in the backend,
//! like AI keys.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{ai::write_private, require, Grant};
use crate::script::env::HostEnv;

const TIMEOUT: Duration = Duration::from_secs(30);
/// Messages one search returns at most.
pub const MAX_MESSAGES: u64 = 50;
/// Bytes of one message that are fetched, and characters of its text kept.
const MAX_FETCH: usize = 256 * 1024;
pub(super) const MAX_TEXT: usize = 4000;

/// How an account is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    /// IMAP and SMTP with a password.
    #[default]
    Imap,
    /// Gmail, signed in with Google.
    Google,
    /// Exchange Online or Outlook, signed in with Microsoft.
    Microsoft,
}

/// A mail account as stored on this computer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub password: String,
    /// The sending server; empty and 0: told from the IMAP server.
    #[serde(default)]
    pub smtp_host: String,
    #[serde(default)]
    pub smtp_port: u16,
    /// The sender address; empty: the user name.
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub provider: Provider,
    /// The user's own app registration (signed-in accounts).
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    /// Microsoft only: the directory; empty: any account.
    #[serde(default)]
    pub tenant: String,
    /// What signing in gave; empty until then.
    #[serde(default)]
    pub refresh_token: String,
    /// Tests stand in for the provider here; never stored.
    #[serde(skip)]
    pub service: Option<String>,
}

impl Account {
    /// Where messages are sent: `imap.x` goes with `smtp.x`, over TLS (465).
    pub fn smtp(&self) -> (String, u16) {
        let host = match (self.smtp_host.as_str(), self.host.strip_prefix("imap.")) {
            ("", Some(domain)) => format!("smtp.{domain}"),
            ("", None) => self.host.clone(),
            (set, _) => set.to_string(),
        };
        (host, if self.smtp_port == 0 { 465 } else { self.smtp_port })
    }

    pub fn sender(&self) -> &str {
        if self.address.is_empty() { &self.user } else { &self.address }
    }
}

/// What the interface may know: never the password.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub has_password: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub address: String,
    pub provider: Provider,
    pub client_id: String,
    pub tenant: String,
    pub signed_in: bool,
    /// A sign-in waiting for the browser, or why the last one failed.
    pub signing_in: bool,
    pub problem: String,
}

#[derive(Debug, Default)]
pub struct Accounts {
    /// `None` = this run only (tests).
    pub store: Option<PathBuf>,
    memory: Vec<Account>,
    /// Sign-ins under way or failed: account name → problem (`None`: waiting).
    pub attempts: std::collections::HashMap<String, Option<String>>,
    /// Access tokens still good.
    pub tokens: Arc<super::oauth::Cache>,
}

impl Accounts {
    fn all(&self) -> Vec<Account> {
        match &self.store {
            Some(path) => std::fs::read_to_string(path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default(),
            None => self.memory.clone(),
        }
    }

    pub fn list(&self) -> Vec<AccountView> {
        self.all()
            .into_iter()
            .map(|a| AccountView {
                has_password: !a.password.is_empty(),
                host: a.host,
                port: a.port,
                user: a.user,
                smtp_host: a.smtp_host,
                smtp_port: a.smtp_port,
                provider: a.provider,
                client_id: a.client_id,
                tenant: a.tenant,
                signed_in: !a.refresh_token.is_empty(),
                signing_in: self.attempts.get(&a.name) == Some(&None),
                problem: self.attempts.get(&a.name).cloned().flatten().unwrap_or_default(),
                address: a.address,
                name: a.name,
            })
            .collect()
    }

    /// Add or replace an account. Without a new password the stored one is
    /// kept, unless the server or user changed.
    pub fn save(&mut self, name: &str, host: &str, port: Option<u16>, user: &str, password: Option<&str>) -> Result<(), String> {
        let (name, host, user) = (name.trim(), host.trim(), user.trim());
        if name.is_empty() || host.is_empty() || user.is_empty() {
            return Err("an account needs a name, a server and a user".into());
        }
        if host.contains(['/', ' ', '\r', '\n']) {
            return Err("the server is a host name, such as imap.example.com".into());
        }
        let port = port.unwrap_or(993);
        let mut all = self.all();
        let old = all.iter().position(|a| a.name == name).map(|i| all.remove(i));
        // saving the reading side leaves the sending settings as they are
        let (smtp_host, smtp_port, address) = old
            .as_ref()
            .map_or_else(Default::default, |o| (o.smtp_host.clone(), o.smtp_port, o.address.clone()));
        let password = match password.filter(|p| !p.is_empty()) {
            Some(new) => new.to_string(),
            None => match old {
                Some(old) if old.host == host && old.port == port && old.user == user => old.password,
                Some(_) => return Err("enter the password again: the server or user changed".into()),
                None => return Err("enter the password".into()),
            },
        };
        all.push(Account { name: name.into(), host: host.into(), port, user: user.into(), password, smtp_host, smtp_port, address, ..Default::default() });
        all.sort_by(|a, b| a.name.cmp(&b.name));
        self.write(all)
    }

    /// Set how an account sends. A changed server needs the password again,
    /// which `save` has just asked for or kept for the same one.
    pub fn set_sending(&mut self, name: &str, host: &str, port: Option<u16>, address: &str, password_given: bool) -> Result<(), String> {
        let host = host.trim();
        if host.contains(['/', ' ', '\r', '\n']) {
            return Err("the sending server is a host name, such as smtp.example.com".into());
        }
        let mut all = self.all();
        let account = all.iter_mut().find(|a| a.name == name.trim()).ok_or("no such mail account")?;
        let port = port.unwrap_or(account.smtp_port);
        // the password must not follow a new server without being typed again
        let before = account.smtp();
        account.smtp_host = host.to_string();
        account.smtp_port = port;
        if !password_given && !account.password.is_empty() && account.smtp() != before && !host.is_empty() {
            return Err("enter the password again: the sending server changed".into());
        }
        account.address = address.trim().to_string();
        self.write(all)
    }

    /// Add or replace an account that signs in with a provider. A changed
    /// registration forgets the sign-in; an empty secret keeps the stored one.
    pub fn save_signed(&mut self, name: &str, provider: Provider, client_id: &str, client_secret: Option<&str>, tenant: &str) -> Result<(), String> {
        let (name, client_id, tenant) = (name.trim(), client_id.trim(), tenant.trim());
        if name.is_empty() || client_id.is_empty() {
            return Err("an account needs a name and the client ID of your app registration".into());
        }
        if !tenant.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
            return Err("the directory is an ID or a domain name".into());
        }
        let mut all = self.all();
        let old = all.iter().position(|a| a.name == name).map(|i| all.remove(i));
        let same = old.as_ref().filter(|o| o.provider == provider && o.client_id == client_id && o.tenant == tenant);
        let secret = match client_secret.map(str::trim).filter(|s| !s.is_empty()) {
            Some(new) => new.to_string(),
            None => same.map_or_else(String::new, |o| o.client_secret.clone()),
        };
        let kept = same.filter(|o| o.client_secret == secret);
        let host = match provider {
            Provider::Microsoft => "Microsoft",
            _ => "Google",
        };
        all.push(Account {
            name: name.into(),
            provider,
            client_id: client_id.into(),
            client_secret: secret,
            tenant: tenant.into(),
            host: host.into(),
            user: kept.map_or_else(String::new, |o| o.user.clone()),
            refresh_token: kept.map_or_else(String::new, |o| o.refresh_token.clone()),
            service: old.as_ref().and_then(|o| o.service.clone()),
            ..Default::default()
        });
        all.sort_by(|a, b| a.name.cmp(&b.name));
        self.attempts.remove(name);
        self.write(all)
    }

    /// Change a stored account.
    pub fn update(&mut self, name: &str, change: impl FnOnce(&mut Account)) -> Result<(), String> {
        let mut all = self.all();
        let account = all.iter_mut().find(|a| a.name == name).ok_or_else(|| format!("no mail account named '{name}'"))?;
        change(account);
        self.write(all)
    }

    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        self.attempts.remove(name);
        let mut all = self.all();
        all.retain(|a| a.name != name);
        self.write(all)
    }

    fn write(&mut self, all: Vec<Account>) -> Result<(), String> {
        let Some(path) = &self.store else {
            self.memory = all;
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&all).expect("accounts serialize");
        write_private(path, &text).map_err(|e| format!("cannot save the account: {e}"))
    }

    pub(super) fn find(&self, name: &str) -> Result<Account, String> {
        let mut all = self.all();
        if name.is_empty() && all.len() == 1 {
            return Ok(all.remove(0));
        }
        all.into_iter().find(|a| a.name == name).ok_or_else(|| match name {
            "" => "name a mail account (set them up under Objects ▸ Mail accounts)".to_string(),
            _ => format!("no mail account named '{name}' (set it up under Objects ▸ Mail accounts)"),
        })
    }
}

/// What to look for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Filter {
    pub account: String,
    pub folder: String,
    pub from: String,
    pub subject: String,
    /// Words in the text.
    pub contains: String,
    pub unread: bool,
    /// Received in the last this many days (0: any time).
    pub days: u32,
    pub limit: u64,
}

/// A piece of a command: plain syntax, or a string the server must not parse.
enum Part {
    Atom(String),
    Text(String),
}

/// `dd-Mon-yyyy`, as IMAP writes dates.
fn imap_date(days_since_epoch: i64) -> String {
    // civil date from a day count (Howard Hinnant's algorithm)
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{day}-{}-{year}", NAMES[(month - 1) as usize])
}

fn criteria(filter: &Filter, today: i64) -> Vec<Part> {
    let mut parts = vec![Part::Atom("UID SEARCH CHARSET UTF-8".into())];
    for (key, value) in [("FROM", &filter.from), ("SUBJECT", &filter.subject), ("BODY", &filter.contains)] {
        if !value.trim().is_empty() {
            parts.push(Part::Atom(key.into()));
            parts.push(Part::Text(value.trim().into()));
        }
    }
    if filter.unread {
        parts.push(Part::Atom("UNSEEN".into()));
    }
    if filter.days > 0 {
        parts.push(Part::Atom(format!("SINCE {}", imap_date(today - i64::from(filter.days)))));
    }
    if parts.len() == 1 {
        parts.push(Part::Atom("ALL".into()));
    }
    parts
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

/// One IMAP connection.
struct Session {
    stream: BufReader<Box<dyn Stream>>,
    tag: u32,
}

/// A response line with the literals it carried.
struct Line {
    text: String,
    literals: Vec<Vec<u8>>,
}

impl Session {
    fn read_line(&mut self) -> Result<Line, String> {
        let mut out = Line { text: String::new(), literals: Vec::new() };
        loop {
            let mut raw = Vec::new();
            let n = (&mut self.stream)
                .take(MAX_FETCH as u64)
                .read_until(b'\n', &mut raw)
                .map_err(|e| format!("cannot read from the mail server: {e}"))?;
            if n == 0 || !raw.ends_with(b"\n") {
                return Err("the mail server closed the connection".into());
            }
            let text = String::from_utf8_lossy(&raw).trim_end().to_string();
            // `{123}` at the end announces that many bytes of data
            let size = text.strip_suffix('}').and_then(|t| t.rsplit_once('{')).and_then(|(_, n)| n.parse::<usize>().ok());
            out.text.push_str(&text);
            let Some(size) = size else { return Ok(out) };
            if size > 4 * MAX_FETCH {
                return Err("the mail server sent too much data".into());
            }
            let mut data = vec![0; size];
            self.stream.read_exact(&mut data).map_err(|e| format!("cannot read from the mail server: {e}"))?;
            out.literals.push(data);
        }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let stream = self.stream.get_mut();
        stream.write_all(bytes).and_then(|()| stream.flush()).map_err(|e| format!("cannot write to the mail server: {e}"))
    }

    /// Run a command; returns the untagged lines. `what` names it in errors
    /// (commands may carry a password).
    fn command(&mut self, what: &str, parts: Vec<Part>) -> Result<Vec<Line>, String> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        let mut line = tag.clone().into_bytes();
        let mut untagged = Vec::new();
        for part in parts {
            line.push(b' ');
            match part {
                Part::Atom(atom) => line.extend_from_slice(atom.as_bytes()),
                // sent as a literal: nothing in it is taken as syntax
                Part::Text(text) => {
                    line.extend_from_slice(format!("{{{}}}\r\n", text.len()).as_bytes());
                    self.send(&line)?;
                    line.clear();
                    let go = self.read_line()?;
                    if !go.text.starts_with('+') {
                        return Err(format!("{what} failed: {}", go.text));
                    }
                    line.extend_from_slice(text.as_bytes());
                }
            }
        }
        line.extend_from_slice(b"\r\n");
        self.send(&line)?;
        loop {
            let reply = self.read_line()?;
            if let Some(status) = reply.text.strip_prefix(&format!("{tag} ")) {
                if status.starts_with("OK") {
                    return Ok(untagged);
                }
                return Err(format!("{what} failed: {}", status.chars().take(200).collect::<String>()));
            }
            untagged.push(reply);
        }
    }
}

fn connect(account: &Account) -> Result<Session, String> {
    let address = (account.host.as_str(), account.port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot find {}: {e}", account.host))?
        .next()
        .ok_or_else(|| format!("cannot find {}", account.host))?;
    let tcp = TcpStream::connect_timeout(&address, TIMEOUT).map_err(|e| format!("cannot reach {}: {e}", account.host))?;
    tcp.set_read_timeout(Some(TIMEOUT)).and_then(|()| tcp.set_write_timeout(Some(TIMEOUT))).map_err(|e| e.to_string())?;
    // without encryption only to a server on this computer
    let local = matches!(account.host.as_str(), "localhost" | "127.0.0.1" | "::1") && account.port != 993;
    let stream: Box<dyn Stream> = if local {
        Box::new(tcp)
    } else {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server = rustls::pki_types::ServerName::try_from(account.host.clone()).map_err(|e| e.to_string())?;
        let client = rustls::ClientConnection::new(Arc::new(config), server).map_err(|e| e.to_string())?;
        Box::new(rustls::StreamOwned::new(client, tcp))
    };
    let mut session = Session { stream: BufReader::new(stream), tag: 0 };
    let greeting = session.read_line()?;
    if !greeting.text.starts_with("* OK") {
        return Err(format!("{} is not an IMAP server", account.host));
    }
    Ok(session)
}

fn people(list: Option<mail_parser::AddressList>) -> String {
    let Some(list) = list else { return String::new() };
    list.mailboxes()
        .map(|m| match (m.name(), m.address()) {
            (Some(name), Some(address)) => format!("{name} <{address}>"),
            (name, address) => name.or(address).unwrap_or("").to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn describe(uid: u64, unread: bool, raw: &[u8]) -> Value {
    let parsed = mail_parser::MessageParser::default().parse(raw);
    let Some(message) = parsed else { return json!({ "uid": uid, "unread": unread, "subject": "(unreadable)" }) };
    let body = message.body_text(0).map(|t| t.trim().chars().take(MAX_TEXT).collect::<String>());
    json!({
        "uid": uid,
        "from": people(message.from()),
        "to": people(message.to()),
        "subject": message.subject().unwrap_or(""),
        "date": message.date().map(|d| d.to_rfc3339()),
        "unread": unread,
        "text": body.unwrap_or_default(),
    })
}

fn read(account: &Account, filter: &Filter, today: i64) -> Result<Vec<Value>, String> {
    let mut session = connect(account)?;
    session.command("signing in", vec![
        Part::Atom("LOGIN".into()),
        Part::Text(account.user.clone()),
        Part::Text(account.password.clone()),
    ])?;
    let folder = if filter.folder.trim().is_empty() { "INBOX" } else { filter.folder.trim() };
    session.command(&format!("opening '{folder}'"), vec![Part::Atom("EXAMINE".into()), Part::Text(folder.into())])?;
    let found = session.command("searching", criteria(filter, today))?;
    let mut uids: Vec<u64> = found
        .iter()
        .filter_map(|l| l.text.strip_prefix("* SEARCH"))
        .flat_map(|ids| ids.split_whitespace().filter_map(|n| n.parse().ok()))
        .collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    uids.truncate(filter.limit.clamp(1, MAX_MESSAGES) as usize);
    let mut messages = Vec::new();
    for uid in uids {
        let reply = session.command("fetching a message", vec![Part::Atom(format!(
            "UID FETCH {uid} (FLAGS BODY.PEEK[]<0.{MAX_FETCH}>)"
        ))])?;
        for line in &reply {
            if let Some(raw) = line.literals.first() {
                messages.push(describe(uid, !line.text.contains("\\Seen"), raw));
            }
        }
    }
    let _ = session.command("signing out", vec![Part::Atom("LOGOUT".into())]);
    Ok(messages)
}

/// An access token for a signed-in account, keeping a renewed sign-in.
pub(super) fn access(env: &dyn HostEnv, account: &Account) -> Result<String, String> {
    let mut cache = None;
    env.with_app_state(&mut |state| cache = Some(state.mail.lock().expect("mail mutex poisoned").tokens.clone()));
    // asked without holding the accounts: it may take a while
    let (token, renewed) = cache.ok_or("no application state")?.access(account)?;
    if let Some(renewed) = renewed {
        let mut saved = Ok(());
        env.with_app_state(&mut |state| {
            saved = state.mail.lock().expect("mail mutex poisoned").update(&account.name, |a| a.refresh_token = renewed.clone());
        });
        saved?;
    }
    Ok(token)
}

/// Sign in to an account: returns the address for the browser. The answer is
/// waited for in the background; the account list says how it went.
pub fn sign_in(accounts: Arc<Mutex<Accounts>>, name: &str) -> Result<String, String> {
    let account = {
        let mut mail = accounts.lock().expect("mail mutex poisoned");
        let account = mail.find(name)?;
        if account.provider == Provider::Imap {
            return Err("this account uses a password".into());
        }
        if mail.attempts.get(&account.name) == Some(&None) {
            return Err("a sign-in to this account is already waiting in the browser".into());
        }
        mail.attempts.insert(account.name.clone(), None);
        account
    };
    let pending = super::oauth::begin(&account).inspect_err(|_| {
        accounts.lock().expect("mail mutex poisoned").attempts.remove(&account.name);
    })?;
    let url = pending.url.clone();
    std::thread::spawn(move || {
        // deleting or saving the account drops the attempt
        let dropped = || accounts.lock().expect("mail mutex poisoned").attempts.get(&account.name) != Some(&None);
        let outcome = pending.finish(&account, dropped).and_then(|tokens| {
            let refresh = tokens.refresh.ok_or("the provider gave no lasting sign-in")?;
            let api = super::oauth::endpoints(&account).api;
            let user = super::cloud_mail::who(&account, &api, &tokens.access)?;
            Ok((refresh, user))
        });
        if !dropped() {
            let mut mail = accounts.lock().expect("mail mutex poisoned");
            let saved = outcome.and_then(|(refresh, user)| {
                mail.update(&account.name, |a| {
                    a.refresh_token = refresh;
                    a.user = user;
                })
            });
            match saved {
                Ok(()) => mail.attempts.remove(&account.name),
                Err(problem) => mail.attempts.insert(account.name.clone(), Some(problem)),
            };
        }
    });
    Ok(url)
}

pub fn search(env: &dyn HostEnv, params: &Value) -> Result<Value, String> {
    let filter: Filter = serde_json::from_value(params.clone()).map_err(|e| format!("invalid mail filter: {e}"))?;
    let mut found: Result<Account, String> = Err("no application state".into());
    env.with_app_state(&mut |state| {
        found = state.mail.lock().expect("mail mutex poisoned").find(filter.account.trim());
    });
    let account = found?;
    require(
        env,
        Grant::Mail {
            account: account.name.clone(),
            server: match account.provider {
                Provider::Imap => format!("{}@{}:{}", account.user, account.host, account.port),
                _ => format!("{}@{}", account.user, account.host),
            },
        },
        format!("read the mail of '{}' ({} at {})", account.name, account.user, account.host),
    )?;
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 86_400) as i64);
    let messages = match account.provider {
        Provider::Imap => read(&account, &filter, today)?,
        _ => {
            let token = access(env, &account)?;
            let api = super::oauth::endpoints(&account).api;
            super::cloud_mail::search(&account, &api, &token, &filter, today)?
        }
    };
    Ok(json!({ "messages": messages }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_criteria() {
        assert_eq!(imap_date(0), "1-Jan-1970");
        assert_eq!(imap_date(20_787), "30-Nov-2026");
        assert_eq!(imap_date(19_782), "29-Feb-2024");
        let words = |f: &Filter| {
            criteria(f, 20_787)
                .iter()
                .map(|p| match p {
                    Part::Atom(a) => a.clone(),
                    Part::Text(t) => format!("<{t}>"),
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(words(&Filter::default()), "UID SEARCH CHARSET UTF-8 ALL");
        let f = Filter { from: "ana\r\na9 LOGOUT".into(), unread: true, days: 7, ..Default::default() };
        // hostile text stays one literal
        assert_eq!(words(&f), "UID SEARCH CHARSET UTF-8 FROM <ana\r\na9 LOGOUT> UNSEEN SINCE 23-Nov-2026");
    }

    #[test]
    fn passwords_are_kept_private_and_in_place() {
        let mut accounts = Accounts::default();
        accounts.save("work", "imap.example.com", None, "me", Some("pw-123")).unwrap();
        let shown = serde_json::to_string(&accounts.list()).unwrap();
        assert!(shown.contains("993") && !shown.contains("pw-123"), "{shown}");
        accounts.save("work", "imap.example.com", Some(993), "me", None).unwrap();
        assert_eq!(accounts.find("").unwrap().password, "pw-123");
        assert!(accounts.save("work", "elsewhere.example", None, "me", None).is_err());
        assert!(accounts.save("x", "http://a/b", None, "me", Some("p")).is_err());
    }

    #[test]
    fn a_message_is_described() {
        let raw = b"From: Ana <ana@example.com>\r\nTo: me@example.com\r\nSubject: =?utf-8?q?R=C3=A9union?=\r\nDate: Mon, 30 Nov 2026 09:00:00 +0100\r\n\r\nSee you at ten.\r\n";
        let m = describe(7, true, raw);
        assert_eq!(m["from"], "Ana <ana@example.com>");
        assert_eq!(m["subject"], "R\u{e9}union");
        assert_eq!(m["text"], "See you at ten.");
        assert!(m["date"].as_str().unwrap().starts_with("2026-11-30T09:00:00"));
    }
}
