//! Signing in with a provider (D-047): the authorization code flow with PKCE
//! through the user's browser, answered on this computer, with the client
//! registration the user made themselves. Tokens stay in the backend.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::mail::{Account, Provider};

/// How long the browser may take to come back.
const WAIT: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(30);

/// Where a provider is reached.
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
    /// The root of the mail interface.
    pub api: String,
    pub scope: &'static str,
}

pub fn endpoints(account: &Account) -> Endpoints {
    // tests stand in for the provider
    let test = account.service.as_deref();
    let at = |real: String, path: &str| test.map_or(real, |base| format!("{base}{path}"));
    match account.provider {
        Provider::Microsoft => {
            let tenant = match account.tenant.trim() {
                "" => "common",
                t => t,
            };
            let login = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0");
            Endpoints {
                authorize: at(format!("{login}/authorize"), "/authorize"),
                token: at(format!("{login}/token"), "/token"),
                api: at("https://graph.microsoft.com".into(), ""),
                scope: "offline_access User.Read Mail.Read Mail.Send",
            }
        }
        _ => Endpoints {
            authorize: at("https://accounts.google.com/o/oauth2/v2/auth".into(), "/authorize"),
            token: at("https://oauth2.googleapis.com/token".into(), "/token"),
            api: at("https://gmail.googleapis.com".into(), ""),
            scope: "https://www.googleapis.com/auth/gmail.readonly https://www.googleapis.com/auth/gmail.send",
        },
    }
}

fn random() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// A sign-in under way: the address for the browser, and the place the answer
/// comes to.
pub struct SignIn {
    pub url: String,
    listeners: Vec<TcpListener>,
    redirect: String,
    state: String,
    verifier: String,
}

pub fn begin(account: &Account) -> Result<SignIn, String> {
    if account.client_id.is_empty() {
        return Err("enter the client ID of your app registration first".into());
    }
    let listen = |address: String| -> Result<TcpListener, String> {
        let listener = TcpListener::bind(address).map_err(|e| format!("cannot wait for the browser: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        Ok(listener)
    };
    let first = listen("127.0.0.1:0".into())?;
    let port = first.local_addr().map_err(|e| e.to_string())?.port();
    let mut listeners = vec![first];
    // Microsoft matches `localhost`, which a browser may look up as IPv6
    let redirect = if account.provider == Provider::Microsoft {
        listeners.extend(listen(format!("[::1]:{port}")).ok());
        format!("http://localhost:{port}")
    } else {
        format!("http://127.0.0.1:{port}")
    };
    let (state, verifier) = (random()?, random()?);
    let ends = endpoints(account);
    let mut query = vec![
        ("client_id", account.client_id.as_str()),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", ends.scope),
        ("state", &state),
        ("code_challenge_method", "S256"),
    ];
    let hashed = challenge(&verifier);
    query.push(("code_challenge", &hashed));
    if account.provider == Provider::Microsoft {
        query.push(("prompt", "select_account"));
    }
    let url = url::Url::parse_with_params(&ends.authorize, &query)
        .map_err(|e| format!("invalid sign-in address: {e}"))?
        .to_string();
    Ok(SignIn { url, listeners, redirect, state, verifier })
}

/// Answer one connection. `Some` once it carries this sign-in's result.
fn receive(stream: TcpStream, state: &str) -> Option<Result<String, String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut line = String::new();
    BufReader::new((&stream).take_limit()).read_line(&mut line).ok()?;
    let target = line.split_whitespace().nth(1)?;
    let url = url::Url::parse(&format!("http://localhost{target}")).ok()?;
    let query: HashMap<_, _> = url.query_pairs().collect();
    // anything without our state is not the answer: another program, an icon
    let ours = query.get("state").is_some_and(|s| s == state);
    let result = ours.then(|| match (query.get("code"), query.get("error")) {
        (Some(code), _) => Ok(code.to_string()),
        (None, error) => Err(format!(
            "the provider refused the sign-in: {}",
            query.get("error_description").or(error).map_or("no reason given", |v| v)
        )),
    });
    let text = match &result {
        Some(Ok(_)) => "Signed in. You can close this page and return to FireCanvas.",
        Some(Err(_)) => "Not signed in. Return to FireCanvas to see why.",
        None => "Nothing here.",
    };
    let status = if ours { "200 OK" } else { "404 Not Found" };
    let page = format!("<!doctype html><meta charset=utf-8><title>FireCanvas</title><p>{text}</p>");
    let mut stream = stream;
    write!(stream, "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len()).ok()?;
    result
}

trait TakeLimit: std::io::Read + Sized {
    /// A request line is short; more is not read.
    fn take_limit(self) -> std::io::Take<Self> {
        self.take(16 * 1024)
    }
}
impl<R: std::io::Read> TakeLimit for R {}

/// Tokens a provider gave.
#[derive(Debug)]
pub struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub lasts: Duration,
}

fn ask_token(account: &Account, fields: &[(&str, &str)]) -> Result<Tokens, String> {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("client_id", &account.client_id);
    // Google's desktop clients come with a secret; public clients have none
    if account.provider == Provider::Google && !account.client_secret.is_empty() {
        form.append_pair("client_secret", &account.client_secret);
    }
    form.extend_pairs(fields);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .build()
        .into();
    let ends = endpoints(account);
    let mut response = agent
        .post(&ends.token)
        .header("content-type", "application/x-www-form-urlencoded")
        .send(form.finish())
        .map_err(|e| format!("cannot reach the provider: {e}"))?;
    let status = response.status().as_u16();
    let text = response.body_mut().with_config().limit(256 * 1024).read_to_string().map_err(|e| e.to_string())?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    match body["access_token"].as_str() {
        Some(access) if status == 200 => Ok(Tokens {
            access: access.to_string(),
            refresh: body["refresh_token"].as_str().map(str::to_string),
            lasts: Duration::from_secs(body["expires_in"].as_u64().unwrap_or(300)),
        }),
        _ => {
            let code = body["error"].as_str().unwrap_or("unknown");
            if code == "invalid_grant" {
                return Err("the sign-in has expired or was withdrawn: sign in again (Objects ▸ Mail accounts)".into());
            }
            let detail: String = body["error_description"].as_str().unwrap_or("").chars().take(300).collect();
            Err(format!("the provider answered {status} {code} {detail}"))
        }
    }
}

impl SignIn {
    /// Wait for the browser, then exchange the code for tokens.
    pub fn finish(self, account: &Account, cancelled: impl Fn() -> bool) -> Result<Tokens, String> {
        let until = Instant::now() + WAIT;
        let code = loop {
            let answer = self
                .listeners
                .iter()
                .filter_map(|l| l.accept().ok())
                .find_map(|(stream, _)| receive(stream, &self.state));
            if let Some(answer) = answer {
                break answer?;
            }
            if cancelled() {
                return Err("sign-in cancelled".into());
            }
            if Instant::now() > until {
                return Err("the browser did not come back within five minutes".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        ask_token(
            account,
            &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &self.redirect), ("code_verifier", &self.verifier)],
        )
    }
}

/// Access tokens still good, so that every request does not ask for one.
#[derive(Debug, Default)]
pub struct Cache(Mutex<HashMap<String, (String, Instant)>>);

impl Cache {
    fn key(account: &Account) -> String {
        format!("{}\n{}\n{}", account.name, account.client_id, account.refresh_token)
    }

    /// An access token for the account, and a new refresh token when the
    /// provider sent one to keep.
    pub fn access(&self, account: &Account) -> Result<(String, Option<String>), String> {
        if account.refresh_token.is_empty() {
            return Err(format!("sign in to the mail account '{}' first (Objects ▸ Mail accounts)", account.name));
        }
        let key = Self::key(account);
        if let Some((token, until)) = self.0.lock().expect("token cache poisoned").get(&key) {
            if Instant::now() < *until {
                return Ok((token.clone(), None));
            }
        }
        let tokens = ask_token(account, &[("grant_type", "refresh_token"), ("refresh_token", &account.refresh_token)])?;
        let until = Instant::now() + tokens.lasts.saturating_sub(Duration::from_secs(60));
        let renewed = tokens.refresh.filter(|r| *r != account.refresh_token);
        let key = match &renewed {
            Some(new) => format!("{}\n{}\n{new}", account.name, account.client_id),
            None => key,
        };
        self.0.lock().expect("token cache poisoned").insert(key, (tokens.access.clone(), until));
        Ok((tokens.access, renewed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_follows_the_standard() {
        // RFC 7636, appendix B
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_ne!(random().unwrap(), random().unwrap());
    }

    #[test]
    fn each_provider_gets_its_own_request() {
        let mut account = Account { name: "g".into(), provider: Provider::Google, client_id: "id-1".into(), ..Default::default() };
        let sign = begin(&account).unwrap();
        for part in ["https://accounts.google.com/o/oauth2/v2/auth?", "client_id=id-1", "redirect_uri=http%3A%2F%2F127.0.0.1%3A", "code_challenge_method=S256", "gmail.send", "gmail.readonly"] {
            assert!(sign.url.contains(part), "{part} in {}", sign.url);
        }
        account.provider = Provider::Microsoft;
        let sign = begin(&account).unwrap();
        for part in ["login.microsoftonline.com/common/oauth2/v2.0/authorize?", "redirect_uri=http%3A%2F%2Flocalhost%3A", "offline_access", "Mail.Send"] {
            assert!(sign.url.contains(part), "{part} in {}", sign.url);
        }
        account.client_id.clear();
        assert!(begin(&account).is_err());
    }
}
