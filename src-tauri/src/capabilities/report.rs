//! `report.make` (D-052): an object asks for a report of the objects linked
//! into it. The application window draws it — the same report as the manual
//! one — and hands the file back, so it needs the window to be open.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::script::env::HostEnv;

const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Request {
    /// `pdf`, `png` or `md`.
    format: String,
    title: String,
    /// Also what feeds the linked objects.
    upstream: bool,
}

/// Reports asked for and not yet drawn.
#[derive(Debug, Default)]
pub struct Waiting {
    next: AtomicU64,
    asked: Mutex<HashMap<u64, SyncSender<Result<Value, String>>>>,
}

impl Waiting {
    /// The window's answer to a request; late ones are dropped.
    pub fn answer(&self, request: u64, result: Result<Value, String>) {
        if let Some(sender) = self.asked.lock().expect("reports mutex poisoned").remove(&request) {
            let _ = sender.send(result);
        }
    }
}

/// The objects linked into `to`, and with `upstream` what leads to them.
pub fn sources(links: &[(u32, u32)], to: u32, upstream: bool) -> Vec<u32> {
    let mut found = BTreeSet::new();
    let mut open = vec![to];
    while let Some(target) = open.pop() {
        for &(from, _) in links.iter().filter(|l| l.1 == target) {
            if from != to && found.insert(from) && upstream {
                open.push(from);
            }
        }
    }
    found.into_iter().collect()
}

pub fn execute(env: &dyn HostEnv, script_id: &str, method: &str, params: &Value) -> Result<Value, String> {
    if method != "make" {
        return Err(format!("unknown call report.{method}"));
    }
    let asked: Request = serde_json::from_value(params.clone()).map_err(|e| format!("invalid report request: {e}"))?;
    let format = match asked.format.as_str() {
        "" => "pdf",
        f @ ("pdf" | "png" | "md") => f,
        other => return Err(format!("a report is pdf, png or md, not '{other}'")),
    };
    let own: u32 = script_id.parse().map_err(|_| "only objects can ask for a report".to_string())?;
    if !env.has_window() {
        return Err("reports are drawn by the application window: open the document there".into());
    }
    let (sender, receiver) = sync_channel(1);
    let mut request = None;
    env.with_app_state(&mut |state| {
        let doc = state.doc.lock().expect("document mutex poisoned");
        let links: Vec<(u32, u32)> =
            doc.links.iter().map(|l| (l.from.instance as u32, l.to.instance as u32)).collect();
        let id = state.reports.next.fetch_add(1, Ordering::SeqCst) + 1;
        state.reports.asked.lock().expect("reports mutex poisoned").insert(id, sender.clone());
        request = Some(json!({
            "request": id,
            "format": format,
            "title": asked.title,
            "objects": sources(&links, own, asked.upstream),
            "asker": own,
        }));
    });
    let request = request.ok_or("no application state")?;
    env.emit("report-request", request.clone());
    let answer = receiver.recv_timeout(TIMEOUT);
    env.with_app_state(&mut |state| {
        state.reports.asked.lock().expect("reports mutex poisoned").remove(&request["request"].as_u64().unwrap_or(0));
    });
    answer.map_err(|_| "the window did not draw the report".to_string())?
}

/// The window's answer.
#[tauri::command]
pub fn report_answer(state: tauri::State<crate::state::AppState>, request: u64, file: Option<Value>, error: Option<String>) {
    let result = match file {
        Some(file) => Ok(file),
        None => Err(error.unwrap_or_else(|| "the report could not be drawn".into())),
    };
    state.reports.answer(request, result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_covers_what_is_linked_in() {
        // 1 → 2 → 9, 3 → 9, 4 alone, and a loop back
        let links = [(1, 2), (2, 9), (3, 9), (4, 5), (9, 1)];
        assert_eq!(sources(&links, 9, false), vec![2, 3]);
        assert_eq!(sources(&links, 9, true), vec![1, 2, 3]);
        assert!(sources(&links, 4, true).is_empty());
    }

    #[test]
    fn the_window_answers_each_request_once() {
        let waiting = Waiting::default();
        let (sender, receiver) = sync_channel(1);
        waiting.asked.lock().unwrap().insert(1, sender);
        waiting.answer(1, Ok(json!("file")));
        waiting.answer(1, Ok(json!("again")));
        assert_eq!(receiver.recv().unwrap(), Ok(json!("file")));
        assert!(receiver.try_recv().is_err());
    }
}
