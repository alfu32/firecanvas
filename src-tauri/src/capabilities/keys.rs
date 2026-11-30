//! API keys for web requests (D-043). The user stores a key with the one host
//! it is for and the header that carries it; a script names the key and the
//! backend adds it to requests to that host. The key is never part of a
//! document and never handed to a script.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// A key as stored on this computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiKey {
    pub name: String,
    /// `host:port`.
    pub host: String,
    pub header: String,
    pub key: String,
}

/// What the interface may know: never the key.
#[derive(Debug, Clone, Serialize)]
pub struct ApiKeyView {
    pub name: String,
    pub host: String,
    pub header: String,
}

/// The user's keys, in a file only they can read.
#[derive(Debug, Default)]
pub struct ApiKeys {
    /// `None` = this run only (tests).
    pub store: Option<PathBuf>,
    memory: Vec<ApiKey>,
}

/// `host:port` from what the user typed: a host, `host:port` or an address.
fn normalize(host: &str) -> Result<String, String> {
    let host = host.trim();
    let address = if host.contains("://") { host.to_string() } else { format!("https://{host}") };
    let url = url::Url::parse(&address).map_err(|e| format!("invalid host: {e}"))?;
    let name = url.host_str().ok_or("enter the host the key is for")?;
    let port = url.port_or_known_default().ok_or("enter the host the key is for")?;
    Ok(format!("{name}:{port}"))
}

impl ApiKeys {
    fn all(&self) -> Vec<ApiKey> {
        match &self.store {
            Some(path) => std::fs::read_to_string(path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default(),
            None => self.memory.clone(),
        }
    }

    pub fn list(&self) -> Vec<ApiKeyView> {
        self.all().into_iter().map(|k| ApiKeyView { name: k.name, host: k.host, header: k.header }).collect()
    }

    /// Add or replace a key. Without a new key the stored one is kept — unless
    /// it would then go to a different host or header.
    pub fn save(&mut self, name: &str, host: &str, header: &str, key: Option<&str>) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("give the key a name".into());
        }
        let host = normalize(host)?;
        let header = header.trim().to_ascii_lowercase();
        if header.is_empty() || !header.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err("enter the name of the request header, e.g. X-Goog-Api-Key".into());
        }
        let mut all = self.all();
        let old = all.iter().position(|k| k.name == name).map(|i| all.remove(i));
        let key = match key.map(str::trim).filter(|k| !k.is_empty()) {
            Some(new) => new.to_string(),
            None => match old {
                Some(old) if old.host == host && old.header == header => old.key,
                Some(_) => return Err("enter the key again: the host or header changed".into()),
                None => return Err("enter the key".into()),
            },
        };
        all.push(ApiKey { name: name.to_string(), host, header, key });
        all.sort_by(|a, b| a.name.cmp(&b.name));
        self.write(all)
    }

    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        let mut all = self.all();
        all.retain(|k| k.name != name);
        self.write(all)
    }

    fn write(&mut self, all: Vec<ApiKey>) -> Result<(), String> {
        let Some(path) = &self.store else {
            self.memory = all;
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&all).expect("keys serialize");
        super::ai::write_private(path, &text).map_err(|e| format!("cannot save the key: {e}"))
    }

    /// The key a script names for a request to `host`; the only one for that
    /// host when it names none.
    pub fn find(&self, name: &str, host: &str) -> Result<ApiKey, String> {
        let mut all = self.all();
        if name.is_empty() {
            all.retain(|k| k.host == host);
            return match all.len() {
                1 => Ok(all.remove(0)),
                0 => Err(format!("no API key for {host} (add it under Data ▸ API keys)")),
                _ => Err(format!("name an API key: several are for {host}")),
            };
        }
        let found = all
            .into_iter()
            .find(|k| k.name == name)
            .ok_or_else(|| format!("no API key named '{name}' (add it under Data ▸ API keys)"))?;
        if found.host != host {
            return Err(format!("the API key '{name}' is for {}, not for {host}", found.host));
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_stays_with_its_host_and_out_of_the_listing() {
        let mut keys = ApiKeys::default();
        keys.save("maps", "https://places.example.com/v1", "X-Goog-Api-Key", Some("k-123")).unwrap();
        let shown = serde_json::to_string(&keys.list()).unwrap();
        assert!(shown.contains("places.example.com:443") && !shown.contains("k-123"), "{shown}");
        assert_eq!(keys.find("", "places.example.com:443").unwrap().key, "k-123");
        assert!(keys.find("maps", "evil.example:443").unwrap_err().contains("is for"));
        assert!(keys.find("", "evil.example:443").unwrap_err().contains("no API key"));
        keys.save("maps", "places.example.com", "x-goog-api-key", None).unwrap();
        assert!(keys.save("maps", "evil.example", "x-goog-api-key", None).unwrap_err().contains("again"));
        assert!(keys.save("bad", "a.example", "two words", Some("k")).is_err());
    }
}
