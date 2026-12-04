//! FireCanvas without a window (M13): the `commands` / `run` command line and
//! the `--mcp` server. Both drive the same registry commands as the UI, with
//! the document's scripts running in their usual host.

use std::io::{BufRead, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::commands::{run_command, Events};
use crate::registry::registry;
use crate::script::env::HostEnv;
use crate::script::supervisor::ScriptSupervisor;
use crate::state::AppState;

const USAGE: &str = "FireCanvas

  firecanvas                      open the application
  firecanvas commands             list the commands (JSON)
  firecanvas run <command> [opts] run one command without a window
      --doc <file.fcx>            open this document first
      --arg <key>=<value>         one argument (value: JSON, else text); repeatable
      --args <json>               all arguments as a JSON object
      --save                      save the document afterwards
      --output                    also print what the scripts drew
      --wait <ms>                 longest wait for scripts (default 5000)
  firecanvas --mcp [--doc <file.fcx>]
                                  serve the Model Context Protocol on stdio
";

/// Commands an agent may not call: they widen what scripts, or a connection
/// test, may reach. Only the user grants that.
fn denied_to_agents(id: &str) -> bool {
    id.starts_with("permission.") || id.starts_with("connection.") || id.starts_with("ai.") || id.starts_with("mail.") || id.starts_with("apikey.") || id.starts_with("webapp.") || id.starts_with("report.")
}

struct Headless {
    state: Arc<AppState>,
}

impl HostEnv for Headless {
    fn with_app_state(&self, f: &mut dyn FnMut(&AppState)) {
        f(&self.state);
    }
    fn emit(&self, _event: &str, _payload: Value) {}
}

struct Quiet;

impl Events for Quiet {
    fn changed(&self, _reason: &str) {}
}

/// One headless document with its script host.
pub struct Session {
    state: Arc<AppState>,
    supervisor: ScriptSupervisor,
    wait: Duration,
}

impl Session {
    /// A fresh document, or the one at `path`, with its scripts started.
    pub fn open(path: Option<&str>, wait: Duration) -> Result<Self, String> {
        let state = Arc::new(AppState::new());
        if let Some(config) = dirs::config_dir() {
            state.permissions.lock().expect("permissions mutex poisoned").store =
                Some(config.join("firecanvas").join("permissions.json"));
            state.ai.lock().expect("ai mutex poisoned").store =
                Some(config.join("firecanvas").join("ai-accounts.json"));
            state.mail.lock().expect("mail mutex poisoned").store =
                Some(config.join("firecanvas").join("mail-accounts.json"));
            state.keys.lock().expect("keys mutex poisoned").store =
                Some(config.join("firecanvas").join("api-keys.json"));
        }
        if let Some(path) = path {
            crate::ops::open_document(&state, std::path::Path::new(path))?;
        }
        let supervisor = ScriptSupervisor::new();
        supervisor.start_with(Arc::new(Headless { state: state.clone() }));
        let session = Self { state, supervisor, wait };
        session.settle();
        Ok(session)
    }

    /// Wait until every script target has drawn or failed (or time is up).
    fn settle(&self) {
        let deadline = Instant::now() + self.wait;
        loop {
            let waiting = {
                let doc = self.state.doc.lock().expect("document mutex poisoned");
                let frames = self.state.script_frames.lock().expect("frames mutex poisoned");
                let entities = doc
                    .entities
                    .iter()
                    .filter(|e| e.script.as_ref().is_some_and(|s| !s.source.is_empty()))
                    .map(|e| e.id);
                let instances = crate::prototypes::all_nodes(&doc).into_iter().filter(|id| {
                    doc.find_instance(*id)
                        .and_then(|n| doc.prototype(n.prototype))
                        .is_some_and(|p| !p.source.is_empty())
                });
                entities
                    .chain(instances)
                    .any(|id| !frames.get(&id.to_string()).is_some_and(|f| f.draw.is_some() || f.error.is_some()))
            };
            if !waiting || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Run a registry command, then give the scripts it touched time to answer.
    pub fn run(&self, id: &str, args: Value) -> Result<Value, String> {
        let result = run_command(&self.state, &Quiet, &self.supervisor, id.to_string(), Some(args))?;
        // frames of re-run scripts replace the old ones shortly after
        std::thread::sleep(Duration::from_millis(60));
        self.settle();
        Ok(result)
    }

    pub fn document(&self) -> Value {
        let mut doc = self.state.doc.lock().expect("document mutex poisoned").clone();
        // database contents are read with queries, not with the document
        doc.databases.iter_mut().for_each(|d| d.image = "".into());
        serde_json::to_value(&doc).expect("documents serialize")
    }

    /// What each script drew last, and its errors.
    pub fn script_output(&self) -> Value {
        let frames = self.state.script_frames.lock().expect("frames mutex poisoned");
        let mut list: Vec<_> = frames.values().collect();
        list.sort_by(|a, b| a.script_id.cmp(&b.script_id));
        serde_json::to_value(list).expect("frames serialize")
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.supervisor.shutdown();
    }
}

fn commands_list() -> Value {
    serde_json::to_value(registry()).expect("registry serializes")
}

#[derive(Debug, Default, PartialEq)]
struct Options {
    doc: Option<String>,
    args: Map<String, Value>,
    save: bool,
    output: bool,
    wait: Option<u64>,
}

fn options(words: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{word} needs a value"));
        match word.as_str() {
            "--doc" => o.doc = Some(value()?),
            "--save" => o.save = true,
            "--output" => o.output = true,
            "--wait" => o.wait = Some(value()?.parse().map_err(|_| "--wait takes milliseconds")?),
            "--arg" => {
                let pair = value()?;
                let (key, text) = pair.split_once('=').ok_or("--arg takes key=value")?;
                let parsed = serde_json::from_str(text).unwrap_or_else(|_| json!(text));
                o.args.insert(key.to_string(), parsed);
            }
            "--args" => match serde_json::from_str(&value()?) {
                Ok(Value::Object(map)) => o.args.extend(map),
                _ => return Err("--args takes a JSON object".into()),
            },
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    Ok(o)
}

fn run_once(command: &str, o: Options) -> Result<Value, String> {
    if o.save && o.doc.is_none() {
        return Err("--save needs --doc".into());
    }
    let session = Session::open(o.doc.as_deref(), Duration::from_millis(o.wait.unwrap_or(5000)))?;
    let result = session.run(command, Value::Object(o.args))?;
    if o.save {
        session.run("document.save", json!({}))?;
    }
    let mut out = json!({ "result": result });
    if o.output {
        out["scripts"] = session.script_output();
    }
    Ok(out)
}

/// Handle a headless invocation. `None`: not one — start the application.
pub fn cli(words: &[String]) -> Option<i32> {
    let outcome = match words.first().map(String::as_str)? {
        "commands" => Ok(commands_list()),
        "run" => match words.get(1) {
            Some(command) => options(&words[2..]).and_then(|o| run_once(command, o)),
            None => Err("run needs a command id".into()),
        },
        "--mcp" => {
            return Some(match options(&words[1..]).and_then(|o| serve_stdio(o.doc.as_deref())) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            })
        }
        "--help" | "-h" | "help" => {
            print!("{USAGE}");
            return Some(0);
        }
        _ => return None,
    };
    Some(match outcome {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).expect("values serialize"));
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    })
}

// ------------------------------------------------------------------ MCP

fn tools() -> Value {
    let object = |properties: Value, required: &[&str]| json!({ "type": "object", "properties": properties, "required": required });
    json!([
        { "name": "list_commands", "description": "The FireCanvas commands with their argument schemas.",
          "inputSchema": object(json!({}), &[]) },
        { "name": "run_command", "description": "Run one command (see list_commands). Use document.save to keep changes.",
          "inputSchema": object(json!({ "id": { "type": "string" }, "args": { "type": "object" } }), &["id"]) },
        { "name": "get_document", "description": "The open document: entities, prototypes, instances, links.",
          "inputSchema": object(json!({}), &[]) },
        { "name": "get_script_output", "description": "What each object script drew last, and its errors.",
          "inputSchema": object(json!({}), &[]) },
    ])
}

fn call_tool(session: &Session, name: &str, arguments: &Value) -> Result<Value, String> {
    match name {
        "list_commands" => {
            let all = commands_list();
            let allowed: Vec<&Value> = all
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| !denied_to_agents(c["id"].as_str().unwrap_or("")))
                .collect();
            Ok(json!(allowed))
        }
        "run_command" => {
            let id = arguments["id"].as_str().ok_or("'id' must be a command id")?;
            if denied_to_agents(id) {
                return Err(format!("'{id}' is reserved for the user (data access and permissions)"));
            }
            let args = match &arguments["args"] {
                Value::Null => json!({}),
                other => other.clone(),
            };
            session.run(id, args)
        }
        "get_document" => Ok(session.document()),
        "get_script_output" => Ok(session.script_output()),
        other => Err(format!("unknown tool '{other}'")),
    }
}

/// Answer one JSON-RPC message; `None` for notifications.
fn respond(session: &Session, message: &Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let method = message["method"].as_str().unwrap_or("");
    let params = &message["params"];
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2024-11-05"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "firecanvas", "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            // a failing tool is a result the model reads, not a protocol error
            let (text, failed) = match call_tool(session, name, &params["arguments"]) {
                Ok(value) => (value.to_string(), false),
                Err(message) => (message, true),
            };
            Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": failed }))
        }
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    })
}

fn serve(session: &Session, input: impl BufRead, mut output: impl Write) -> Result<(), String> {
    for line in input.lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => respond(session, &message),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } })),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}").and_then(|()| output.flush()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn serve_stdio(doc: Option<&str>) -> Result<(), String> {
    let session = Session::open(doc, Duration::from_secs(5))?;
    serve(&session, std::io::stdin().lock(), std::io::stdout().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn arguments_are_json_or_text() {
        let o = options(&words(&["--arg", "x=12", "--arg", "name=My object", "--args", r#"{"y":[1,2]}"#])).unwrap();
        assert_eq!(Value::Object(o.args), json!({ "x": 12, "name": "My object", "y": [1, 2] }));
        assert!(options(&words(&["--arg", "novalue"])).is_err());
        assert!(options(&words(&["--wrong"])).is_err());
        assert_eq!(cli(&words(&["some-file.fcx"])), None, "not a headless call");
    }

    #[test]
    fn a_script_runs_headless_and_documents_round_trip() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let path = std::env::temp_dir().join(format!("fc-headless-{}.fcx", std::process::id()));
        let wait = Duration::from_secs(20);
        {
            let session = Session::open(None, wait).unwrap();
            let id = session.run("prototype.library.import", json!({ "key": "stat-card" })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": id, "x": 0, "y": 0 })).unwrap();
            assert!(session.script_output().to_string().contains("Revenue"));
            session.run("document.save", json!({ "path": path.display().to_string() })).unwrap();
        }
        let again = Session::open(path.to_str(), wait).unwrap();
        assert!(again.script_output().to_string().contains("Revenue"));
        assert_eq!(again.document()["instances"].as_array().unwrap().len(), 1);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_picture_goes_on_the_canvas_and_into_the_file() {
        let session = Session::open(None, Duration::from_millis(200)).unwrap();
        // 1 × 1 PNG
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        session.run("capture.insert", json!({ "name": "w", "b64": png, "x": 10, "y": 20 })).unwrap();
        let entity = session.document()["entities"][0].clone();
        assert_eq!(entity["kind"], "Screenshot");
        assert_eq!(entity["anchor"], json!({ "x": 9.5, "y": 19.5 }));
        assert_eq!(entity["data"]["b64"], png);
        assert!(session.run("capture.insert", json!({ "b64": "aGVsbG8=" })).is_err());
    }

    #[test]
    fn results_are_kept_in_the_file_and_shown_again_without_working_them_out() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let folder = std::env::temp_dir().join(format!("fc-cache-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let data = folder.join("data.csv");
        std::fs::write(&data, "item,qty\nDesk,2\n").unwrap();
        let file = folder.join("doc.fcx");
        let rows = json!([{ "item": "Desk", "qty": 2 }]);
        let output = |session: &Session, id: &Value| {
            let slots = session.state.slots.lock().unwrap();
            slots.outputs.get(&id.as_u64().unwrap()).and_then(|m| m.get("rows")).cloned()
        };
        let wait_for = |session: &Session, what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}", session.script_output());
        };
        let (source, chosen) = {
            let session = Session::open(None, Duration::from_secs(20)).unwrap();
            let place = |key: &str| {
                let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
                session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
            };
            let (source, chosen) = (place("table-file"), place("table-select"));
            session.run("link.create", json!({ "from": { "instance": source, "slot": "rows" }, "to": { "instance": chosen, "slot": "rows" } })).unwrap();
            session.run("prototype.property.set", json!({ "instanceId": source, "key": "file", "value": data.display().to_string() })).unwrap();
            wait_for(&session, &|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
            let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
            session.run("permission.grant", json!({ "grant": grant })).unwrap();
            wait_for(&session, &|| output(&session, &chosen) == Some(rows.clone()));
            session.run("document.save", json!({ "path": file.display().to_string() })).unwrap();
            (source, chosen)
        };
        // reopened where the file cannot be read: no grant for this copy
        let moved = folder.join("copy.fcx");
        std::fs::rename(&file, &moved).unwrap();
        std::fs::remove_file(&data).unwrap();
        let session = Session::open(moved.to_str(), Duration::from_secs(20)).unwrap();
        wait_for(&session, &|| session.script_output().to_string().contains("permission required"));
        wait_for(&session, &|| session.script_output().to_string().contains("Desk"));
        assert_eq!(output(&session, &source), Some(rows.clone()), "the source's empty answer does not wipe it");
        assert_eq!(output(&session, &chosen), Some(rows.clone()));
        session.run("document.save", json!({})).unwrap();
        assert!(std::fs::read_to_string(&moved).unwrap().contains("Desk"));
        // a change by the user makes an empty result count
        session.run("prototype.property.set", json!({ "instanceId": source, "key": "file", "value": "" })).unwrap();
        wait_for(&session, &|| output(&session, &source) == Some(json!([])));
        session.run("document.save", json!({})).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&moved).unwrap()).unwrap();
        let nodes = saved.get("instances").or_else(|| saved.pointer("/document/instances")).and_then(Value::as_array).unwrap_or_else(|| panic!("{saved}"));
        let kept = |id: &Value| nodes.iter().find(|n| n["id"] == *id).unwrap()["cache"].clone();
        assert_eq!(kept(&source), Value::Null, "{saved}");
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_report_object_needs_the_window_to_draw() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let prototype = session.run("prototype.library.import", json!({ "key": "report" })).unwrap()["prototypeId"].clone();
        let report = session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone();
        session.run("prototype.property.set", json!({ "instanceId": report, "key": "run", "value": 1000 })).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while !session.script_output().to_string().contains("drawn by the") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(session.script_output().to_string().contains("drawn by the"), "{}", session.script_output());
    }

    /// The report box asks the window to draw: that message shows it was run.
    fn report_ran(session: &Session) -> bool {
        session.script_output().to_string().contains("drawn by the")
    }

    fn wait_until(what: &dyn Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !what() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        what()
    }

    #[test]
    fn run_selected_and_run_all_press_the_run_buttons() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let prototype = session.run("prototype.library.import", json!({ "key": "report" })).unwrap()["prototypeId"].clone();
        let report = session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone();
        assert!(!report_ran(&session));
        // nothing selected: refused, and nothing ran
        assert!(session.run("instance.run_selected", json!({})).is_err());
        session.run("selection.set", json!({ "targets": [{ "type": "instance", "id": report }] })).unwrap();
        let pressed = session.run("instance.run_selected", json!({})).unwrap();
        assert_eq!(pressed["pressed"], json!([report]));
        assert!(wait_until(&|| report_ran(&session)), "{}", session.script_output());
        // run all reaches it too, and the press is saved as the time
        assert_eq!(session.run("instance.run_all", json!({})).unwrap()["pressed"], json!([report]));
        assert!(session.document().to_string().contains("\"run\":1"));
    }

    #[test]
    fn stop_and_stop_all_are_registry_commands() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let listed = session.run("command.list", json!({})).map(|v| v.to_string()).unwrap_or_default();
        assert!(listed.is_empty() || (listed.contains("instance.stop\"") && listed.contains("instance.stop_all")), "{listed}");
        // nothing selected: stop is refused; stop all has nothing to stop
        assert!(session.run("instance.stop", json!({})).is_err());
        assert_eq!(session.run("instance.stop_all", json!({})).unwrap()["stopped"], json!([]));
    }

    #[test]
    fn a_push_button_pulse_presses_the_linked_box() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let report = place("report");
        let button = place("push-button");
        session
            .run("link.create", json!({ "from": { "instance": button, "slot": "pulse" }, "to": { "instance": report, "slot": "run" } }))
            .unwrap();
        let pulse = || {
            let slots = session.state.slots.lock().unwrap();
            let id = button.as_u64().unwrap();
            slots.outputs.get(&id).and_then(|m| m.get("pulse")).map(|v| v["packets"].as_array().and_then(|p| p.last()).map(|p| p[1].clone()))
        };
        assert!(wait_until(&|| pulse().is_some()), "{}", session.script_output());
        // opening and linking is not a press
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!report_ran(&session), "{}", session.script_output());
        session.run("prototype.property.set", json!({ "instanceId": button, "key": "press", "value": 1000 })).unwrap();
        assert!(wait_until(&|| pulse() == Some(Some(json!(1)))), "{:?}", pulse());
        assert!(wait_until(&|| report_ran(&session)), "{}", session.script_output());
    }

    #[test]
    fn a_report_is_written_only_as_what_its_name_says() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let session = Session::open(None, Duration::from_millis(200)).unwrap();
        let folder = std::env::temp_dir().join(format!("fc-report-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let save = |name: &str, body: &str| {
            session.run("report.export", json!({ "path": folder.join(name).display().to_string(), "b64": STANDARD.encode(body) }))
        };
        save("a.md", "# Report").unwrap();
        save("a.pdf", "%PDF-1.4").unwrap();
        assert!(save("a.sh", "# x").is_err() && save("a.pdf", "# x").is_err() && save("a.png", "%PDF-").is_err());
        assert!(denied_to_agents("report.export"));
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_web_app_export_writes_only_such_a_page() {
        let session = Session::open(None, Duration::from_millis(200)).unwrap();
        let folder = std::env::temp_dir().join(format!("fc-webapp-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let page = folder.join("a.app.html");
        session.run("webapp.export", json!({ "path": page.display().to_string(), "html": "<!doctype html><p>x" })).unwrap();
        assert!(std::fs::read_to_string(&page).unwrap().ends_with("<p>x"));
        let other = folder.join("a.sh").display().to_string();
        assert!(session.run("webapp.export", json!({ "path": other, "html": "<!doctype html>" })).is_err());
        assert!(session.run("webapp.export", json!({ "path": page.display().to_string(), "html": "#!/bin/sh" })).is_err());
        assert!(denied_to_agents("webapp.export"));
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_line_is_reshaped_by_its_two_points() {
        let session = Session::open(None, Duration::from_millis(200)).unwrap();
        let id = session.run("entity.create.line", json!({ "x": 0, "y": 0, "w": 40, "h": 40, "points": [[0, 0], [40, 40]] })).unwrap()["id"].clone();
        session.run("entity.update", json!({ "id": id, "points": [[50, 10], [20, 30]], "rotation_deg": 0 })).unwrap();
        let entity = session.document()["entities"][0].clone();
        assert_eq!(entity["data"], json!([[50.0, 10.0], [20.0, 30.0]]));
        assert_eq!(entity["anchor"], json!({ "x": 20.0, "y": 10.0 }));
        assert_eq!(entity["size"], json!({ "width": 30.0, "height": 20.0 }));
        assert!(session.run("entity.update", json!({ "id": id, "points": [[1, 2]] })).is_err());
        let rect = session.run("entity.create.rect", json!({ "x": 0, "y": 0, "w": 5, "h": 5 })).unwrap()["id"].clone();
        assert!(session.run("entity.update", json!({ "id": rect, "points": [[0, 0], [1, 1]] })).is_err());
    }

    #[test]
    fn paths_are_created_and_edited_through_the_commands() {
        let session = Session::open(None, Duration::from_millis(200)).unwrap();
        let nodes = json!([{ "p": [0.0, 0.0], "out": [0.0, 40.0] }, { "p": [40.0, 0.0] }]);
        let id = session.run("entity.create.path", json!({ "nodes": nodes })).unwrap()["id"].clone();
        session.run("entity.update", json!({ "id": id, "x": 100.0 })).unwrap();
        assert_eq!(session.document()["entities"][0]["data"]["nodes"][1]["p"], json!([140.0, 0.0]));
        session.run("entity.update", json!({ "id": id, "nodes": [{ "p": [1.0, 2.0] }, { "p": [3.0, 4.0] }], "closed": true })).unwrap();
        let entity = session.document()["entities"][0].clone();
        assert_eq!((entity["anchor"]["x"].clone(), entity["data"]["closed"].clone()), (json!(1.0), json!(true)));
        assert!(session.run("entity.create.path", json!({ "nodes": [{ "p": [0.0, 0.0] }] })).is_err());
        assert!(session.run("entity.create.path", json!({ "nodes": [{}, {}] })).is_err());
    }

    #[test]
    fn stream_operators_pass_every_packet_in_order() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let link = |from: &Value, out: &str, to: &Value, input: &str| {
            session
                .run("link.create", json!({ "from": { "instance": from, "slot": out }, "to": { "instance": to, "slot": input } }))
                .unwrap();
        };
        // a ticker, duplicated; one branch squared; both zipped together again
        let (ticker, copy, square, zip, log) = (place("interval"), place("duplicate"), place("map"), place("zip"), place("log"));
        session.run("prototype.property.set", json!({ "instanceId": square, "key": "expression", "value": "value * value" })).unwrap();
        session.run("prototype.property.set", json!({ "instanceId": ticker, "key": "every", "value": 100 })).unwrap();
        link(&copy, "a", &zip, "a");
        link(&copy, "b", &square, "in");
        link(&square, "out", &zip, "b");
        link(&zip, "out", &log, "in");
        link(&ticker, "out", &copy, "in");
        let received = || -> Vec<Value> {
            let slots = session.state.slots.lock().unwrap();
            let id = log.as_u64().unwrap();
            // empty until the first packet arrives
            let packets = slots.outputs.get(&id).and_then(|m| m.get("out")).and_then(|v| v["packets"].as_array());
            packets.into_iter().flatten().map(|p| p[1].clone()).collect()
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        while received().len() < 6 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let pairs = received();
        assert!(pairs.len() >= 6, "{pairs:?} {}", session.script_output());
        // consecutive ticks, none lost, each paired with its own square
        let first = pairs[0][0].as_u64().unwrap();
        for (i, pair) in pairs.iter().enumerate() {
            let n = first + i as u64;
            assert_eq!(pair, &json!([n, n * n]), "{pairs:?}");
        }
    }

    #[test]
    fn flat_map_sends_each_element_of_a_list() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let (ticker, flat, log) = (place("interval"), place("flat-map"), place("log"));
        // odd ticks: nothing; even ticks: two elements, the inner list kept whole
        session.run("prototype.property.set", json!({ "instanceId": flat, "key": "expression", "value": "value % 2 ? [] : [value, [value]]" })).unwrap();
        session.run("prototype.property.set", json!({ "instanceId": ticker, "key": "every", "value": 100 })).unwrap();
        for (from, to) in [(&flat, &log), (&ticker, &flat)] {
            session.run("link.create", json!({ "from": { "instance": from, "slot": "out" }, "to": { "instance": to, "slot": "in" } })).unwrap();
        }
        let received = || -> Vec<Value> {
            let slots = session.state.slots.lock().unwrap();
            let packets = slots.outputs.get(&log.as_u64().unwrap()).and_then(|m| m.get("out")).and_then(|v| v["packets"].as_array());
            packets.into_iter().flatten().map(|p| p[1].clone()).collect()
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        while received().len() < 6 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let got = received();
        assert!(got.len() >= 6, "{got:?} {}", session.script_output());
        let first = got.iter().position(Value::is_u64).unwrap();
        for pair in got[first..].chunks_exact(2) {
            assert_eq!(pair[0].as_u64().unwrap() % 2, 0, "{got:?}");
            assert_eq!(pair[1], json!([pair[0]]), "{got:?}");
        }
        // a list from a data box (a plain output, not a stream) is spread too
        let (list, spread, seen) = (place("json-wrap"), place("flat-map"), place("log"));
        session.run("prototype.property.set", json!({ "instanceId": list, "key": "template", "value": "\"{{input}}\"" })).unwrap();
        for (from, out, to) in [(&list, "json", &spread), (&spread, "out", &seen)] {
            session.run("link.create", json!({ "from": { "instance": from, "slot": out }, "to": { "instance": to, "slot": "in" } })).unwrap();
        }
        session.run("prototype.slot.set", json!({ "instanceId": list, "key": "in", "value": ["x", "y", "z"] })).unwrap();
        let spread_out = || -> Vec<Value> {
            let slots = session.state.slots.lock().unwrap();
            let packets = slots.outputs.get(&seen.as_u64().unwrap()).and_then(|m| m.get("out")).and_then(|v| v["packets"].as_array());
            packets.into_iter().flatten().map(|p| p[1].clone()).collect()
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        while spread_out().len() < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(spread_out(), vec![json!("x"), json!("y"), json!("z")], "{}", session.script_output());
    }

    #[test]
    fn a_snapshot_runs_once_and_keeps_its_result_in_the_file() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let path = std::env::temp_dir().join(format!("fc-snapshot-{}.fcx", std::process::id()));
        let source = r#"
            import { canvas } from "firecanvas";
            $SNAPSHOT();
            export function onCreate() {
              $TEXT("note", "Note", "a");
              $OUTPUT("at", "At");
              const value = Math.random();
              return [canvas.text(0, 0, "taken " + value)];
            }
            export function onUpdate() { return [canvas.text(0, 0, "ran again")]; }
        "#;
        let shown = |s: &Session| s.script_output()[0]["draw"][0]["content"].as_str().unwrap_or("").to_string();
        let wait = Duration::from_secs(20);
        let (instance, first) = {
            let session = Session::open(None, wait).unwrap();
            let prototype = session.run("prototype.library.import", json!({ "key": "clock" })).unwrap()["prototypeId"].clone();
            session.run("prototype.update", json!({ "id": prototype, "source": source })).unwrap();
            let instance = session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone();
            let first = shown(&session);
            assert!(first.starts_with("taken "), "{first}");
            // a change of a property does not run it again
            session.run("prototype.property.set", json!({ "instanceId": instance, "key": "note", "value": "b" })).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(shown(&session), first);
            assert!(session.document()["instances"][0]["captured"]["at"].as_u64().unwrap() > 0);
            session.run("document.save", json!({ "path": path.display().to_string() })).unwrap();
            (instance, first)
        };
        let session = Session::open(path.to_str(), wait).unwrap();
        assert_eq!(shown(&session), first, "opened without running");
        session.run("instance.recapture", json!({ "instanceId": instance })).unwrap();
        let deadline = Instant::now() + wait;
        while shown(&session) == first && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(30));
        }
        let second = shown(&session);
        assert!(second.starts_with("taken ") && second != first, "{second}");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn the_ai_box_asks_permission_then_answers_without_revealing_the_key() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        // a stand-in for a provider on this computer
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (sent, received) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            use std::io::Read;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = stream.read(&mut chunk).unwrap();
                    request.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&request);
                    let Some(end) = text.find("\r\n\r\n") else { continue };
                    let length: usize = text
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                        .unwrap_or(0);
                    if n == 0 || request.len() >= end + 4 + length {
                        break;
                    }
                }
                sent.send(String::from_utf8_lossy(&request).into_owned()).unwrap();
                let body = r#"{"model":"stand-in","choices":[{"message":{"content":"A short summary."},"finish_reason":"stop"}]}"#;
                write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        // never the real user's account file
        session.state.ai.lock().unwrap().store = None;
        session
            .run("ai.account.save", json!({ "name": "test", "provider": "openai-compatible", "baseUrl": address, "key": "sk-test-123" }))
            .unwrap();
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let agent = place("ai-agent");
        session.run("prototype.property.set", json!({ "instanceId": agent, "key": "model", "value": "stand-in" })).unwrap();
        session.run("prototype.property.set", json!({ "instanceId": agent, "key": "task", "value": "Summarize." })).unwrap();
        session.run("prototype.slot.set", json!({ "instanceId": agent, "key": "in", "value": "A long text." })).unwrap();
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}", session.script_output());
        };
        // nothing is sent before the user allows it
        wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
        assert!(received.try_recv().is_err());
        let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
        session.run("permission.grant", json!({ "grant": grant })).unwrap();
        let output = || {
            let slots = session.state.slots.lock().unwrap();
            let id = agent.as_u64().unwrap();
            slots.outputs.get(&id).and_then(|m| m.get("out")).map(|v| v["packets"][0][1].clone())
        };
        wait_for(&|| output().is_some());
        assert_eq!(output().unwrap(), json!("A short summary."));
        let request = received.try_recv().unwrap();
        assert!(request.contains("Bearer sk-test-123") && request.contains("Summarize.") && request.contains("A long text."), "{request}");
        assert!(!session.document().to_string().contains("sk-test"), "the key is not in the document");
        assert!(!session.script_output().to_string().contains("sk-test"));
        assert!(!session.run("ai.account.list", json!({})).unwrap().to_string().contains("sk-test"));
    }

    #[test]
    fn table_boxes_read_a_file_then_filter_join_and_select() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let folder = std::env::temp_dir().join(format!("fc-tables-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("orders.xlsx");
        std::fs::write(&file, include_bytes!("capabilities/table/fixtures/orders.xlsx")).unwrap();
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let link = |from: &Value, to: &Value, input: &str| {
            session
                .run("link.create", json!({ "from": { "instance": from, "slot": "rows" }, "to": { "instance": to, "slot": input } }))
                .unwrap();
        };
        let set = |id: &Value, key: &str, value: Value| {
            session.run("prototype.property.set", json!({ "instanceId": id, "key": key, "value": value })).unwrap();
        };
        let (orders, filtered, stock, joined, chosen, view) = (
            place("table-file"), place("table-filter"), place("table-parse"), place("table-join"), place("table-select"), place("table"),
        );
        set(&orders, "file", json!(file.display().to_string()));
        set(&filtered, "conditions", json!("price > 100"));
        set(&stock, "content", json!("item;stock\nDesk;4\nChair;9"));
        set(&joined, "on", json!("item"));
        set(&joined, "type", json!("left"));
        set(&chosen, "columns", json!("item as Product\nstock"));
        link(&orders, &filtered, "rows");
        link(&filtered, &joined, "left");
        link(&stock, &joined, "right");
        link(&joined, &chosen, "rows");
        link(&chosen, &view, "rows");
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}", session.script_output());
        };
        // the file is read only after the user allows its folder
        wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
        let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
        session.run("permission.grant", json!({ "grant": grant })).unwrap();
        let rows = |id: &Value| {
            let slots = session.state.slots.lock().unwrap();
            slots.outputs.get(&id.as_u64().unwrap()).and_then(|m| m.get("rows")).cloned()
        };
        wait_for(&|| rows(&chosen) == Some(json!([{ "Product": "Desk", "stock": 4 }])));
        wait_for(&|| session.script_output().to_string().contains("\"Product\""));
        // a mistake shows on the box
        set(&filtered, "conditions", json!("cost > 1"));
        wait_for(&|| session.script_output().to_string().contains("no column 'cost'"));
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_table_file_inserts_updates_and_never_appends_twice() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let folder = std::env::temp_dir().join(format!("fc-upsert-e2e-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let data = folder.join("stock.csv");
        std::fs::write(&data, "item,qty,price\nDesk,2,10.50\n").unwrap();
        let file = folder.join("doc.fcx");
        let text = || std::fs::read_to_string(&data).unwrap();
        let wait_for = |session: &Session, what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}\n{}", text(), session.script_output());
        };
        let pending = |session: &Session| session.state.permissions.lock().unwrap().list().pending;
        let allow = |session: &Session, verb: &str| {
            wait_for(session, &|| pending(session).iter().any(|r| r.label.starts_with(verb)));
            let grant = pending(session).into_iter().find(|r| r.label.starts_with(verb)).unwrap().grant;
            session.run("permission.grant", json!({ "grant": grant })).unwrap();
        };
        // several refreshes of the box
        let settle = || std::thread::sleep(Duration::from_millis(3500));
        {
            let session = Session::open(None, Duration::from_secs(20)).unwrap();
            // grants of this test never reach the user's own file
            session.state.permissions.lock().unwrap().store = None;
            let place = |key: &str| {
                let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
                session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
            };
            let set = |id: &Value, key: &str, value: &str| {
                session.run("prototype.property.set", json!({ "instanceId": id, "key": key, "value": value })).unwrap();
            };
            let (source, target) = (place("table-parse"), place("table-file"));
            set(&source, "content", "item,qty\nDesk,5\nLamp,2");
            set(&target, "file", &data.display().to_string());
            set(&target, "key", "item");
            session.run("link.create", json!({ "from": { "instance": source, "slot": "rows" }, "to": { "instance": target, "slot": "records" } })).unwrap();
            allow(&session, "read files in");
            allow(&session, "write files in");
            // Desk is updated in the supplied column only, Lamp is added
            wait_for(&session, &|| text() == "item,qty,price\nDesk,5,10.50\nLamp,2,\n");
            set(&source, "content", "item,qty\nLamp,3");
            wait_for(&session, &|| text() == "item,qty,price\nDesk,5,10.50\nLamp,3,\n");
            // without a key: added once, however often the box runs
            set(&target, "key", "");
            set(&source, "content", "item,qty\nMug,1");
            let added = "item,qty,price\nDesk,5,10.50\nLamp,3,\nMug,1,\n";
            wait_for(&session, &|| text() == added);
            set(&source, "content", "item,qty\nMug,1\n");
            settle();
            assert_eq!(text(), added);
            wait_for(&session, &|| session.script_output().to_string().contains("wrote 1 new"));
            session.run("document.save", json!({ "path": file.display().to_string() })).unwrap();
        }
        let added = text();
        let session = Session::open(file.to_str(), Duration::from_secs(20)).unwrap();
        session.state.permissions.lock().unwrap().store = None;
        allow(&session, "read files in");
        wait_for(&session, &|| session.script_output().to_string().contains("3 rows") || session.script_output().to_string().contains("4 rows"));
        settle();
        assert_eq!(text(), added, "opening the document writes nothing");
        assert!(!pending(&session).iter().any(|r| r.label.starts_with("write")), "no write was even tried");
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn mapped_json_rows_reach_a_file_a_table_and_csv_text() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let folder = std::env::temp_dir().join(format!("fc-mapper-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let data = folder.join("orders.csv");
        std::fs::write(&data, "Order,Name,Currency\n").unwrap();
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        // grants of this test never reach the user's own file
        session.state.permissions.lock().unwrap().store = None;
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let set = |id: &Value, key: &str, value: &str| {
            session.run("prototype.property.set", json!({ "instanceId": id, "key": key, "value": value })).unwrap();
        };
        let (mapper, file, view) = (place("json-table"), place("table-file"), place("table"));
        set(&mapper, "content", r#"{"cur":"EUR","list":[{"id":7,"who":{"name":"Ana, A."}},{"id":8}]}"#);
        set(&mapper, "rows", "list");
        set(&mapper, "columns", "Order = id\nName = who.name\nCurrency = $.cur");
        set(&file, "file", &data.display().to_string());
        set(&file, "key", "Order");
        for (to, slot) in [(&file, "records"), (&view, "rows")] {
            session.run("link.create", json!({ "from": { "instance": mapper, "slot": "rows" }, "to": { "instance": to, "slot": slot } })).unwrap();
        }
        let output = |id: &Value, key: &str| {
            let slots = session.state.slots.lock().unwrap();
            slots.outputs.get(&id.as_u64().unwrap()).and_then(|m| m.get(key)).cloned()
        };
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                let pending = session.state.permissions.lock().unwrap().list().pending;
                if let Some(request) = pending.first() {
                    session.run("permission.grant", json!({ "grant": request.grant })).unwrap();
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}\n{:?}", session.script_output(), session.state.slots.lock().unwrap().outputs);
        };
        wait_for(&|| output(&mapper, "csv") == Some(json!("Order,Name,Currency\n7,\"Ana, A.\",EUR\n8,,EUR\n")));
        assert_eq!(output(&mapper, "headers"), Some(json!(["Order", "Name", "Currency"])));
        wait_for(&|| session.script_output().as_array().is_some_and(|all| all.iter().any(|s| s["instance_id"] == view && s["draw"].to_string().contains("Ana, A."))));
        wait_for(&|| std::fs::read_to_string(&data).unwrap().contains("Ana"));
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn json_is_composed_from_several_inputs_and_wrapped() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        session.state.permissions.lock().unwrap().store = None;
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let set = |id: &Value, key: &str, value: &str| {
            session.run("prototype.property.set", json!({ "instanceId": id, "key": key, "value": value })).unwrap();
        };
        let link = |from: &Value, out: &str, to: &Value, into: &str| {
            session.run("link.create", json!({ "from": { "instance": from, "slot": out }, "to": { "instance": to, "slot": into } })).unwrap();
        };
        // six sources, more than the four ports of the stream boxes
        let composer = place("json-compose");
        for (n, port) in ["a", "b", "c", "d", "e", "f"].iter().enumerate() {
            let source = place("json-table");
            set(&source, "content", &format!(r#"[{{"n":{n}}}]"#));
            set(&source, "rows", "");
            link(&source, "rows", &composer, port);
        }
        let wrapper = place("json-wrap");
        set(&composer, "places", "order.first = a[0].n\nitems[] = b[0]\nitems[] = f[0].n\nrest.c = c\ngone = d.nope\nlast = e[0].n");
        set(&wrapper, "template", r#"{"v":1,"payload":"{{input}}","first":"{{input.order.first}}"}"#);
        link(&composer, "json", &wrapper, "in");
        let output = |id: &Value| {
            let slots = session.state.slots.lock().unwrap();
            slots.outputs.get(&id.as_u64().unwrap()).and_then(|m| m.get("json")).cloned()
        };
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}\n{:?}", session.script_output(), session.state.slots.lock().unwrap().outputs);
        };
        let composed = json!({ "order": { "first": 0 }, "items": [{ "n": 1 }, 5], "rest": { "c": [{ "n": 2 }] }, "last": 4 });
        wait_for(&|| output(&composer) == Some(composed.clone()));
        wait_for(&|| output(&wrapper) == Some(json!({ "v": 1, "payload": composed, "first": 0 })));
        assert!(session.script_output().to_string().contains("missing: gone"));
        set(&wrapper, "template", "{broken");
        wait_for(&|| output(&wrapper) == Some(Value::Null) && session.script_output().to_string().contains("not JSON"));
    }

    #[test]
    fn two_lists_make_a_record() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        session.state.permissions.lock().unwrap().store = None;
        let prototype = session.run("prototype.library.import", json!({ "key": "make-record" })).unwrap()["prototypeId"].clone();
        let id = session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone();
        let give = |slot: &str, value: Value| {
            session.run("prototype.slot.set", json!({ "instanceId": id, "key": slot, "value": value })).unwrap();
        };
        let wait_for = |record: Value, card: &str| {
            let output = || session.state.slots.lock().unwrap().outputs.get(&id.as_u64().unwrap()).and_then(|m| m.get("record")).cloned();
            let deadline = Instant::now() + Duration::from_secs(20);
            let ready = || output() == Some(record.clone()) && session.script_output().to_string().contains(card);
            while !ready() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(ready(), "{:?} {}", output(), session.script_output());
        };
        give("keys", json!(["a", "b", "c"]));
        give("values", json!([1, 2, 3]));
        wait_for(json!({ "a": 1, "b": 2, "c": 3 }), "3 pairs");
        give("keys", json!(["a", "a", "b", "c"]));
        wait_for(json!({ "a": 2, "b": 3 }), "unpaired: 1 keys, 0 values");
        give("values", json!("nope"));
        wait_for(Value::Null, "not a list: values");
    }

    #[test]
    fn tables_give_objects_lists_and_headers() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let folder = std::env::temp_dir().join(format!("fc-shapes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let data = folder.join("shop.csv");
        std::fs::write(&data, "item,qty,price,2024\nbread,2,3.5,\nmilk,6\n").unwrap();
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        session.state.permissions.lock().unwrap().store = None;
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let (file, text) = (place("table-file"), place("csv-json"));
        for (id, key, value) in [(&file, "file", data.display().to_string()), (&text, "content", "bread;2;3.5\nmilk;;1.2".into())] {
            session.run("prototype.property.set", json!({ "instanceId": id, "key": key, "value": value })).unwrap();
        }
        session.run("prototype.property.set", json!({ "instanceId": text, "key": "header", "value": false })).unwrap();
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}\n{:?}", session.script_output(), session.state.slots.lock().unwrap().outputs);
        };
        wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
        let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
        session.run("permission.grant", json!({ "grant": grant })).unwrap();
        let output = |id: &Value, key: &str| {
            let slots = session.state.slots.lock().unwrap();
            slots.outputs.get(&id.as_u64().unwrap()).and_then(|m| m.get(key)).cloned()
        };
        wait_for(&|| output(&file, "lists") == Some(json!([["bread", 2, 3.5, null], ["milk", 6, null, null]])));
        wait_for(&|| output(&file, "headers") == Some(json!(["item", "qty", "price", "2024"])));
        assert_eq!(output(&file, "json"), output(&file, "rows"));
        assert_eq!(output(&file, "json").unwrap()[0], json!({ "item": "bread", "qty": 2, "price": 3.5, "2024": null }));
        wait_for(&|| output(&text, "lists") == Some(json!([["bread", 2, 3.5], ["milk", null, 1.2]])));
        assert_eq!(output(&text, "headers"), Some(json!(["column 1", "column 2", "column 3"])));
        assert_eq!(output(&text, "json").unwrap()[1], json!({ "column 1": "milk", "column 2": null, "column 3": 1.2 }));
        std::fs::remove_dir_all(folder).ok();
    }

    /// Stands in for Claude: the first answer pauses, as a search may.
    fn stand_in_claude() -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (sent, received) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let read = stream.read(&mut buffer).unwrap();
                    request.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&request);
                    let Some(end) = text.find("\r\n\r\n") else { continue };
                    let length: usize = text
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                        .unwrap_or(0);
                    if read == 0 || request.len() >= end + 4 + length {
                        break;
                    }
                }
                sent.send(String::from_utf8_lossy(&request).into_owned()).unwrap();
                let body = if n == 0 {
                    r#"{"model":"m","stop_reason":"pause_turn","content":[{"type":"server_tool_use","id":"s1","name":"web_search","input":{}}]}"#.to_string()
                } else {
                    format!(r#"{{"model":"m","stop_reason":"end_turn","content":[{{"type":"web_search_tool_result"}},{{"type":"text","text":"Menu {n}"}}]}}"#)
                };
                write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (address, received)
    }

    #[test]
    fn a_scheduled_agent_keeps_its_answer_in_the_file_and_asks_again_only_on_request() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let (address, received) = stand_in_claude();
        let path = std::env::temp_dir().join(format!("fc-agent-{}.fcx", std::process::id()));
        let open = |file: Option<&str>| {
            let session = Session::open(file, Duration::from_secs(20)).unwrap();
            // never the real user's account file
            session.state.ai.lock().unwrap().store = None;
            session
                .run("ai.account.save", json!({ "name": "test", "provider": "anthropic", "baseUrl": address, "key": "sk-test-123" }))
                .unwrap();
            session
        };
        let output = |session: &Session, id: &Value| {
            let slots = session.state.slots.lock().unwrap();
            let id = id.as_u64().unwrap();
            slots.outputs.get(&id).and_then(|m| m.get("out")).and_then(|v| v["packets"].as_array()?.last().map(|p| p[1].clone()))
        };
        let wait_for = |session: &Session, what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}", session.script_output());
        };
        let agent = {
            let session = open(None);
            let prototype = session.run("prototype.library.import", json!({ "key": "ai-agent" })).unwrap()["prototypeId"].clone();
            let agent = session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone();
            for (key, value) in [("every", json!(7)), ("search", json!(true))] {
                session.run("prototype.property.set", json!({ "instanceId": agent, "key": key, "value": value })).unwrap();
            }
            session.run("prototype.slot.set", json!({ "instanceId": agent, "key": "in", "value": "family of four" })).unwrap();
            wait_for(&session, &|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
            let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
            session.run("permission.grant", json!({ "grant": grant })).unwrap();
            wait_for(&session, &|| output(&session, &agent) == Some(json!("Menu 1")));
            // a paused search is taken up again, with what it had said
            let first = received.try_recv().unwrap();
            assert!(first.contains("web_search_20260209"), "{first}");
            assert!(received.try_recv().unwrap().contains("server_tool_use"));
            // another input does not spend money before the schedule or the button
            session.run("prototype.slot.set", json!({ "instanceId": agent, "key": "in", "value": "family of five" })).unwrap();
            wait_for(&session, &|| session.script_output().to_string().contains("press Run now"));
            assert!(received.try_recv().is_err());
            session.run("document.save", json!({ "path": path.display().to_string() })).unwrap();
            agent
        };
        // reopened: the answer is there and nothing is sent
        let session = open(path.to_str());
        wait_for(&session, &|| output(&session, &agent) == Some(json!("Menu 1")));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(received.try_recv().is_err());
        let pressed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        session.run("prototype.property.set", json!({ "instanceId": agent, "key": "run", "value": pressed })).unwrap();
        wait_for(&session, &|| !session.state.permissions.lock().unwrap().list().pending.is_empty() || output(&session, &agent) == Some(json!("Menu 2")));
        let pending = session.state.permissions.lock().unwrap().list().pending.first().map(|p| p.grant.clone());
        if let Some(grant) = pending {
            session.run("permission.grant", json!({ "grant": grant })).unwrap();
        }
        wait_for(&session, &|| output(&session, &agent) == Some(json!("Menu 2")));
        assert!(received.try_recv().unwrap().contains("family of five"));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn fuel_prices_are_fetched_with_the_users_key_and_not_saved() {
        use std::io::Read;
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let (sent, received) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let n = stream.read(&mut buffer).unwrap();
                    request.extend_from_slice(&buffer[..n]);
                    if n == 0 || String::from_utf8_lossy(&request).contains("locationRestriction") {
                        break;
                    }
                }
                sent.send(String::from_utf8_lossy(&request).into_owned()).unwrap();
                let station = |name: &str, units: &str, nanos: u64, currency: &str| {
                    json!({ "displayName": { "text": name }, "location": { "latitude": 46.78, "longitude": 23.59 },
                        "fuelOptions": { "fuelPrices": [{ "type": "SP95", "updateTime": "2026-11-29T10:00:00Z",
                            "price": { "currencyCode": currency, "units": units, "nanos": nanos } }] } })
                };
                let body = json!({ "places": [
                    station("Dear", "7", 900000000, "RON"), station("Cheap", "7", 100000000, "RON"),
                    station("Middle", "7", 400000000, "RON"), station("Abroad", "1", 0, "EUR"),
                    { "displayName": { "text": "Silent" } },
                ] }).to_string();
                write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        // never the real user's key file
        session.state.keys.lock().unwrap().store = None;
        session
            .run("apikey.save", json!({ "name": "places", "host": format!("http://{host}"), "header": "X-Goog-Api-Key", "key": "gk-secret" }))
            .unwrap();
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let (here, fuel, chart, table) = (place("location"), place("fuel-prices"), place("bar-chart"), place("table"));
        let set = |id: &Value, key: &str, value: Value| {
            session.run("prototype.property.set", json!({ "instanceId": id, "key": key, "value": value })).unwrap();
        };
        set(&fuel, "service", json!(format!("http://{host}/v1/places:searchNearby")));
        set(&chart, "field", json!("price"));
        set(&chart, "name", json!("station"));
        set(&chart, "median", json!(true));
        set(&table, "note", json!("Google Maps"));
        for (from, out, to, input) in [(&here, "location", &fuel, "location"), (&fuel, "rows", &chart, "values"), (&fuel, "rows", &table, "rows")] {
            session.run("link.create", json!({ "from": { "instance": from, "slot": out }, "to": { "instance": to, "slot": input } })).unwrap();
        }
        set(&here, "location", json!({ "name": "Cluj", "lat": 46.77, "lon": 23.59 }));
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(25);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}", session.script_output());
        };
        // two permissions: reaching the host, then using the key
        for _ in 0..2 {
            wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
            assert!(received.try_recv().is_err(), "nothing is sent before both are allowed");
            let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
            session.run("permission.grant", json!({ "grant": grant })).unwrap();
        }
        wait_for(&|| session.script_output().to_string().contains("median 7.4"));
        let request = received.try_recv().unwrap();
        assert!(request.contains("x-goog-api-key: gk-secret") && request.contains("gas_station"), "{request}");
        let rows = {
            let slots = session.state.slots.lock().unwrap();
            slots.outputs[&fuel.as_u64().unwrap()]["rows"].clone()
        };
        let names: Vec<_> = rows.as_array().unwrap().iter().map(|r| r["station"].as_str().unwrap()).collect();
        assert_eq!(names, ["Cheap", "Middle", "Dear"], "one currency, cheapest first");
        let shown = session.script_output().to_string();
        assert!(shown.contains("Google Maps") && !shown.contains("gk-secret"));
        let kept = std::env::temp_dir().join(format!("fc-fuel-{}.fcx", std::process::id()));
        session.run("document.save", json!({ "path": kept.display().to_string() })).unwrap();
        let saved = std::fs::read_to_string(&kept).unwrap();
        std::fs::remove_file(kept).ok();
        // the fuel box's results are not stored (the tables it feeds keep none either)
        assert!(!saved.contains("gk-secret") && !saved.contains("Cheap"), "{saved}");
    }

    /// A tiny SMTP server that reports each message it takes.
    fn stand_in_outbox() -> (u16, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sent, received) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut write = stream.unwrap();
                let mut read = BufReader::new(write.try_clone().unwrap());
                write.write_all(b"220 stand-in ready\r\n").unwrap();
                let (mut envelope, mut data) = (String::new(), false);
                loop {
                    let mut line = String::new();
                    if read.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let reply: &[u8] = if data {
                        if line != ".\r\n" {
                            envelope.push_str(&line);
                            continue;
                        }
                        data = false;
                        sent.send(std::mem::take(&mut envelope)).unwrap();
                        b"250 taken\r\n"
                    } else if line.starts_with("EHLO") {
                        b"250-stand-in\r\n250 AUTH PLAIN LOGIN\r\n"
                    } else if line.starts_with("AUTH") {
                        b"235 in\r\n"
                    } else if line.starts_with("DATA") {
                        data = true;
                        b"354 go on\r\n"
                    } else if line.starts_with("QUIT") {
                        b"221 bye\r\n"
                    } else {
                        envelope.push_str(&line);
                        b"250 ok\r\n"
                    };
                    write.write_all(reply).unwrap();
                }
            }
        });
        (port, received)
    }

    #[test]
    fn the_send_box_asks_for_the_recipients_then_mails_a_calendar_once() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let (port, received) = stand_in_outbox();
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        // never the real user's account file
        session.state.mail.lock().unwrap().store = None;
        session
            .run("mail.account.save", json!({ "name": "test", "host": "127.0.0.1", "user": "me@example.com", "password": "pw-secret", "smtpPort": port }))
            .unwrap();
        let prototype = session.run("prototype.library.import", json!({ "key": "send-email" })).unwrap()["prototypeId"].clone();
        let send = session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone();
        let set = |key: &str, value: Value| {
            session.run("prototype.property.set", json!({ "instanceId": send, "key": key, "value": value })).unwrap();
        };
        let slot = |key: &str, value: Value| {
            session.run("prototype.slot.set", json!({ "instanceId": send, "key": key, "value": value })).unwrap();
        };
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}", session.script_output());
        };
        set("to", json!("ana@example.com, ben@example.com"));
        set("subject", json!("Menu"));
        slot("text", json!("The menu of the week"));
        slot("events", json!([{ "start": "2026-12-07T08:00", "title": "Breakfast: porridge" }]));
        // a file, as a report object puts it out ("%PDF-1.4 x")
        slot("files", json!({ "name": "week.pdf", "type": "application/pdf", "base64": "JVBERi0xLjQgeA==" }));
        // nothing leaves by itself unless that is chosen
        wait_for(&|| session.script_output().to_string().contains("press Send now"));
        std::thread::sleep(Duration::from_millis(4500));
        assert!(session.state.permissions.lock().unwrap().list().pending.is_empty());
        set("run", json!(1000));
        wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
        assert!(received.try_recv().is_err());
        let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
        assert!(serde_json::to_string(&grant).unwrap().contains("ana@example.com, ben@example.com"));
        session.run("permission.grant", json!({ "grant": grant })).unwrap();
        wait_for(&|| session.script_output().to_string().contains("sent to ana@example.com"));
        let message = received.try_recv().unwrap();
        for part in ["RCPT TO:<ana@example.com>", "RCPT TO:<ben@example.com>", "Subject: Menu", "The menu of the week", "text/calendar", "SUMMARY:Breakfast: porridge", "week.pdf", "application/pdf", "%PDF-1.4 x"] {
            assert!(message.to_lowercase().contains(&part.to_lowercase()), "{part} in {message}");
        }
        std::thread::sleep(Duration::from_millis(2500));
        assert!(received.try_recv().is_err(), "once for one press");
        // other recipients are asked about again
        set("to", json!("eve@example.org"));
        set("run", json!(2000));
        wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
        assert!(received.try_recv().is_err());
        assert!(!session.document().to_string().contains("pw-secret"));
    }

    /// Opening a document of an old release upgrades its boxes; that must not
    /// send, ask, make or write anything by itself (D-064).
    #[test]
    fn upgraded_old_documents_do_nothing_by_themselves() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        for name in ["v0.15.0-send", "v0.22.0-effects", "v0.28.0-controls"] {
            let folder = std::env::temp_dir().join(format!("fc-old-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let csv = folder.join("stock.csv");
            std::fs::write(&csv, "item,qty\ndesk,2\n").unwrap();
            let old = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("src/prototypes/fixtures/{name}.fcx"));
            let file = folder.join("doc.fcx");
            std::fs::write(&file, std::fs::read_to_string(old).unwrap().replace("@CSV@", csv.to_str().unwrap())).unwrap();
            let saved = std::fs::read(&file).unwrap();

            let session = Session::open(Some(file.to_str().unwrap()), Duration::from_secs(20)).unwrap();
            let memories = |s: &Session| s.document()["instances"].as_array().unwrap().iter().map(|i| i["memory"].clone()).collect::<Vec<_>>();
            let before = memories(&session);
            // let the table be read, as a user who allowed it before would
            let deadline = Instant::now() + Duration::from_secs(10);
            while session.state.permissions.lock().unwrap().list().pending.is_empty() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            let asked = session.state.permissions.lock().unwrap().list().pending.clone();
            assert_eq!(asked.len(), 1, "only the table file is asked about: {asked:?}");
            assert!(asked[0].label.starts_with("read files in"), "{asked:?}");
            // upgrading is not a change of the user's (granting a permission
            // below keeps results in the document, which is)
            assert!(!session.state.history.lock().unwrap().unsaved() && !session.state.history.lock().unwrap().can_undo(), "{name}");
            session.run("permission.grant", json!({ "grant": asked[0].grant })).unwrap();
            // longer than the waits of the boxes that act by themselves
            std::thread::sleep(Duration::from_millis(7000));
            let output = session.script_output().to_string();
            let mut shows = vec!["sent to ana@example.com", "desk"];
            if name != "v0.15.0-send" {
                shows.extend(["saved answer of", "saved words", "kept.pdf"]);
            }
            for text in shows {
                assert!(output.contains(text), "{name} {text}: {output}");
            }
            for text in ["name a mail account", "name an AI account", "sending", "about to"] {
                assert!(!output.contains(text), "{name} {text}: {output}");
            }
            let pending = session.state.permissions.lock().unwrap().list().pending.clone();
            assert!(pending.is_empty(), "{name}: {pending:?}");
            assert_eq!(memories(&session), before, "{name}");
            assert_eq!(std::fs::read_to_string(&csv).unwrap(), "item,qty\ndesk,2\n");
            assert_eq!(std::fs::read(&file).unwrap(), saved, "the file itself is not rewritten");
            std::fs::remove_dir_all(folder).ok();
        }
    }

    /// Many buttons and switches, and toggle inputs read by level (D-065).
    #[test]
    fn multiplied_buttons_switches_and_level_inputs() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        let place = |key: &str| {
            let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
            session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
        };
        let set = |id: &Value, key: &str, value: Value| {
            session.run("prototype.property.set", json!({ "instanceId": id, "key": key, "value": value })).unwrap();
        };
        let link = |from: &Value, out: &str, to: &Value, input: &str| {
            session.run("link.create", json!({ "from": { "instance": from, "slot": out }, "to": { "instance": to, "slot": input } })).map(|_| ())
        };
        let latest = |id: &Value, slot: &str| {
            let slots = session.state.slots.lock().unwrap();
            let v = slots.outputs.get(&id.as_u64().unwrap())?.get(slot)?.clone();
            Some(v["packets"].as_array().and_then(|p| p.last()).map(|p| p[1].clone()).unwrap_or(v))
        };
        let (switches, button, ticker) = (place("switch"), place("push-button"), place("interval"));
        set(&ticker, "every", json!(100));
        assert!(link(&switches, "g", &ticker, "running").is_err(), "only two so far");
        set(&switches, "count", json!(40));
        set(&button, "count", json!(30));
        set(&switches, "more", json!("g,an"));
        // forty switches, the seventh and the fortieth on
        assert!(wait_until(&|| latest(&switches, "an") == Some(json!(true))), "{}", session.script_output());
        assert!(wait_until(&|| latest(&switches, "g") == Some(json!(true)) && latest(&switches, "f") == Some(json!(false))));
        // thirty buttons: only the pushed one counts
        assert!(wait_until(&|| latest(&button, "pulse30") == Some(json!(0))), "{}", session.script_output());
        set(&button, "which", json!(30));
        set(&button, "press", json!(1000));
        assert!(wait_until(&|| latest(&button, "pulse30") == Some(json!(1))));
        assert_eq!(latest(&button, "pulse"), Some(json!(0)));
        // the level of an input rules the property, and unfed it does not
        let ticks = || latest(&ticker, "out").and_then(|v| v.as_u64());
        assert!(wait_until(&|| ticks().is_some()));
        link(&switches, "a", &ticker, "running").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        let stopped = ticks();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(ticks(), stopped, "switch a is off, though the box says running");
        set(&switches, "a", json!(true));
        assert!(wait_until(&|| ticks() > stopped));
        // a switch fed by a switch follows it
        link(&switches, "g", &switches, "set_a").expect_err("not to itself");
        let other = place("switch");
        link(&switches, "g", &other, "set_b").unwrap();
        assert!(wait_until(&|| latest(&other, "b") == Some(json!(true))), "{}", session.script_output());
    }

    /// Stands in for a provider: its token address and its mail interface.
    fn stand_in_provider() -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (sent, received) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let n = stream.read(&mut buffer).unwrap();
                    request.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&request);
                    let Some(end) = text.find("\r\n\r\n") else { continue };
                    let length: usize = text
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                        .unwrap_or(0);
                    if n == 0 || request.len() >= end + 4 + length {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                sent.send(request.clone()).unwrap();
                let line = request.lines().next().unwrap().to_string();
                let mail = "From: Ana <ana@example.com>\r\nSubject: Quarterly figures\r\n\r\nThe figures are ready.\r\n";
                let body = if line.starts_with("POST /token") {
                    json!({ "access_token": "at-secret", "refresh_token": "rt-secret", "expires_in": 3600 }).to_string()
                } else if line.contains("/users/me/profile") {
                    json!({ "emailAddress": "me@gmail.example" }).to_string()
                } else if line.contains("/me/mailFolders/inbox/messages") {
                    json!({ "value": [{ "id": "AAMk1", "subject": "Quarterly figures", "isRead": false, "receivedDateTime": "2026-11-30T08:00:00Z",
                        "from": { "emailAddress": { "name": "Ana", "address": "ana@example.com" } }, "toRecipients": [], "body": { "content": "The figures are ready." } }] }).to_string()
                } else if line.contains("/v1.0/me/sendMail") {
                    String::new()
                } else if line.contains("/v1.0/me") {
                    json!({ "mail": "me@outlook.example" }).to_string()
                } else if line.contains("/messages/send") {
                    json!({ "id": "sent1" }).to_string()
                } else if line.contains("/messages/abc") {
                    use base64::Engine;
                    json!({ "labelIds": ["INBOX", "UNREAD"], "raw": base64::engine::general_purpose::URL_SAFE.encode(mail) }).to_string()
                } else {
                    json!({ "messages": [{ "id": "abc" }] }).to_string()
                };
                let status = if line.contains("sendMail") { "202 Accepted" } else { "200 OK" };
                write!(stream, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (base, received)
    }

    #[test]
    fn signed_in_accounts_read_and_send_through_their_provider() {
        use std::io::Read;
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        for (provider, user) in [("google", "me@gmail.example"), ("microsoft", "me@outlook.example")] {
            let (base, received) = stand_in_provider();
            let session = Session::open(None, Duration::from_secs(20)).unwrap();
            // never the real user's account file
            session.state.mail.lock().unwrap().store = None;
            session
                .run("mail.account.save", json!({ "name": "work", "provider": provider, "clientId": "client-1", "clientSecret": "cs-secret" }))
                .unwrap();
            session.state.mail.lock().unwrap().update("work", |a| a.service = Some(base.clone())).unwrap();
            let url = session.run("mail.account.signin", json!({ "name": "work" })).unwrap()["url"].as_str().unwrap().to_string();
            let url = url::Url::parse(&url).unwrap();
            let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
            let back = url::Url::parse(&query["redirect_uri"]).unwrap();
            let visit = |path: String| {
                let mut stream = std::net::TcpStream::connect(("127.0.0.1", back.port().unwrap())).unwrap();
                write!(stream, "GET {path} HTTP/1.1\r\nhost: localhost\r\n\r\n").unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).unwrap();
                answer
            };
            // a request without the right state changes nothing
            assert!(visit("/?code=evil&state=wrong".into()).starts_with("HTTP/1.1 404"));
            assert!(visit(format!("/?code=the-code&state={}", query["state"])).contains("Signed in"));
            let listed = || session.run("mail.account.list", json!({})).unwrap();
            let wait_for = |what: &dyn Fn() -> bool| {
                let deadline = Instant::now() + Duration::from_secs(20);
                while !what() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                }
                assert!(what(), "{provider}: {} {}", listed(), session.script_output());
            };
            wait_for(&|| listed()[0]["signedIn"] == true);
            assert_eq!(listed()[0]["user"], user);
            assert!(!listed().to_string().contains("secret"), "{}", listed());
            let exchange = received.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(exchange.contains("code=the-code") && exchange.contains("code_verifier="), "{exchange}");
            assert_eq!(exchange.contains("client_secret=cs-secret"), provider == "google");

            let place = |key: &str| {
                let prototype = session.run("prototype.library.import", json!({ "key": key })).unwrap()["prototypeId"].clone();
                session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone()
            };
            let allow = || {
                wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
                let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
                session.run("permission.grant", json!({ "grant": grant })).unwrap();
            };
            place("email");
            allow();
            wait_for(&|| session.script_output().to_string().contains("Quarterly figures"));
            let send = place("send-email");
            session.run("prototype.slot.set", json!({ "instanceId": send, "key": "text", "value": "The list" })).unwrap();
            session.run("prototype.property.set", json!({ "instanceId": send, "key": "to", "value": "ben@example.com" })).unwrap();
            session.run("prototype.property.set", json!({ "instanceId": send, "key": "run", "value": 1000 })).unwrap();
            allow();
            wait_for(&|| session.script_output().to_string().contains("sent to ben@example.com"));
            let requests: Vec<String> = received.try_iter().collect();
            let all = requests.join("\n");
            assert!(all.contains("Bearer at-secret"), "{all}");
            let sent = requests.iter().find(|r| r.contains("/messages/send") || r.contains("/sendMail")).unwrap();
            if provider == "google" {
                assert!(sent.contains("\"raw\""), "{sent}");
            } else {
                assert!(sent.contains("ben@example.com") && sent.contains("The list"), "{sent}");
            }
            let document = session.document().to_string();
            assert!(!document.contains("secret") && !session.script_output().to_string().contains("-secret"));
        }
    }

    /// A tiny IMAP server for one mailbox with one message.
    fn stand_in_mailbox() -> (u16, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Read};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sent, received) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut write = stream.unwrap();
                let mut read = BufReader::new(write.try_clone().unwrap());
                write.write_all(b"* OK stand-in ready\r\n").unwrap();
                let mut command = String::new();
                loop {
                    let mut line = String::new();
                    if read.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let literal = line.trim_end().strip_suffix('}').and_then(|l| l.rsplit_once('{')).and_then(|(_, n)| n.parse::<usize>().ok());
                    command.push_str(&line);
                    if let Some(n) = literal {
                        write.write_all(b"+ go on\r\n").unwrap();
                        let mut data = vec![0; n];
                        read.read_exact(&mut data).unwrap();
                        command.push_str(&String::from_utf8_lossy(&data));
                        continue;
                    }
                    let tag = command.split(' ').next().unwrap().to_string();
                    sent.send(command.clone()).ok();
                    if command.contains("UID SEARCH") {
                        write.write_all(b"* SEARCH 7\r\n").unwrap();
                    } else if command.contains("UID FETCH") {
                        let mail = "From: Ana <ana@example.com>\r\nSubject: Quarterly figures\r\n\r\nThe figures are ready.\r\n";
                        write!(write, "* 1 FETCH (UID 7 FLAGS () BODY[]<0> {{{}}}\r\n{mail})\r\n", mail.len()).unwrap();
                    }
                    write!(write, "{tag} OK done\r\n").unwrap();
                    command.clear();
                }
            }
        });
        (port, received)
    }

    #[test]
    fn the_email_box_asks_permission_then_emits_the_matching_set() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping: bun not available");
            return;
        }
        let (port, received) = stand_in_mailbox();
        let session = Session::open(None, Duration::from_secs(20)).unwrap();
        // never the real user's account file
        session.state.mail.lock().unwrap().store = None;
        session
            .run("mail.account.save", json!({ "name": "test", "host": "127.0.0.1", "port": port, "user": "me", "password": "pw-secret" }))
            .unwrap();
        let prototype = session.run("prototype.library.import", json!({ "key": "email" })).unwrap()["prototypeId"].clone();
        let mailbox = session.run("prototype.instantiate", json!({ "id": prototype, "x": 0, "y": 0 })).unwrap()["id"].clone();
        session.run("prototype.property.set", json!({ "instanceId": mailbox, "key": "subject", "value": "figures" })).unwrap();
        let wait_for = |what: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !what() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(what(), "{}", session.script_output());
        };
        wait_for(&|| !session.state.permissions.lock().unwrap().list().pending.is_empty());
        assert!(received.try_recv().is_err(), "nothing is read before the user allows it");
        let grant = session.state.permissions.lock().unwrap().list().pending[0].grant.clone();
        session.run("permission.grant", json!({ "grant": grant })).unwrap();
        let set = || {
            let slots = session.state.slots.lock().unwrap();
            let id = mailbox.as_u64().unwrap();
            let packets = slots.outputs.get(&id).and_then(|m| m.get("messages")).and_then(|v| v["packets"].as_array());
            packets.and_then(|p| p.last()).map(|p| p[1].clone())
        };
        wait_for(&|| set().is_some_and(|s| s.as_array().is_some_and(|a| !a.is_empty())));
        let messages = set().unwrap();
        assert_eq!(messages[0]["subject"], "Quarterly figures");
        assert_eq!(messages[0]["text"], "The figures are ready.");
        assert_eq!(messages[0]["unread"], true);
        let commands: String = received.try_iter().collect();
        for expected in ["LOGIN {2}", "pw-secret", "EXAMINE", "SUBJECT {7}", "figures", "UNSEEN", "SINCE ", "BODY.PEEK[]"] {
            assert!(commands.contains(expected), "{expected} in {commands}");
        }
        assert!(!commands.contains("SELECT") && !commands.contains("STORE"), "read only");
        assert!(!session.document().to_string().contains("pw-secret"));
        assert!(!session.script_output().to_string().contains("pw-secret"));
    }

    #[test]
    fn mcp_lists_calls_and_refuses_permissions() {
        let session = Session::open(None, Duration::from_millis(200)).unwrap();
        let requests = [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "run_command",
                    "arguments": { "id": "entity.create.rect", "args": { "x": 1, "y": 2, "w": 3, "h": 4 } } } }),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "run_command",
                    "arguments": { "id": "permission.grant", "args": { "grant": { "kind": "net", "host": "x:80" } } } } }),
            json!({ "jsonrpc": "2.0", "id": 5, "method": "nope" }),
        ];
        let input: String = requests.iter().map(|r| format!("{r}\n")).collect::<String>() + "not json\n";
        let mut output = Vec::new();
        serve(&session, input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(replies.len(), 6, "the notification gets no reply");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 4);
        assert_eq!(replies[2]["result"]["isError"], false);
        assert_eq!(session.document()["entities"].as_array().unwrap().len(), 1);
        assert_eq!(replies[3]["result"]["isError"], true);
        assert!(session.state.permissions.lock().unwrap().list().granted.is_empty());
        assert_eq!(replies[4]["error"]["code"], -32601);
        assert_eq!(replies[5]["error"]["code"], -32700);
    }
}
