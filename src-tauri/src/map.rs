//! The location picker's map (D-041): tiles and place search from
//! OpenStreetMap, following its usage policies — an identifying User-Agent,
//! tiles cached for a week and fetched only as they are looked at, one search
//! per second and only when the user asks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Manager;

const AGENT: &str = concat!("FireCanvas/", env!("CARGO_PKG_VERSION"), " (+https://github.com/alfu32/firecanvas)");
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_ZOOM: u32 = 19;

/// The services; `map.json` in the configuration folder can name others
/// without a new release, as the policies ask.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Services {
    pub tiles: String,
    pub search: String,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            tiles: "https://tile.openstreetmap.org/{z}/{x}/{y}.png".into(),
            search: "https://nominatim.openstreetmap.org".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .user_agent(AGENT)
        .build()
        .into()
}

/// A tile as PNG bytes: from the cache while it is fresh, else asked for
/// again; an old copy serves when the service cannot be reached.
pub fn tile(services: &Services, cache: &Path, z: u32, x: u32, y: u32) -> Result<Vec<u8>, String> {
    if z > MAX_ZOOM || x >= 1 << z || y >= 1 << z {
        return Err("there is no such map tile".into());
    }
    let file = cache.join(format!("{z}/{x}/{y}.png"));
    let tag = file.with_extension("etag");
    let age = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .map(|t| SystemTime::now().duration_since(t).unwrap_or_default());
    let cached = || std::fs::read(&file).ok();
    if age.is_some_and(|a| a < KEEP) {
        if let Some(bytes) = cached() {
            return Ok(bytes);
        }
    }
    let url = services
        .tiles
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string());
    let mut request = agent().get(&url);
    if let (Some(_), Ok(etag)) = (age, std::fs::read_to_string(&tag)) {
        request = request.header("if-none-match", etag.trim());
    }
    let fetched = request.call().map_err(|e| e.to_string()).and_then(|mut response| {
        match response.status().as_u16() {
            304 => {
                let bytes = cached().ok_or("the cached tile is gone")?;
                // fresh for another week
                std::fs::write(&file, &bytes).ok();
                Ok(bytes)
            }
            200 => {
                let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
                let bytes = response.body_mut().with_config().limit(2 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
                if let Some(dir) = file.parent() {
                    if std::fs::create_dir_all(dir).is_ok() {
                        std::fs::write(&file, &bytes).ok();
                        match etag {
                            Some(etag) => std::fs::write(&tag, etag).ok(),
                            None => std::fs::remove_file(&tag).ok(),
                        };
                    }
                }
                Ok(bytes)
            }
            status => Err(format!("the map service answered {status}")),
        }
    });
    fetched.or_else(|e| cached().ok_or(e))
}

/// Answers already given, and when the service was last asked.
#[derive(Default)]
pub struct Searches {
    last: Mutex<Option<Instant>>,
    answers: Mutex<HashMap<String, Value>>,
}

impl Searches {
    fn ask(&self, url: &str) -> Result<Value, String> {
        if let Some(answer) = self.answers.lock().expect("search cache poisoned").get(url) {
            return Ok(answer.clone());
        }
        {
            // one request per second, whatever the interface does
            let mut last = self.last.lock().expect("search clock poisoned");
            if let Some(wait) = last.and_then(|t| Duration::from_millis(1100).checked_sub(t.elapsed())) {
                std::thread::sleep(wait);
            }
            *last = Some(Instant::now());
        }
        let mut response = agent().get(url).call().map_err(|e| format!("the place search failed: {e}"))?;
        if response.status().as_u16() != 200 {
            return Err(format!("the place search answered {}", response.status()));
        }
        let text = response.body_mut().with_config().limit(1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
        let answer: Value = serde_json::from_str(&text).map_err(|_| "the place search gave an unreadable answer".to_string())?;
        self.answers.lock().expect("search cache poisoned").insert(url.to_string(), answer.clone());
        Ok(answer)
    }

    /// Places matching what the user typed.
    pub fn find(&self, services: &Services, query: &str) -> Result<Vec<Place>, String> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let url = url::Url::parse_with_params(
            &format!("{}/search", services.search),
            &[("format", "jsonv2"), ("limit", "6"), ("q", query)],
        )
        .map_err(|e| format!("invalid search address: {e}"))?;
        Ok(self.ask(url.as_str())?.as_array().into_iter().flatten().filter_map(place).collect())
    }

    /// The name of the town or neighbourhood at a point.
    pub fn name_of(&self, services: &Services, lat: f64, lon: f64) -> Result<String, String> {
        let url = url::Url::parse_with_params(
            &format!("{}/reverse", services.search),
            &[("format", "jsonv2"), ("zoom", "14"), ("lat", &format!("{lat:.5}")), ("lon", &format!("{lon:.5}"))],
        )
        .map_err(|e| format!("invalid search address: {e}"))?;
        Ok(self.ask(url.as_str())?["display_name"].as_str().unwrap_or("").to_string())
    }
}

fn place(found: &Value) -> Option<Place> {
    let number = |key: &str| found[key].as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| found[key].as_f64());
    Some(Place { name: found["display_name"].as_str()?.to_string(), lat: number("lat")?, lon: number("lon")? })
}

fn services(app: &tauri::AppHandle) -> Services {
    app.path()
        .config_dir()
        .ok()
        .and_then(|dir| std::fs::read_to_string(dir.join("firecanvas").join("map.json")).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn tiles_folder(app: &tauri::AppHandle) -> PathBuf {
    app.path()
        .cache_dir()
        .map(|dir| dir.join("firecanvas").join("tiles"))
        .unwrap_or_else(|_| std::env::temp_dir().join("firecanvas-tiles"))
}

#[tauri::command(async)]
pub fn map_tile(app: tauri::AppHandle, z: u32, x: u32, y: u32) -> Result<String, String> {
    let bytes = tile(&services(&app), &tiles_folder(&app), z, x, y)?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

#[tauri::command(async)]
pub fn map_search(app: tauri::AppHandle, searches: tauri::State<Searches>, query: String) -> Result<Vec<Place>, String> {
    searches.find(&services(&app), &query)
}

#[tauri::command(async)]
pub fn map_reverse(app: tauri::AppHandle, searches: tauri::State<Searches>, lat: f64, lon: f64) -> Result<String, String> {
    searches.name_of(&services(&app), lat, lon)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::sync::mpsc;

    use super::*;

    /// Answers every request with `body`, reporting what was asked.
    fn stand_in(body: &'static str) -> (Services, mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (sent, received) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buffer = [0; 4096];
                let n = stream.read(&mut buffer).unwrap();
                sent.send(String::from_utf8_lossy(&buffer[..n]).into_owned()).ok();
                write!(stream, "HTTP/1.1 200 OK\r\netag: \"v1\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (Services { tiles: format!("{base}/{{z}}/{{x}}/{{y}}.png"), search: base }, received)
    }

    #[test]
    fn tiles_are_asked_for_once_with_the_application_named() {
        let (services, received) = stand_in("png");
        let cache = std::env::temp_dir().join(format!("fc-tiles-{}", std::process::id()));
        for _ in 0..2 {
            assert_eq!(tile(&services, &cache, 3, 4, 2).unwrap(), b"png");
        }
        let request = received.try_recv().unwrap();
        assert!(request.starts_with("GET /3/4/2.png") && request.contains("FireCanvas/"), "{request}");
        assert!(received.try_recv().is_err(), "the second look comes from the cache");
        assert!(tile(&services, &cache, 3, 8, 0).is_err());
        assert!(tile(&services, &cache, 20, 0, 0).is_err());
        std::fs::remove_dir_all(cache).ok();
    }

    #[test]
    fn places_are_found_and_remembered() {
        let (services, received) = stand_in(r#"[{"display_name":"Cluj-Napoca","lat":"46.77","lon":"23.59"},{"lat":"1"}]"#);
        let searches = Searches::default();
        for _ in 0..2 {
            let found = searches.find(&services, " cluj ").unwrap();
            assert_eq!(found, vec![Place { name: "Cluj-Napoca".into(), lat: 46.77, lon: 23.59 }]);
        }
        assert!(received.try_recv().unwrap().starts_with("GET /search?format=jsonv2&limit=6&q=cluj "));
        assert!(received.try_recv().is_err());
        assert!(searches.find(&services, "  ").unwrap().is_empty());
    }
}
