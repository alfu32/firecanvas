//! `ai.complete` (D-037): one request to a language model through an account
//! the user set up. The API key stays in the backend: it is never part of a
//! document, never handed to a script, and goes only to the address stored
//! with it.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{require, text, Grant};
use crate::script::env::HostEnv;

const TIMEOUT: Duration = Duration::from_secs(170);
const MAX_BODY: u64 = 4 * 1024 * 1024;
/// Requests allowed per minute, over all accounts: a runaway pipeline must not
/// run up a bill.
pub const PER_MINUTE: usize = 30;
const MAX_TOKENS: u32 = 16_000;
const CLAUDE_DEFAULT: &str = "claude-opus-5-5";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    #[default]
    Anthropic,
    Openai,
    /// Any server speaking OpenAI's chat completions, e.g. a local model.
    OpenaiCompatible,
}

impl Provider {
    fn default_url(self) -> &'static str {
        match self {
            Provider::Anthropic => "https://api.anthropic.com",
            Provider::Openai => "https://api.openai.com",
            Provider::OpenaiCompatible => "",
        }
    }
}

/// An account as stored on this computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub name: String,
    pub provider: Provider,
    pub base_url: String,
    #[serde(default)]
    pub key: String,
}

/// What the interface may know about an account: never the key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub name: String,
    pub provider: Provider,
    pub base_url: String,
    pub has_key: bool,
}

/// The user's accounts, in a file only they can read.
#[derive(Debug, Default)]
pub struct Accounts {
    /// `None` = this run only (tests).
    pub store: Option<PathBuf>,
    memory: Vec<Account>,
    recent: Mutex<VecDeque<Instant>>,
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
            .map(|a| AccountView { has_key: !a.key.is_empty(), name: a.name, provider: a.provider, base_url: a.base_url })
            .collect()
    }

    /// Add or replace an account. Without a new key the stored one is kept —
    /// unless the key would then go to a different place.
    pub fn save(&mut self, name: &str, provider: Provider, base_url: &str, key: Option<&str>) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("give the account a name".into());
        }
        let base_url = match base_url.trim().trim_end_matches('/') {
            "" => provider.default_url().to_string(),
            url => url.to_string(),
        };
        check_url(&base_url)?;
        let mut all = self.all();
        let old = all.iter().position(|a| a.name == name).map(|i| all.remove(i));
        let key = match key.map(str::trim).filter(|k| !k.is_empty()) {
            Some(new) => new.to_string(),
            None => match old {
                Some(old) if old.base_url == base_url && old.provider == provider => old.key,
                Some(old) if !old.key.is_empty() => return Err("enter the key again: the provider or address changed".into()),
                _ => String::new(),
            },
        };
        if key.is_empty() && provider != Provider::OpenaiCompatible {
            return Err("enter the API key".into());
        }
        all.push(Account { name: name.to_string(), provider, base_url, key });
        all.sort_by(|a, b| a.name.cmp(&b.name));
        self.write(all)
    }

    pub fn delete(&mut self, name: &str) -> Result<(), String> {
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

    /// The account a script names; the only one when it names none.
    fn find(&self, name: &str) -> Result<Account, String> {
        let mut all = self.all();
        if name.is_empty() && all.len() == 1 {
            return Ok(all.remove(0));
        }
        let found = all.into_iter().find(|a| a.name == name);
        found.ok_or_else(|| match name {
            "" => "name an AI account (set them up under Data ▸ AI accounts)".to_string(),
            _ => format!("no AI account named '{name}' (set it up under Data ▸ AI accounts)"),
        })
    }

    fn count(&self) -> Result<(), String> {
        let mut recent = self.recent.lock().expect("ai rate mutex poisoned");
        let now = Instant::now();
        while recent.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60)) {
            recent.pop_front();
        }
        if recent.len() >= PER_MINUTE {
            return Err(format!("more than {PER_MINUTE} AI requests in a minute: wait a little"));
        }
        recent.push_back(now);
        Ok(())
    }
}

/// Keys travel only over HTTPS, except to this computer.
fn check_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|e| format!("invalid address: {e}"))?;
    let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match parsed.scheme() {
        "https" => Ok(()),
        "http" if local => Ok(()),
        _ => Err("the address must start with https:// (http:// only for this computer)".into()),
    }
}

/// Write a file that only its owner can read.
pub(super) fn write_private(path: &PathBuf, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(text.as_bytes())
}

struct Call {
    url: String,
    headers: Vec<(&'static str, String)>,
    body: Value,
    model: String,
}

/// A search the model runs itself may pause; it is taken up again this often.
const MAX_CONTINUATIONS: usize = 5;

fn request(account: &Account, model: &str, system: &str, prompt: &str, search: bool) -> Result<Call, String> {
    let anthropic = account.provider == Provider::Anthropic;
    if search && !anthropic {
        return Err("web search works with Anthropic (Claude) accounts only: switch it off for this account".into());
    }
    let model = match model.trim() {
        "" if anthropic => CLAUDE_DEFAULT.to_string(),
        "" => return Err("set the model in the box's properties".into()),
        m => m.to_string(),
    };
    let mut headers = vec![("content-type", "application/json".to_string())];
    let body = if anthropic {
        headers.push(("x-api-key", account.key.clone()));
        headers.push(("anthropic-version", "2026-10-21".to_string()));
        let mut body = json!({
            "model": model,
            "max_tokens": MAX_TOKENS,
            "messages": [{ "role": "user", "content": prompt }],
        });
        if !system.is_empty() {
            body["system"] = json!(system);
        }
        if search {
            // result filtering needs the newer models
            let filters = ["claude-fable-5", "claude-opus-5", "claude-sonnet-5", "claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6", "claude-sonnet-4-6"];
            let version = if filters.iter().any(|f| model.starts_with(f)) { "web_search_20260209" } else { "web_search_20250305" };
            body["tools"] = json!([{ "type": version, "name": "web_search", "max_uses": 8 }]);
        }
        if model == CLAUDE_DEFAULT {
            body["output_config"] = json!({ "effort": "medium" });
        }
        // a declined request is retried on another model, on these models
        let falls_back = ["claude-fable-5-2", "claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];
        if falls_back.contains(&model.as_str()) {
            headers.push(("anthropic-beta", "server-side-fallback-2026-07-01".to_string()));
            body["fallbacks"] = json!("default");
        }
        body
    } else {
        if !account.key.is_empty() {
            headers.push(("authorization", format!("Bearer {}", account.key)));
        }
        let mut messages = Vec::new();
        if !system.is_empty() {
            messages.push(json!({ "role": "system", "content": system }));
        }
        messages.push(json!({ "role": "user", "content": prompt }));
        json!({ "model": model, "messages": messages })
    };
    let path = if anthropic { "/v1/messages" } else { "/v1/chat/completions" };
    // an address that already ends in the version is not given another
    let base = account.base_url.strip_suffix("/v1").unwrap_or(&account.base_url);
    Ok(Call { url: format!("{base}{path}"), headers, body, model })
}

fn answer(provider: Provider, status: u16, body: &Value) -> Result<(String, String), String> {
    if !(200..300).contains(&status) {
        let detail = body["error"]["message"].as_str().or_else(|| body["error"].as_str()).unwrap_or("no details");
        return Err(format!("the provider answered {status}: {}", detail.chars().take(300).collect::<String>()));
    }
    let (text, stop) = if provider == Provider::Anthropic {
        let stop = body["stop_reason"].as_str().unwrap_or("");
        if stop == "refusal" {
            return Err("the model declined this request".into());
        }
        let blocks = body["content"].as_array().ok_or("the answer has no content")?;
        // what the model says before and between its searches is not the answer
        let from = blocks
            .iter()
            .rposition(|b| b["type"].as_str().is_some_and(|t| t.ends_with("_tool_result") || t == "server_tool_use"))
            .map_or(0, |i| i + 1);
        let text: Vec<&str> = blocks[from..].iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
        let mut text = text.join("");
        // pages the answer cites are shown with it
        let mut sources: Vec<String> = Vec::new();
        for cited in blocks[from..].iter().filter_map(|b| b["citations"].as_array()).flatten() {
            if let Some(url) = cited["url"].as_str() {
                let line = format!("- {}: {url}", cited["title"].as_str().unwrap_or("page"));
                if !sources.contains(&line) {
                    sources.push(line);
                }
            }
        }
        if !sources.is_empty() {
            text.push_str(&format!("\n\nSources:\n{}", sources.join("\n")));
        }
        (text, stop.to_string())
    } else {
        let choice = &body["choices"][0];
        let text = choice["message"]["content"].as_str().ok_or("the answer has no text")?;
        (text.to_string(), choice["finish_reason"].as_str().unwrap_or("").to_string())
    };
    Ok((text, stop))
}

pub fn complete(env: &dyn HostEnv, params: &Value) -> Result<Value, String> {
    let prompt = text(params, "prompt")?;
    let optional = |key: &str| params.get(key).and_then(Value::as_str).unwrap_or("");
    let mut found: Result<Account, String> = Err("no application state".into());
    env.with_app_state(&mut |state| {
        found = state.ai.lock().expect("ai mutex poisoned").find(optional("account"));
    });
    let account = found?;
    require(
        env,
        Grant::Ai { account: account.name.clone(), endpoint: account.base_url.clone() },
        format!(
            "use your AI account '{}' ({}): requests may be billed to you",
            account.name, account.base_url
        ),
    )?;
    let search = params.get("search").and_then(Value::as_bool).unwrap_or(false);
    let mut call = request(&account, optional("model"), optional("system"), prompt, search)?;
    let mut allowed = Ok(());
    env.with_app_state(&mut |state| allowed = state.ai.lock().expect("ai mutex poisoned").count());
    allowed?;

    // the key goes to the stored address only: redirects are not followed
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .build()
        .into();
    // what a paused answer has said so far
    let mut said: Vec<Value> = Vec::new();
    for _ in 0..=MAX_CONTINUATIONS {
        let (status, mut body) = send(&agent, &account, &call)?;
        if let Some(blocks) = body["content"].as_array() {
            said.extend(blocks.iter().cloned());
        }
        if status == 200 && body["stop_reason"] == "pause_turn" {
            // sending what it said makes the server go on from there
            call.body["messages"] = json!([
                { "role": "user", "content": prompt },
                { "role": "assistant", "content": said },
            ]);
            continue;
        }
        if body["content"].is_array() {
            body["content"] = json!(said);
        }
        let (text, stop) = answer(account.provider, status, &body)?;
        return Ok(json!({ "text": text, "model": body["model"].as_str().unwrap_or(&call.model), "stopReason": stop }));
    }
    Err("the web search did not finish: ask something narrower".into())
}

fn send(agent: &ureq::Agent, account: &Account, call: &Call) -> Result<(u16, Value), String> {
    let mut builder = ureq::http::Request::builder().method("POST").uri(call.url.as_str());
    for (name, value) in &call.headers {
        builder = builder.header(*name, value);
    }
    let sent = agent.run(builder.body(call.body.to_string()).map_err(|_| "the API key has characters a header cannot carry".to_string())?);
    let mut response = sent.map_err(|e| format!("request to {} failed: {e}", account.base_url))?;
    let status = response.status().as_u16();
    let raw = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_string()
        .map_err(|e| format!("cannot read the answer: {e}"))?;
    Ok((status, serde_json::from_str(&raw).unwrap_or(Value::Null)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(provider: Provider, url: &str) -> Account {
        Account { name: "a".into(), provider, base_url: url.into(), key: "secret-key".into() }
    }

    #[test]
    fn accounts_never_show_or_move_their_key() {
        let mut accounts = Accounts::default();
        accounts.save("work", Provider::Anthropic, "", Some("sk-123")).unwrap();
        let shown = serde_json::to_string(&accounts.list()).unwrap();
        assert!(shown.contains("\"hasKey\":true") && !shown.contains("sk-123"), "{shown}");
        // saved again without a key: kept, but not for another address
        accounts.save("work", Provider::Anthropic, "", None).unwrap();
        assert_eq!(accounts.find("").unwrap().key, "sk-123");
        let moved = accounts.save("work", Provider::Anthropic, "https://elsewhere.example", None);
        assert!(moved.unwrap_err().contains("again"));
        assert!(accounts.save("x", Provider::Openai, "http://example.com", Some("k")).is_err(), "no plain http");
        assert!(accounts.save("local", Provider::OpenaiCompatible, "http://localhost:11434/v1", None).is_ok());
        assert!(accounts.find("").unwrap_err().contains("name an AI account"));
    }

    #[cfg(unix)]
    #[test]
    fn the_account_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("fc-ai-{}.json", std::process::id()));
        let mut accounts = Accounts { store: Some(path.clone()), ..Default::default() };
        accounts.save("work", Provider::Anthropic, "", Some("sk-123")).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(accounts.list().len(), 1);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn web_search_is_a_claude_tool_and_its_sources_are_kept() {
        let claude = account(Provider::Anthropic, "https://api.anthropic.com");
        assert!(request(&claude, "", "", "Hi", false).unwrap().body.get("tools").is_none());
        assert_eq!(request(&claude, "", "", "Hi", true).unwrap().body["tools"][0]["type"], "web_search_20260209");
        assert_eq!(request(&claude, "claude-haiku-5-5", "", "Hi", true).unwrap().body["tools"][0]["type"], "web_search_20250305");
        let local = account(Provider::OpenaiCompatible, "http://localhost:1/v1");
        assert!(request(&local, "llama", "", "Hi", true).err().unwrap().contains("Claude"));
        let page = json!({ "url": "https://example.org/a", "title": "A page" });
        let body = json!({ "stop_reason": "end_turn", "content": [
            { "type": "text", "text": "Let me look. " },
            { "type": "server_tool_use" }, { "type": "web_search_tool_result" },
            { "type": "text", "text": "It opens at 9", "citations": [page, page] },
            { "type": "text", "text": "." },
        ] });
        assert_eq!(
            answer(Provider::Anthropic, 200, &body).unwrap().0,
            "It opens at 9.\n\nSources:\n- A page: https://example.org/a"
        );
    }

    #[test]
    fn requests_and_answers_follow_each_provider() {
        let claude = request(&account(Provider::Anthropic, "https://api.anthropic.com"), "", "Be brief", "Hi", false).unwrap();
        assert_eq!(claude.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(claude.body["model"], CLAUDE_DEFAULT);
        assert_eq!(claude.body["system"], "Be brief");
        assert_eq!(claude.body["fallbacks"], "default");
        assert_eq!(claude.body["output_config"]["effort"], "medium");
        assert!(claude.headers.contains(&("x-api-key", "secret-key".to_string())));
        let haiku = request(&account(Provider::Anthropic, "https://api.anthropic.com"), "claude-haiku-5-5", "", "Hi", false).unwrap();
        assert!(haiku.body.get("fallbacks").is_none() && haiku.body.get("system").is_none());

        let local = account(Provider::OpenaiCompatible, "http://localhost:11434/v1");
        assert!(request(&local, "", "", "Hi", false).is_err(), "the model must be named");
        let call = request(&local, "llama", "S", "Hi", false).unwrap();
        assert_eq!(call.url, "http://localhost:11434/v1/chat/completions");
        assert_eq!(call.body["messages"][0]["role"], "system");

        let ok = json!({ "content": [{ "type": "thinking", "thinking": "" }, { "type": "text", "text": "Hello" }], "stop_reason": "end_turn" });
        assert_eq!(answer(Provider::Anthropic, 200, &ok).unwrap().0, "Hello");
        let refused = json!({ "content": [], "stop_reason": "refusal" });
        assert!(answer(Provider::Anthropic, 200, &refused).unwrap_err().contains("declined"));
        let chat = json!({ "choices": [{ "message": { "content": "Yo" }, "finish_reason": "stop" }] });
        assert_eq!(answer(Provider::Openai, 200, &chat).unwrap().0, "Yo");
        let bad = json!({ "error": { "message": "invalid key" } });
        assert_eq!(answer(Provider::Openai, 401, &bad).unwrap_err(), "the provider answered 401: invalid key");
    }
}
