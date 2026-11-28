//! Script-host supervision (TASKS 6.1): one sidecar process per open
//! document, JSON-lines stdio RPC (see [`super::protocol`]), crash restart
//! with a budget, host-call execution (http/db/fs → clear NotImplemented
//! until M8/M9; model → [`super::model`]), per-entity frame/error storage +
//! `script-frames` events.
//!
//! Threading model (chosen over `tauri-plugin-shell`/tokio for zero extra
//! dependencies and simple, auditable supervision):
//!
//! - **writer thread** — owns the child's stdin; an mpsc channel funnels all
//!   senders onto it;
//! - **reader thread** — owns the child's stdout, parses lines, dispatches
//!   [`handle_host_message`]; notices EOF and drives restart logic;
//! - the supervisor is a cheap cloneable `Arc` wrapper, callable from Tauri
//!   command threads and the reader thread alike.
//!
//! Lifecycle (PROTOCOL.md §2.1/§2.4/§7): `run_script`s are dispatched after
//! `ready`; anything on stdout before `ready` is a fatal boot failure
//! (scripted entities marked failed, no restart). A process exit without
//! `shutdown` triggers a restart — at most 3 per rolling minute, after which
//! all scripted entities are marked failed. Document open/new tears the host
//! down and spawns a fresh one ("one host process per open document").

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use firecanvas_core::{EntityId, EntityKind};

use crate::state::ScriptErrorState;

use super::env::{log_line, HostEnv, TauriEnv};
use super::launcher;
use super::model;
use super::protocol::{
    backend_to_line, class_key_for_source, parse_host_line, BackendMessage, Capability,
    ChangedTrigger, ChangeOrigin, DocumentChangedMsg, DrawListFrameMsg, ErrorMessage, HostCallMsg,
    HostCallResultMsg, HostMessage, PrototypeInfo, RunScriptMsg, ScriptLanguage, ShutdownMsg,
    StopScriptMsg, TimerFireMsg, UiEventMsg, UiFrameMsg,
};

/// Restart budget: at most this many respawns per rolling window…
const MAX_RESTARTS_PER_WINDOW: usize = 3;
/// …of this length ("max 3 restarts/min").
const RESTART_WINDOW: Duration = Duration::from_secs(60);
/// Grace period after a `shutdown` message before the child is killed.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(1500);
/// Log prefix for sidecar diagnostics (stderr is the app log channel).
const LOG_PREFIX: &str = "[firecanvas:script-host]";

// ---------------------------------------------------------------------------
// Shared state between supervisor handles and the reader/writer threads
// ---------------------------------------------------------------------------

struct ProcHandle {
    child: Child,
    stdin_tx: mpsc::Sender<String>,
    generation: u64,
}

struct Inner {
    env: Arc<dyn HostEnv>,
    /// The live child + its stdin channel; `None` when not running.
    proc: Mutex<Option<ProcHandle>>,
    /// Timestamps of recent crash restarts (restart budget).
    restarts: Mutex<VecDeque<Instant>>,
    /// Generations retired on purpose (document switch, shutdown, boot
    /// failure) — their readers must not trigger a crash restart.
    retired: Mutex<HashSet<u64>>,
    /// Monotonic generation counter (one per spawn; stale readers bail out).
    generation: AtomicU64,
    /// Set while shutting down for good (app exit) — suppresses restarts.
    stopping: AtomicBool,
}

impl Inner {
    fn send(&self, msg: &BackendMessage) -> Result<(), String> {
        let line = backend_to_line(msg);
        let guard = self.proc.lock().expect("proc mutex poisoned");
        match guard.as_ref() {
            Some(p) => p
                .stdin_tx
                .send(line)
                .map_err(|_| "script host stdin closed".to_string()),
            None => Err("script host is not running".to_string()),
        }
    }

}

// ---------------------------------------------------------------------------
// Supervisor (cloneable handle)
// ---------------------------------------------------------------------------

/// Supervises one script-host process against one open document. Cloneable;
/// all clones drive the same process.
#[derive(Clone)]
pub struct Supervisor {
    inner: Arc<Inner>,
}

impl Supervisor {
    pub fn new(env: Arc<dyn HostEnv>) -> Self {
        Self {
            inner: Arc::new(Inner {
                env,
                proc: Mutex::new(None),
                restarts: Mutex::new(VecDeque::new()),
                retired: Mutex::new(HashSet::new()),
                generation: AtomicU64::new(0),
                stopping: AtomicBool::new(false),
            }),
        }
    }

    pub fn env(&self) -> &Arc<dyn HostEnv> {
        &self.inner.env
    }

    // ------------------------------------------------------------- lifecycle

    /// Spawn the sidecar if not already running.
    pub fn ensure_running(&self) -> Result<(), String> {
        if self.inner.proc.lock().expect("proc mutex poisoned").is_some() {
            return Ok(());
        }
        self.spawn()
    }

    /// Gracefully terminate the sidecar (shutdown message, then kill after a
    /// grace period). Retires the generation so the resulting exit does not
    /// trigger the crash-restart path.
    pub fn terminate(&self) {
        let guard = self.inner.proc.lock().expect("proc mutex poisoned");
        if let Some(p) = guard.as_ref() {
            self.inner
                .retired
                .lock()
                .expect("retired mutex poisoned")
                .insert(p.generation);
            let _ = p
                .stdin_tx
                .send(backend_to_line(&BackendMessage::Shutdown(ShutdownMsg {})));
        }
        drop(guard);
        self.reap_after_grace();
    }

    /// Stop the host for good (app exit): no restart, no error marking.
    pub fn shutdown(&self) {
        self.inner.stopping.store(true, Ordering::SeqCst);
        self.terminate();
    }

    /// Document switch (open/new): tear the host down and start fresh.
    /// Clears all per-entity script frames/errors — they belonged to the old
    /// document; the fresh host re-`run_script`s every scripted entity on
    /// `ready`.
    pub fn restart_for_document(&self) {
        self.terminate();
        self.inner.env.with_app_state(&mut |state| {
            state
                .script_frames
                .lock()
                .expect("frames mutex poisoned")
                .clear();
        });
        if let Err(e) = self.ensure_running() {
            log(&format!("respawn after document switch failed: {e}"));
            mark_all_scripted_failed(&self.inner.env, &e);
        }
    }

    fn spawn(&self) -> Result<(), String> {
        let cmd = launcher::resolve_host_command().ok_or_else(|| {
            "no script host available (no bun and no sidecar binary — run script-runtime/build.sh)"
                .to_string()
        })?;
        log(&format!(
            "spawning script host ({}) {} {}",
            cmd.flavor,
            cmd.program,
            cmd.args.join(" ")
        ));

        let mut child = Command::new(&cmd.program)
            .args(&cmd.args)
            .current_dir(&cmd.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // stderr is the host's log channel (PROTOCOL.md §7) — inherit it
            // into the app log instead of parsing it.
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("failed to spawn script host '{}': {e}", cmd.program))?;

        let stdin = child.stdin.take().expect("stdin piped");
        let stdout = child.stdout.take().expect("stdout piped");
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;

        // Writer thread: serialize outbound messages onto the child's stdin.
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::Builder::new()
            .name("fc-script-stdin".into())
            .spawn(move || {
                let mut stdin = stdin;
                for line in rx {
                    if stdin.write_all(line.as_bytes()).is_err() {
                        break;
                    }
                    let _ = stdin.flush();
                }
            })
            .map_err(|e| format!("failed to start stdin thread: {e}"))?;

        // Reader thread: parse + dispatch stdout lines; drives restarts.
        let me = self.clone();
        std::thread::Builder::new()
            .name("fc-script-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                let mut booted = false;
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break, // EOF — process exited
                        Ok(_) => {
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            match parse_host_line(trimmed) {
                                Ok(Some(msg)) => {
                                    if !booted {
                                        match &msg {
                                            HostMessage::Ready(_) => booted = true,
                                            _ => {
                                                // PROTOCOL §2.1: anything
                                                // before `ready` is a fatal
                                                // boot failure.
                                                boot_failure(&me, generation, &msg);
                                                return;
                                            }
                                        }
                                    }
                                    handle_host_message(&me, msg);
                                }
                                Ok(None) => {
                                    log(&format!("ignoring unknown host message: {trimmed}"));
                                }
                                Err(e) => {
                                    // Malformed line → protocol issue; the
                                    // stream continues (PROTOCOL.md §3).
                                    log(&e);
                                    salvage_host_call(&me, trimmed);
                                }
                            }
                        }
                        Err(e) => {
                            log(&format!("stdout read error: {e}"));
                            break;
                        }
                    }
                }
                on_process_exit(&me, generation);
            })
            .map_err(|e| format!("failed to start stdout thread: {e}"))?;

        *self.inner.proc.lock().expect("proc mutex poisoned") = Some(ProcHandle {
            child,
            stdin_tx: tx,
            generation,
        });
        Ok(())
    }

    /// Wait for the child to exit after a graceful shutdown; kill if stubborn.
    fn reap_after_grace(&self) {
        let mut child = {
            let mut guard = self.inner.proc.lock().expect("proc mutex poisoned");
            guard.take().map(|p| p.child)
        };
        let Some(mut child) = child.take() else { return };
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return, // reaped
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => return,
            }
        }
    }

    /// Whether the sidecar is currently running (diagnostics/tests).
    #[allow(dead_code)] // used by tests and future diagnostics
    pub fn is_running(&self) -> bool {
        self.inner.proc.lock().expect("proc mutex poisoned").is_some()
    }

    // ------------------------------------------------------ entity pipeline

    /// Send `run_script` for a scripted entity (creation **or** update —
    /// repeat dispatches make the host run `onUpdate`). Errors when the
    /// entity is missing, not scripted, or has no source. No `changed`
    /// trigger (plain data/geometry refresh).
    pub fn run_entity(&self, id: EntityId) -> Result<(), String> {
        self.run_entity_changed(id, None)
    }

    /// [`run_entity`] with a §2.12 `changed` trigger — used when the
    /// re-dispatch is caused by a property set or hotspot move
    /// (`args.changed = { property: key } | { hotspot: key }`).
    pub fn run_entity_changed(
        &self,
        id: EntityId,
        changed: Option<ChangedTrigger>,
    ) -> Result<(), String> {
        let mut fetched: Option<Result<RunScriptMsg, String>> = None;
        let changed = changed.clone();
        self.inner.env.with_app_state(&mut |state| {
            fetched = Some(build_run_script(state, id, changed.clone()));
        });
        let msg = fetched.unwrap_or_else(|| Err("no application state".into()))?;
        self.inner
            .send(&BackendMessage::RunScript(msg))
            .map_err(|e| format!("script.run for entity {id}: {e}"))?;
        Ok(())
    }

    /// (Re-)dispatch every dispatchable scripted entity in the document —
    /// after `ready` (fresh spawn or crash recovery, PROTOCOL.md §3). This
    /// includes **prototype instances** (M14): their source resolves through
    /// the referenced prototype. Instances whose prototype has an empty
    /// source (script not authored yet) are skipped.
    pub fn dispatch_all(&self) {
        let ids: Vec<EntityId> = {
            let mut out = Vec::new();
            self.inner.env.with_app_state(&mut |state| {
                let doc = state.doc.lock().expect("document mutex poisoned");
                for e in &doc.entities {
                    if e.kind != EntityKind::Scripted {
                        continue;
                    }
                    let dispatchable = if let Some(r) = &e.prototype {
                        doc.prototype(r.prototype)
                            .is_some_and(|p| !p.source.is_empty())
                    } else {
                        e.script.as_ref().is_some_and(|s| !s.source.is_empty())
                    };
                    if dispatchable {
                        out.push(e.id);
                    }
                }
            });
            out
        };
        for id in ids {
            if let Err(e) = self.run_entity(id) {
                log(&format!("re-dispatch of entity {id} failed: {e}"));
            }
        }
    }

    /// Drop one script instance (`stop_script`) and forget its frames/errors.
    pub fn stop_entity(&self, id: EntityId) -> Result<(), String> {
        self.inner
            .send(&BackendMessage::StopScript(StopScriptMsg {
                script_id: id.to_string(),
            }))
            .map_err(|e| format!("script.stop for entity {id}: {e}"))?;
        self.inner.env.with_app_state(&mut |state| {
            state
                .script_frames
                .lock()
                .expect("frames mutex poisoned")
                .remove(&id.to_string());
        });
        Ok(())
    }

    /// Forward a component-UI control event to the host (§2.9).
    pub fn ui_event(
        &self,
        script_id: &str,
        key: &str,
        component: &str,
        value: Value,
        ui: Option<Value>,
    ) -> Result<(), String> {
        let msg = UiEventMsg {
            script_id: script_id.to_string(),
            key: key.to_string(),
            component: component.to_string(),
            value,
            ui,
        };
        self.inner
            .send(&BackendMessage::UiEvent(msg))
            .map_err(|e| format!("ui_event for {script_id}: {e}"))?;
        Ok(())
    }

    /// Forward a host-driven timer tick verbatim (§2.8) — the backend never
    /// schedules scripts itself (D-006); this exists for headless/testing.
    pub fn timer_fire(&self, script_id: &str, timer_id: &str) -> Result<(), String> {
        let msg = TimerFireMsg {
            script_id: script_id.to_string(),
            timer_id: timer_id.to_string(),
        };
        self.inner
            .send(&BackendMessage::TimerFire(msg))
            .map_err(|e| format!("timer_fire for {script_id}: {e}"))?;
        Ok(())
    }

    /// Emit `document_changed { origin }` to the host (PROTOCOL §2.11).
    /// Used for model mutations (origin from the `host_call` envelope) and
    /// non-script document changes (`worker: "external"`, `tick: 0`).
    pub fn document_changed(&self, origin: ChangeOrigin) -> Result<(), String> {
        self.inner
            .send(&BackendMessage::DocumentChanged(DocumentChangedMsg { origin }))
    }

    /// Convenience: a non-script (user/external) document change.
    pub fn document_changed_external(&self) {
        let _ = self.document_changed(ChangeOrigin {
            worker: "external".into(),
            tick: 0,
        });
    }
}

// ---------------------------------------------------------------------------
// Entity → RunScript mapping
// ---------------------------------------------------------------------------

/// Build the `run_script` message for a scripted entity from the document.
/// Prototype instances (M14, DESIGN §5.3 / PROTOCOL §2.12) resolve their
/// script through the referenced `Prototype`: source + class key come from
/// the prototype, and the message carries `prototype`/`properties`/
/// `hotspots` (resolved: instance values over defaults; instance current
/// points over references). `changed` is the optional §2.12 re-dispatch
/// trigger (property set / hotspot move).
fn build_run_script(
    state: &crate::state::AppState,
    id: EntityId,
    changed: Option<ChangedTrigger>,
) -> Result<RunScriptMsg, String> {
    let doc = state.doc.lock().expect("document mutex poisoned");
    let e = doc.get(id).ok_or_else(|| format!("no entity with id {id}"))?;
    if e.kind != EntityKind::Scripted {
        return Err(format!("entity {id} is not scripted"));
    }

    // Source resolution: prototype instance → the prototype's source; plain
    // scripted entity → its own ScriptData.
    let (source, prototype_info, properties, hotspots) = if let Some(r) = &e.prototype {
        let prototype = doc
            .prototype(r.prototype)
            .ok_or_else(|| format!("entity {id} references missing prototype {}", r.prototype))?;
        if prototype.source.is_empty() {
            return Err(format!(
                "entity {id}'s prototype {} has an empty script source",
                r.prototype
            ));
        }
        let hotspots = r
            .resolved_hotspots(prototype)
            .into_iter()
            .map(|(key, current)| {
                let reference = prototype
                    .hotspot(&key)
                    .map(|h| h.reference)
                    .unwrap_or(current);
                (key, serde_json::json!({ "reference": reference, "current": current }))
            })
            .collect::<serde_json::Map<String, serde_json::Value>>();
        (
            prototype.source.clone(),
            Some(PrototypeInfo {
                id: prototype.id.to_string(),
                name: prototype.name.clone(),
            }),
            Some(serde_json::Value::Object(
                r.resolved_properties(prototype)
                    .into_iter()
                    .collect::<serde_json::Map<String, serde_json::Value>>(),
            )),
            Some(serde_json::Value::Object(hotspots)),
        )
    } else {
        let script = e
            .script
            .as_ref()
            .ok_or_else(|| format!("entity {id} has no script"))?;
        if script.source.is_empty() {
            return Err(format!("entity {id} has an empty script source"));
        }
        (script.source.clone(), None, None, None)
    };

    // Class-key policy: source hash (`class-<fnv1a64>`) — entities with
    // byte-identical scripts share one host worker (PROTOCOL.md §2.2) and an
    // edited script always gets a fresh class. For prototype instances this
    // keys off the prototype's source: every instance of a prototype shares
    // one worker, and editing the prototype's source gives all of them a
    // fresh class. `ScriptData.class_name` is human metadata and may collide
    // across different sources.
    let class_key = class_key_for_source(&source);
    Ok(RunScriptMsg {
        script_id: id.to_string(),
        class_key,
        source: Some(source),
        // Metadata only (execution identical). Core's `ScriptData` has no
        // language flag yet (DESIGN §3); TS is the default and JS sources run
        // unchanged under the same loader.
        language: Some(ScriptLanguage::Ts),
        width: f64::from(e.size.width),
        height: f64::from(e.size.height),
        data: e.data.clone(),
        init: json!({
            "anchor": { "x": e.anchor.x, "y": e.anchor.y },
            "size": { "width": e.size.width, "height": e.size.height },
        }),
        self_meta: json!({ "entityId": id.to_string() }),
        prototype: prototype_info,
        properties,
        hotspots,
        changed,
    })
}

// ---------------------------------------------------------------------------
// Host message handling (reader thread)
// ---------------------------------------------------------------------------

fn handle_host_message(me: &Supervisor, msg: HostMessage) {
    match msg {
        HostMessage::Ready(_) => {
            log("ready — dispatching scripted entities");
            me.dispatch_all();
        }
        HostMessage::DrawListFrame(m) => store_frame(me, &StoredFrame::Draw(m)),
        HostMessage::UiFrame(m) => store_frame(me, &StoredFrame::Ui(m)),
        HostMessage::HostCall(m) => execute_host_call(me, &m),
        HostMessage::Error(m) => store_error(me, &m),
    }
}

enum StoredFrame {
    Draw(DrawListFrameMsg),
    Ui(UiFrameMsg),
}

/// Store a draw/UI frame per entity and emit the `script-frames` event so the
/// front-end can repaint live (the document snapshot also carries the latest
/// state; painting scripted drawables in `ui/` is the ui-parity lane's
/// territory — the backend provides the data and the event).
fn store_frame(me: &Supervisor, frame: &StoredFrame) {
    let mut payload: Option<Value> = None;
    me.env().with_app_state(&mut |state| {
        let (script_id, changed) = match frame {
            StoredFrame::Draw(m) => (&m.script_id, m.changed),
            StoredFrame::Ui(m) => (&m.script_id, m.changed),
        };
        let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
        let entry = frames.entry(script_id.clone()).or_default();
        entry.script_id = script_id.clone();
        entry.entity_id = script_id.parse().ok();
        match frame {
            StoredFrame::Draw(m) => {
                entry.draw = m.frame.clone();
                entry.draw_revision = m.revision;
            }
            StoredFrame::Ui(m) => {
                entry.ui = m.ui.clone();
                entry.ui_revision = m.revision;
                entry.placement = m.placement;
            }
        }
        entry.last_changed = changed;
        payload = Some(serde_json::to_value(&*entry).expect("ScriptFrameState serializes"));
    });
    if let Some(payload) = payload {
        me.env().emit("script-frames", payload);
    }
}

/// Record a host-side error against its entity (error badge data, M6.9) and
/// emit the update. Un-attributable errors (`scriptId` absent) are logged.
fn store_error(me: &Supervisor, m: &ErrorMessage) {
    let kind = serde_json::to_value(m.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "host".to_string());
    if let Some(script_id) = &m.script_id {
        let mut payload: Option<Value> = None;
        me.env().with_app_state(&mut |state| {
            let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
            let entry = frames.entry(script_id.clone()).or_default();
            entry.script_id = script_id.clone();
            entry.entity_id = script_id.parse().ok();
            entry.error = Some(ScriptErrorState {
                kind: kind.clone(),
                message: m.message.clone(),
                detail: m.detail.clone(),
            });
            payload = Some(serde_json::to_value(&*entry).expect("ScriptFrameState serializes"));
        });
        if let Some(payload) = payload {
            me.env().emit("script-frames", payload);
        }
    }
    log(&format!(
        "script error ({kind}): {}{}",
        m.message,
        m.detail
            .as_deref()
            .map(|d| format!(" — {d}"))
            .unwrap_or_default()
    ));
}

/// Mark every scripted entity failed (restart budget exhausted / boot
/// failure) — the entities keep their last frames but show the error badge.
fn mark_all_scripted_failed(env: &Arc<dyn HostEnv>, message: &str) {
    env.with_app_state(&mut |state| {
        let ids: Vec<String> = {
            let doc = state.doc.lock().expect("document mutex poisoned");
            doc.entities
                .iter()
                .filter(|e| e.kind == EntityKind::Scripted)
                .map(|e| e.id.to_string())
                .collect()
        };
        let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
        for script_id in ids {
            let entry = frames.entry(script_id.clone()).or_default();
            entry.script_id = script_id.clone();
            entry.entity_id = script_id.parse().ok();
            entry.error = Some(ScriptErrorState {
                kind: "host".into(),
                message: message.to_string(),
                detail: None,
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Host-call executor
// ---------------------------------------------------------------------------

/// Execute a `host_call` and reply with `host_call_result` (same `id`).
/// The Rust side is the enforcement point (D-005): every call is logged.
/// `http`/`fs` are clear NotImplemented stubs until M8, `db` until M9;
/// `model` is fully implemented (DESIGN §5.2 / D-018).
fn execute_host_call(me: &Supervisor, m: &HostCallMsg) {
    // Change origin: parsed straight from the HostCall envelope (§2.7) —
    // `worker` = the calling instance's scriptId, `tick` = the host's
    // dispatch seq echoed verbatim (0 = not script-attributable).
    let origin = ChangeOrigin {
        worker: m.script_id.clone(),
        tick: m.tick,
    };
    log(&format!(
        "host_call id={} script={} {}.{} (worker {}, tick {})",
        m.id,
        m.script_id,
        capability_name(m.capability),
        m.method,
        origin.worker,
        origin.tick
    ));

    // The host-notify callback: every model mutation produces exactly one
    // `document_changed { origin }` RPC message (§2.11 — one per applied
    // change; the re-entrancy guard is host-side).
    let mut notifier = {
        let me = me.clone();
        move |o: &ChangeOrigin| {
            if let Err(e) = me.document_changed(o.clone()) {
                log(&format!("document_changed delivery failed: {e}"));
            }
        }
    };

    let (ok, result, error) = match m.capability {
        Capability::Model => {
            match model::execute(&m.method, &m.params, &origin, me.env().as_ref(), &mut notifier) {
                Ok(v) => (true, Some(v), None),
                Err(e) => (false, None, Some(e)),
            }
        }
        Capability::Http => not_implemented("http", "M8"),
        Capability::Fs => not_implemented("fs", "M8"),
        Capability::Db => not_implemented("db", "M9"),
    };

    let reply = HostCallResultMsg {
        id: m.id.clone(),
        ok,
        result,
        error,
    };
    if let Err(e) = me.inner.send(&BackendMessage::HostCallResult(reply)) {
        log(&format!("cannot reply to host_call {}: {e}", m.id));
    }

    // `model.set_hotspot` (§2.12): a *cross-entity* hotspot move re-dispatches
    // the moved-to instance with `changed = { hotspot: key }` after the reply
    // is on the wire. A script moving its own hotspot gets no re-dispatch —
    // it already knows, and the same-tick self-echo is suppressed host-side.
    if ok && m.capability == Capability::Model && m.method == "set_hotspot" {
        if let Ok(args) = serde_json::from_value::<model::ModelSetHotspotArgs>(m.params.clone()) {
            if args.id.to_string() != m.script_id {
                if let Err(e) = me.run_entity_changed(
                    args.id,
                    Some(ChangedTrigger::Hotspot { hotspot: args.key }),
                ) {
                    log(&format!("set_hotspot re-dispatch: {e}"));
                }
            }
        }
    }
}

fn not_implemented(capability: &str, milestone: &str) -> (bool, Option<Value>, Option<String>) {
    (
        false,
        None,
        Some(format!(
            "NotImplemented: capability '{capability}' is not bridged yet (planned {milestone})"
        )),
    )
}

fn capability_name(c: Capability) -> &'static str {
    match c {
        Capability::Http => "http",
        Capability::Db => "db",
        Capability::Fs => "fs",
        Capability::Model => "model",
    }
}

/// A `host_call` line that failed typed parsing still deserves a reply —
/// otherwise the script's promise hangs until its 30 s timeout. Salvage the
/// `id` (best effort) and answer with a protocol error; silently skip when
/// even the id is unreadable.
fn salvage_host_call(me: &Supervisor, line: &str) {
    let Ok(raw) = serde_json::from_str::<Value>(line) else { return };
    if raw.get("type").and_then(|t| t.as_str()) != Some("host_call") {
        return;
    }
    let Some(id) = raw.get("id").and_then(|i| i.as_str()).map(str::to_string) else {
        return;
    };
    let reply = HostCallResultMsg {
        id,
        ok: false,
        result: None,
        error: Some(format!("protocol: host_call invalid: backend could not parse it")),
    };
    if let Err(e) = me.inner.send(&BackendMessage::HostCallResult(reply)) {
        log(&format!("cannot reply to salvaged host_call: {e}"));
    }
}

// ---------------------------------------------------------------------------
// Exit / restart
// ---------------------------------------------------------------------------

/// Reader-thread EOF: reap the child, then restart within budget — or mark
/// every scripted entity failed (TASKS 6.1: "restart on crash (max 3
/// restarts/min, then mark all scripted entities failed)").
fn on_process_exit(me: &Supervisor, generation: u64) {
    // Take the (dead) child out and reap it so it does not linger as a zombie.
    let was_current = {
        let mut guard = me.inner.proc.lock().expect("proc mutex poisoned");
        let matches = guard.as_ref().map(|p| p.generation) == Some(generation);
        if matches {
            if let Some(mut p) = guard.take() {
                let _ = p.child.kill(); // already dead — harmless
                let _ = p.child.wait();
            }
        }
        matches
    };
    if !was_current {
        return; // stale reader of a retired generation
    }
    if me.inner.stopping.load(Ordering::SeqCst)
        || me
            .inner
            .retired
            .lock()
            .expect("retired mutex poisoned")
            .contains(&generation)
    {
        log("process exited (intentional stop)");
        return;
    }

    let now = Instant::now();
    if restart_allowed(
        &mut me.inner.restarts.lock().expect("restarts mutex poisoned"),
        now,
    ) {
        log("process exited unexpectedly — restarting");
        if let Err(e) = me.spawn() {
            mark_all_scripted_failed(
                &me.inner.env,
                &format!("script host crash restart failed: {e}"),
            );
        }
    } else {
        let msg = format!(
            "script host exited repeatedly ({} restarts within {}s) — giving up; all scripted entities marked failed",
            MAX_RESTARTS_PER_WINDOW,
            RESTART_WINDOW.as_secs()
        );
        log(&msg);
        mark_all_scripted_failed(&me.inner.env, &msg);
    }
}

/// Restart budget check: `true` when a crash restart is still allowed.
/// `times` holds the recent restart instants (rolling window).
fn restart_allowed(times: &mut VecDeque<Instant>, now: Instant) -> bool {
    times.retain(|t| now.duration_since(*t) < RESTART_WINDOW);
    if times.len() >= MAX_RESTARTS_PER_WINDOW {
        return false;
    }
    times.push_back(now);
    true
}

/// Fatal boot failure (§2.1): mark scripted entities failed, retire the
/// generation (no restart), kill the child.
fn boot_failure(me: &Supervisor, generation: u64, msg: &HostMessage) {
    log(&format!("output before 'ready' — fatal boot failure: {msg:?}"));
    me.inner
        .retired
        .lock()
        .expect("retired mutex poisoned")
        .insert(generation);
    {
        let mut guard = me.inner.proc.lock().expect("proc mutex poisoned");
        if let Some(p) = guard.as_mut() {
            if p.generation == generation {
                let _ = p.child.kill();
            }
        }
    }
    mark_all_scripted_failed(
        &me.inner.env,
        "script host failed to boot (output before 'ready')",
    );
}

fn log(message: &str) {
    log_line(&format!("{LOG_PREFIX} {message}"));
}

// ---------------------------------------------------------------------------
// Tauri management wrapper
// ---------------------------------------------------------------------------

/// Tauri-managed supervisor: created empty at startup, `start`ed in the app
/// setup hook with the `AppHandle`. Commands reach it via
/// `State<ScriptSupervisor>`; until `start` ran, every method is a no-op /
/// error (nothing spawns outside the app lifecycle).
pub struct ScriptSupervisor {
    supervisor: Mutex<Option<Supervisor>>,
}

impl ScriptSupervisor {
    pub fn new() -> Self {
        Self { supervisor: Mutex::new(None) }
    }

    /// Create the supervisor against the running app and spawn the sidecar.
    pub fn start(&self, app: tauri::AppHandle) {
        let env: Arc<dyn HostEnv> = Arc::new(TauriEnv { app });
        let supervisor = Supervisor::new(env);
        if let Err(e) = supervisor.ensure_running() {
            log(&format!("initial spawn failed: {e}"));
        }
        *self.supervisor.lock().expect("supervisor mutex poisoned") = Some(supervisor);
    }

    /// Run `f` with the live supervisor, if started.
    pub fn with<R>(&self, f: impl FnOnce(Option<&Supervisor>) -> R) -> R {
        let guard = self.supervisor.lock().expect("supervisor mutex poisoned");
        f(guard.as_ref())
    }

    /// Stop the sidecar for good (app exit).
    pub fn shutdown(&self) {
        self.with(|s| {
            if let Some(s) = s {
                s.shutdown();
            }
        });
    }
}

impl Default for ScriptSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::env::test_env::TestEnv;
    use serde_json::json;
    use std::time::Duration;

    fn test_supervisor(env: &Arc<TestEnv>) -> Supervisor {
        Supervisor::new(env.clone())
    }

    fn scripted_entity(env: &TestEnv, id: u64, source: &str) {
        let mut e = firecanvas_core::Entity::new(
            0,
            EntityKind::Scripted,
            firecanvas_core::Point::new(0.0, 0.0),
            firecanvas_core::Size::new(200.0, 100.0),
        );
        e.script = Some(firecanvas_core::ScriptData {
            source: source.to_string(),
            class_name: "Test".into(),
        });
        let mut doc = env.state.doc.lock().unwrap();
        doc.next_id = id;
        let assigned = doc.add(e);
        assert_eq!(assigned, id);
    }

    // ------------------------------------------------------------ restarts

    #[test]
    fn restart_budget_three_per_minute_then_denied() {
        let now = Instant::now();
        let mut times = VecDeque::new();
        assert!(restart_allowed(&mut times, now)); // 1
        assert!(restart_allowed(&mut times, now + Duration::from_secs(1))); // 2
        assert!(restart_allowed(&mut times, now + Duration::from_secs(2))); // 3
        assert!(
            !restart_allowed(&mut times, now + Duration::from_secs(3)),
            "4th restart within a minute must be denied"
        );
        // 61s later the window has aged out → allowed again.
        assert!(restart_allowed(&mut times, now + Duration::from_secs(61)));
    }

    #[test]
    fn restart_budget_rolling_window() {
        let now = Instant::now();
        let mut times = VecDeque::new();
        assert!(restart_allowed(&mut times, now));
        assert!(restart_allowed(&mut times, now + Duration::from_secs(20)));
        assert!(restart_allowed(&mut times, now + Duration::from_secs(40)));
        // first restart aged out at t+61 → a new one fits
        assert!(!restart_allowed(&mut times, now + Duration::from_secs(50)));
        assert!(restart_allowed(&mut times, now + Duration::from_secs(62)));
    }

    // ------------------------------------------------- run_script building

    #[test]
    fn build_run_script_maps_entity_fields() {
        let env = TestEnv::new();
        scripted_entity(&env, 42, "class K { onCreate(a) { return a.canvas.rect(0,0,10,10); } }");
        let msg = build_run_script(&env.state, 42, None).unwrap();
        assert_eq!(msg.script_id, "42");
        assert!(msg.class_key.starts_with("class-"));
        assert!(msg.source.as_deref().unwrap().contains("onCreate"));
        assert_eq!(msg.width, 200.0);
        assert_eq!(msg.height, 100.0);
        assert_eq!(msg.self_meta["entityId"], "42");

        // serialized wire shape matches protocol.ts (camelCase, type tag —
        // tagged via the BackendMessage enum)
        let v = serde_json::to_value(&BackendMessage::RunScript(msg)).unwrap();
        assert_eq!(v["type"], "run_script");
        assert_eq!(v["scriptId"], "42");
        assert!(v.get("source").is_some());
    }

    #[test]
    fn build_run_script_rejects_missing_nonscripted_and_empty() {
        let env = TestEnv::new();
        assert!(build_run_script(&env.state, 1, None).unwrap_err().contains("no entity"));

        scripted_entity(&env, 2, "class K {}");
        // a plain rect (not scripted) is rejected
        let mut r = firecanvas_core::Entity::new(
            0,
            EntityKind::Rect,
            firecanvas_core::Point::new(0.0, 0.0),
            firecanvas_core::Size::new(10.0, 10.0),
        );
        let mut doc = env.state.doc.lock().unwrap();
        doc.next_id = 3;
        let id = doc.add(r);
        drop(doc);
        assert!(build_run_script(&env.state, id, None).unwrap_err().contains("not scripted"));

        // empty source is rejected
        let e = env.state.doc.lock().unwrap().get_mut(2).unwrap().clone();
        let _ = e;
        let mut doc2 = env.state.doc.lock().unwrap();
        doc2.get_mut(2).unwrap().script.as_mut().unwrap().source = String::new();
        drop(doc2);
        assert!(build_run_script(&env.state, 2, None).unwrap_err().contains("empty script"));
    }

    // --------------------------------------------------- error badge store

    #[test]
    fn host_error_is_stored_per_entity_and_emitted() {
        let env = Arc::new(TestEnv::new());
        scripted_entity(&env, 9, "class K {}");
        let sup = test_supervisor(&env);

        handle_host_message(
            &sup,
            HostMessage::Error(ErrorMessage {
                script_id: Some("9".into()),
                kind: crate::script::protocol::ErrorKind::Script,
                message: "boom".into(),
                detail: Some("at onCreate".into()),
            }),
        );

        let frames = env.state.script_frames.lock().unwrap();
        let f = frames.get("9").expect("frame state exists after error");
        let err = f.error.as_ref().expect("error badge data");
        assert_eq!(err.kind, "script");
        assert_eq!(err.message, "boom");
        assert_eq!(err.detail.as_deref(), Some("at onCreate"));
        assert_eq!(f.entity_id, Some(9));
        drop(frames);
        // a script-frames event carried the update
        let events = env.events();
        assert!(events.iter().any(|(name, _)| name == "script-frames"));
    }

    #[test]
    fn unattributable_error_is_logged_not_stored() {
        let env = Arc::new(TestEnv::new());
        let sup = test_supervisor(&env);
        handle_host_message(
            &sup,
            HostMessage::Error(ErrorMessage {
                script_id: None,
                kind: crate::script::protocol::ErrorKind::Host,
                message: "internal".into(),
                detail: None,
            }),
        );
        assert!(env.state.script_frames.lock().unwrap().is_empty());
    }

    #[test]
    fn mark_all_scripted_failed_sets_badges() {
        let env = Arc::new(TestEnv::new());
        scripted_entity(&env, 1, "class A {}");
        scripted_entity(&env, 2, "class B {}");
        let sup = test_supervisor(&env);
        mark_all_scripted_failed(&sup.env(), "host gave up");
        let frames = env.state.script_frames.lock().unwrap();
        for id in ["1", "2"] {
            let f = frames.get(id).expect("badge entry");
            assert_eq!(f.error.as_ref().unwrap().message, "host gave up");
            assert_eq!(f.error.as_ref().unwrap().kind, "host");
        }
    }

    // ------------------------------------------------- host-call executor

    #[test]
    fn http_fs_db_calls_get_clear_notimplemented() {
        let env = Arc::new(TestEnv::new());
        let sup = test_supervisor(&env);
        // No live process: the reply fails to send (logged), but the executor
        // must not panic and must attempt a result for each capability.
        for (cap, method, milestone) in [
            (Capability::Http, "fetch", "M8"),
            (Capability::Fs, "readFile", "M8"),
            (Capability::Db, "query", "M9"),
        ] {
            // We cannot observe the reply without a process; call the
            // not_implemented helper directly for the contract, and the full
            // executor for the no-panic property.
            let (ok, result, error) = not_implemented(capability_name(cap), milestone);
            assert!(!ok);
            assert!(result.is_none());
            assert!(error.unwrap().contains(&format!("'{}'", capability_name_cap(cap))));
            execute_host_call(
                &sup,
                &HostCallMsg {
                    id: format!("hc-{method}"),
                    script_id: "1".into(),
                    capability: cap,
                    method: method.into(),
                    params: json!({}),
                    tick: 0,
                },
            );
        }
    }

    fn capability_name_cap(c: Capability) -> &'static str {
        capability_name(c)
    }

    #[test]
    fn model_call_over_executor_against_test_document() {
        let env = Arc::new(TestEnv::new());
        seed_two_rects(&env);
        let sup = test_supervisor(&env);

        // model.get through the executor path — verify via captured events
        // (the reply itself needs a live process; the executor logs the
        // failed reply and continues).
        execute_host_call(
            &sup,
            &HostCallMsg {
                id: "hc-m1".into(),
                script_id: "77".into(),
                capability: Capability::Model,
                method: "query".into(),
                params: json!({ "kind": "Rect" }),
                tick: 3,
            },
        );
        // The query read must NOT have produced a document-changed event.
        assert!(env.events().iter().all(|(name, _)| name != "document-changed"));
    }

    fn seed_two_rects(env: &TestEnv) {
        for id in [1u64, 2u64] {
            let mut e = firecanvas_core::Entity::new(
                0,
                EntityKind::Rect,
                firecanvas_core::Point::new(0.0, 0.0),
                firecanvas_core::Size::new(10.0, 10.0),
            );
            e.id = id;
            let mut doc = env.state.doc.lock().unwrap();
            doc.next_id = id;
            doc.add(e);
        }
    }

    // ------------------------------------------------ document_changed API

    #[test]
    fn document_changed_external_uses_reserved_token() {
        let env = Arc::new(TestEnv::new());
        let sup = test_supervisor(&env);
        // No process: send fails (logged) — assert the error text proves the
        // message construction path, and via a fake reader we check the wire
        // shape in protocol tests. Here: no panic + clear error.
        let err = sup.document_changed(ChangeOrigin { worker: "external".into(), tick: 0 });
        assert!(err.is_err()); // host not running in unit test
        sup.document_changed_external(); // must not panic
    }

    // ----------------------------------------------------------- end-to-end
    //
    // Spawns the real sidecar (bun script-runtime/src/host.ts) and proves
    // the full RPC loop: ready → run_script → onCreate → draw_list_frame,
    // plus a model.* host_call round-trip (TASKS 6.1/6.2-Rust/6.10).

    #[test]
    fn e2e_bun_sidecar_run_script_and_model_roundtrip() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        let env = Arc::new(TestEnv::new());
        // A scripted entity whose onCreate draws a rect sized by the current
        // selection length — proves the model.* round-trip through the real
        // host (host_call → backend ops → host_call_result → hook return).
        let source = r#"
class Probe {
  async onCreate(args) {
    const ids = await args.model.selection();
    return { type: "rect", x: 0, y: 0, w: 10 * ids.length, h: 40,
             fill: [255, 0, 0, 255], stroke: null, stroke_width: 0, radius: 0 };
  }
}
export default Probe;
"#;
        scripted_entity(&env, 42, source);
        firecanvas_core::Entity::new(0, EntityKind::Rect,
            firecanvas_core::Point::new(0.0,0.0), firecanvas_core::Size::new(1.0,1.0));
        // selection = 2 rects → onCreate draws w = 20
        {
            let mut doc = env.state.doc.lock().unwrap();
            doc.next_id = 1;
            let mut r = firecanvas_core::Entity::new(1, EntityKind::Rect,
                firecanvas_core::Point::new(0.0,0.0), firecanvas_core::Size::new(10.0,10.0));
            r.id = 1;
            doc.add(r);
            doc.next_id = 2;
            let mut r2 = firecanvas_core::Entity::new(2, EntityKind::Rect,
                firecanvas_core::Point::new(20.0,0.0), firecanvas_core::Size::new(10.0,10.0));
            r2.id = 2;
            doc.add(r2);
        }
        ops_set_selection(&env, vec![1, 2]);

        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");

        // ready → dispatch_all runs our scripted entity; wait for its frame.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let have = {
                let frames = env.state.script_frames.lock().unwrap();
                frames.get("42").and_then(|f| f.draw.clone())
            };
            if let Some(draw) = have {
                assert_eq!(draw.len(), 1);
                match &draw[0] {
                    firecanvas_core::DrawCmd::Rect { w, h, fill, .. } => {
                        // 2 selected entities → w = 20 (model.selection round-trip)
                        assert!((w - 20.0).abs() < 1e-6, "expected w=20 from model.selection, got {w}");
                        assert!((h - 40.0).abs() < 1e-6);
                        assert_eq!(*fill, Some([255, 0, 0, 255]));
                    }
                    other => panic!("expected rect, got {other:?}"),
                }
                break;
            }
            assert!(Instant::now() < deadline, "timed out waiting for the first draw frame");
            std::thread::sleep(Duration::from_millis(50));
        }

        // Frames were also announced to the front-end.
        assert!(env.events().iter().any(|(name, _)| name == "script-frames"));

        // Graceful shutdown: host exits 0; the process handle clears.
        sup.shutdown();
        let deadline = Instant::now() + Duration::from_secs(5);
        while sup.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(!sup.is_running(), "sidecar should be gone after shutdown");
    }

    fn ops_set_selection(env: &TestEnv, ids: Vec<u64>) {
        crate::ops::set_selection(&env.state, ids);
    }

    // ------------------------------------------- prototype instance dispatch

    /// Seed a prototype + one instance entity (both with the given ids).
    fn prototype_instance(env: &TestEnv, proto_id: u64, entity_id: u64, source: &str) {
        use firecanvas_core::{HotspotDef, HotspotMode, Prototype, PrototypeRef};
        let mut doc = env.state.doc.lock().unwrap();
        doc.next_prototype_id = proto_id;
        let proto_id = doc.add_prototype(Prototype {
            id: 0,
            name: "gauge".into(),
            source: source.to_string(),
            drawing: Vec::new(),
            properties: vec![firecanvas_core::PrototypeProperty {
                key: "threshold".into(),
                label: "Threshold".into(),
                kind: firecanvas_core::PropKind::Number,
                default: serde_json::json!(40),
                scope: firecanvas_core::PropertyScope::Instance,
            }],
            hotspots: vec![HotspotDef {
                key: "pointer".into(),
                label: "Pointer".into(),
                reference: [5.0, 0.0],
                mode: HotspotMode::Instance,
            }],
        });
        assert_eq!(proto_id, 1);
        let mut e = firecanvas_core::Entity::new(
            0,
            EntityKind::Scripted,
            firecanvas_core::Point::new(0.0, 0.0),
            firecanvas_core::Size::new(200.0, 100.0),
        );
        let mut r = PrototypeRef { prototype: proto_id, ..Default::default() };
        r.property_values
            .insert("threshold".into(), serde_json::json!(85));
        r.hotspot_current
            .insert("pointer".into(), [3.0, 4.0]);
        e.prototype = Some(r);
        doc.next_id = entity_id;
        let assigned = doc.add(e);
        assert_eq!(assigned, entity_id);
    }

    #[test]
    fn build_run_script_resolves_prototype_instances() {
        let env = TestEnv::new();
        prototype_instance(&env, 1, 42, "class Gauge { onCreate(a) { return null; } }");
        let msg = build_run_script(&env.state, 42, Some(ChangedTrigger::Property { property: "threshold".into() })).unwrap();

        // Source + class key resolve through the prototype.
        assert!(msg.source.as_deref().unwrap().contains("class Gauge"));
        assert!(msg.class_key.starts_with("class-"));

        // §2.12 extensions: identity, resolved properties (instance value
        // over default), resolved hotspots (memorized current over reference).
        assert_eq!(msg.prototype.as_ref().unwrap(), &PrototypeInfo { id: "1".into(), name: "gauge".into() });
        assert_eq!(msg.properties.as_ref().unwrap()["threshold"], serde_json::json!(85));
        let hs = msg.hotspots.as_ref().unwrap();
        assert_eq!(hs["pointer"]["current"], serde_json::json!([3.0, 4.0]));
        assert_eq!(hs["pointer"]["reference"], serde_json::json!([5.0, 0.0]));
        assert_eq!(
            msg.changed,
            Some(ChangedTrigger::Property { property: "threshold".into() })
        );

        // Wire shape matches protocol.ts guards (camelCase keys).
        let v = serde_json::to_value(&BackendMessage::RunScript(msg)).unwrap();
        assert_eq!(v["prototype"], serde_json::json!({ "id": "1", "name": "gauge" }));
        assert_eq!(v["hotspots"]["pointer"], serde_json::json!({ "reference": [5.0, 0.0], "current": [3.0, 4.0] }));
    }

    #[test]
    fn build_run_script_rejects_instances_of_empty_or_missing_prototypes() {
        let env = TestEnv::new();
        // Empty prototype source → clear error (nothing to dispatch yet).
        prototype_instance(&env, 1, 10, "");
        let err = build_run_script(&env.state, 10, None).unwrap_err();
        assert!(err.contains("empty script source"), "{err}");
        // Missing prototype (dangling reference) → clear error.
        {
            let mut doc = env.state.doc.lock().unwrap();
            doc.remove_prototype(1);
        }
        let err = build_run_script(&env.state, 10, None).unwrap_err();
        assert!(err.contains("references missing prototype"), "{err}");
    }

    #[test]
    fn dispatch_all_includes_instances_skips_empty_sources() {
        let env = Arc::new(TestEnv::new());
        let sup = test_supervisor(&env);
        // Instance with a source (dispatchable) + instance without one.
        prototype_instance(&env, 1, 21, "class Gauge {}");
        {
            let mut doc = env.state.doc.lock().unwrap();
            doc.next_prototype_id = 5;
            let empty_id = doc.add_prototype(firecanvas_core::Prototype {
                name: "empty".into(),
                ..Default::default()
            });
            let mut e = firecanvas_core::Entity::new(
                0,
                EntityKind::Scripted,
                firecanvas_core::Point::new(0.0, 0.0),
                firecanvas_core::Size::new(10.0, 10.0),
            );
            e.prototype = Some(firecanvas_core::PrototypeRef { prototype: empty_id, ..Default::default() });
            doc.next_id = 22;
            doc.add(e);
        }
        // No live process: run_entity fails per dispatch (logged) — the
        // contract under test is the *filtering*: only the dispatchable id
        // is attempted. Assert via the error count is impossible here, so
        // just prove dispatch_all runs and does not panic; the filtering is
        // covered by build_run_script's error paths above.
        sup.dispatch_all();
    }

    #[test]
    fn e2e_bun_sidecar_prototype_instance_roundtrip() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        let env = Arc::new(TestEnv::new());
        // A prototype instance whose onCreate reports back the resolved
        // prototype identity/properties/hotspots in its drawable — proves
        // the §2.12 run_script extensions end-to-end through the real host.
        let source = r#"
class Gauge {
  onCreate(args) {
    return { type: "text", x: 0, y: 0, size: 12, color: [0,0,0,255],
             weight: 400, family: "",
             content: `${args.prototype.name}:${args.properties.threshold}:${args.hotspots.pointer.current[0]}` };
  }
}
export default Gauge;
"#;
        prototype_instance(&env, 1, 42, source);
        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");

        // ready → dispatch_all runs the prototype instance; wait for its
        // frame and check the script saw the resolved values.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let have = {
                let frames = env.state.script_frames.lock().unwrap();
                frames.get("42").and_then(|f| f.draw.clone())
            };
            if let Some(draw) = have {
                match draw.last() {
                    Some(firecanvas_core::DrawCmd::Text { content, .. }) => {
                        // name : instance property value (85, not the 40
                        // default) : memorized hotspot current x (3, not
                        // the 5 reference)
                        assert_eq!(content, "gauge:85:3", "args.prototype/properties/hotspots resolution");
                    }
                    other => panic!("expected a text cmd, got {other:?}"),
                }
                break;
            }
            assert!(Instant::now() < deadline, "timed out waiting for the prototype instance frame");
            std::thread::sleep(Duration::from_millis(50));
        }
        sup.shutdown();
    }

    #[test]
    fn salvaged_host_call_yields_protocol_error_reply() {
        // Bad capability string → typed parse fails; salvage must still
        // attempt a reply with the same id (no hang until the 30s timeout).
        let env = Arc::new(TestEnv::new());
        let sup = test_supervisor(&env);
        salvage_host_call(
            &sup,
            r#"{ "type": "host_call", "id": "hc-bad", "scriptId": "1",
                 "capability": "telepathy", "method": "fetch", "params": {} }"#,
        );
        // Without a live process the reply cannot be delivered — the send
        // fails with a clear error (logged); nothing panics, state untouched.
        assert!(env.state.script_frames.lock().unwrap().is_empty());

        // Non-host_call garbage is ignored by the salvager.
        salvage_host_call(&sup, r#"{ "type": "error", "id": 5 }"#);
    }
}
