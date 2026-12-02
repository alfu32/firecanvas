//! Script-host supervision (TASKS 6.1): one sidecar process per open
//! document, JSON-lines stdio RPC (see [`super::protocol`]), crash restart
//! with a budget, host-call execution (http/db/fs → [`crate::capabilities`];
//! model → [`super::model`]), per-entity frame/error storage +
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

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use firecanvas_core::{EntityId, EntityKind, InstanceId, Point};

use crate::capabilities;
use crate::prototypes::interface;
use crate::state::{AppState, ScriptErrorState};

use super::env::{log_line, HostEnv, TauriEnv};
use super::launcher;
use super::model;
use super::protocol::{
    backend_to_line, class_key_for_source, parse_host_line, BackendMessage, Capability,
    ChangedTrigger, ChangeOrigin, DocumentChangedMsg, DrawListFrameMsg, ErrorKind, ErrorMessage, HostCallMsg,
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
    /// Link-driven re-runs per instance in the current one-second window.
    slot_runs: Mutex<HashMap<InstanceId, (Instant, u32)>>,
    /// Abort counters (#139): a call that started before its script's counter
    /// (or the global one) moved is aborted, and its late result is dropped.
    aborts: Aborts,
}

/// How many times everything, and each script, was aborted.
#[derive(Default)]
struct Aborts {
    all: AtomicU64,
    scripts: Mutex<HashMap<String, u64>>,
}

impl Aborts {
    /// The counters a call starting now is measured against.
    fn mark(&self, script_id: &str) -> (u64, u64) {
        let own = self.scripts.lock().expect("aborts mutex poisoned").get(script_id).copied().unwrap_or(0);
        (self.all.load(Ordering::SeqCst), own)
    }
    fn aborted_since(&self, script_id: &str, mark: (u64, u64)) -> bool {
        self.mark(script_id) != mark
    }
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
                slot_runs: Mutex::new(HashMap::new()),
                aborts: Aborts::default(),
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
            // a restart (a permission given or taken) keeps what there is
            crate::prototypes::cache::keep(state);
            let seeded = crate::prototypes::cache::seeded(&state.doc.lock().expect("document mutex poisoned"));
            *state.slots.lock().expect("slots mutex poisoned") = seeded;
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

        let mut command = Command::new(&cmd.program);
        command
            .args(&cmd.args)
            .current_dir(&cmd.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // stderr is the host's log channel (PROTOCOL.md §7) — inherit it
            // into the app log instead of parsing it.
            .stderr(Stdio::inherit());
        // A binary just copied into the cache can be momentarily "text file
        // busy" while another thread forks: try again.
        let mut child = None;
        for attempt in 1..=5 {
            match command.spawn() {
                Ok(c) => {
                    child = Some(Ok(c));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < 5 => {
                    std::thread::sleep(Duration::from_millis(40 * attempt));
                }
                Err(e) => {
                    child = Some(Err(e));
                    break;
                }
            }
        }
        let mut child = child
            .expect("the last attempt records its result")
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
        self.run_target(DispatchTarget::Entity(id), changed)
    }

    /// Send `run_script` for a prototype placement (M16): the script resolves
    /// through the placement's prototype; `scriptId`/`args.id` are the
    /// `InstanceId` (string). `onCreate` on first dispatch, `onUpdate` on
    /// repeats. Reserved for 16.3's `script.run` instance addressing.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn run_instance(&self, id: InstanceId) -> Result<(), String> {
        self.run_instance_changed(id, None)
    }

    /// [`run_instance`] with a §2.12 `changed` trigger.
    pub fn run_instance_changed(
        &self,
        id: InstanceId,
        changed: Option<ChangedTrigger>,
    ) -> Result<(), String> {
        self.run_target(DispatchTarget::Instance(id), changed)
    }

    /// Dispatch either kind of scripted target (M16: entities and instance
    /// placements share the pipeline; both address their host instance by id
    /// string).
    pub fn run_target(
        &self,
        target: DispatchTarget,
        changed: Option<ChangedTrigger>,
    ) -> Result<(), String> {
        if let DispatchTarget::Instance(id) = target {
            if self.show_capture(id) {
                return Ok(());
            }
        }
        let mut fetched: Option<Result<RunScriptMsg, String>> = None;
        let changed = changed.clone();
        self.inner.env.with_app_state(&mut |state| {
            fetched = Some(build_run_script(state, target, changed.clone()));
        });
        let msg = fetched.unwrap_or_else(|| Err("no application state".into()))?;
        let id = msg.script_id.clone();
        self.inner
            .send(&BackendMessage::RunScript(msg))
            .map_err(|e| format!("script.run for target {id}: {e}"))?;
        Ok(())
    }

    /// A snapshot instance with its result is not run: show the saved drawing
    /// and publish the saved outputs. Returns whether `id` is one.
    fn show_capture(&self, id: InstanceId) -> bool {
        let mut found: Option<(Value, Vec<(InstanceId, String)>)> = None;
        self.inner.env.with_app_state(&mut |state| {
            let capture = {
                let doc = state.doc.lock().expect("document mutex poisoned");
                doc.find_instance(id)
                    .filter(|n| doc.prototype(n.prototype).is_some_and(|p| p.snapshot))
                    .and_then(|n| n.captured.clone())
            };
            let Some(capture) = capture else { return };
            let outputs: serde_json::Map<String, Value> = capture.outputs.into_iter().collect();
            let changed = interface::apply_outputs(state, &id.to_string(), &outputs);
            let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
            let entry = frames.entry(id.to_string()).or_default();
            entry.script_id = id.to_string();
            entry.instance_id = Some(id);
            entry.entity_id = None;
            entry.draw = Some(capture.draw);
            entry.error = None;
            found = Some((serde_json::to_value(&*entry).expect("ScriptFrameState serializes"), changed));
        });
        let Some((frame, changed)) = found else { return false };
        self.inner.env.emit("script-frames", frame);
        self.run_changed_inputs(changed);
        true
    }

    /// (Re-)dispatch every dispatchable scripted target in the document —
    /// after `ready` (fresh spawn or crash recovery, PROTOCOL.md §3). This
    /// covers **plain scripted entities**, **root-scene instance placements**
    /// and **definition-owned placements** (M16 tree — every placement
    /// dispatches its prototype's source; placements whose prototype has an
    /// empty source are skipped).
    pub fn dispatch_all(&self) {
        let targets: Vec<DispatchTarget> = {
            let mut out = Vec::new();
            self.inner.env.with_app_state(&mut |state| {
                let doc = state.doc.lock().expect("document mutex poisoned");
                for e in &doc.entities {
                    if e.kind == EntityKind::Scripted
                        && e.script.as_ref().is_some_and(|s| !s.source.is_empty())
                    {
                        out.push(DispatchTarget::Entity(e.id));
                    }
                }
                for id in crate::prototypes::all_nodes(&doc) {
                    let dispatchable = doc
                        .find_instance(id)
                        .and_then(|n| doc.prototype(n.prototype))
                        .is_some_and(|p| !p.source.is_empty());
                    if dispatchable {
                        out.push(DispatchTarget::Instance(id));
                    }
                }
            });
            out
        };
        for target in targets {
            if let Err(e) = self.run_target(target, None) {
                log(&format!("re-dispatch of {target:?} failed: {e}"));
            }
        }
    }

    /// Re-run the instances whose inputs changed (`args.changed = {slot}`),
    /// rate-limited so a feedback cycle of links cannot spin forever.
    pub fn run_changed_inputs(&self, changed: Vec<(InstanceId, String)>) {
        for (id, slot) in changed {
            let now = Instant::now();
            let count = {
                let mut runs = self.inner.slot_runs.lock().expect("slot runs mutex poisoned");
                let entry = runs.entry(id).or_insert((now, 0));
                if now.duration_since(entry.0) >= Duration::from_secs(1) {
                    *entry = (now, 0);
                }
                entry.1 += 1;
                entry.1
            };
            if count > MAX_SLOT_RUNS_PER_SECOND {
                if count == MAX_SLOT_RUNS_PER_SECOND + 1 {
                    store_error(
                        self,
                        &ErrorMessage {
                            script_id: Some(id.to_string()),
                            kind: ErrorKind::Script,
                            message: format!(
                                "input '{slot}' changed more than {MAX_SLOT_RUNS_PER_SECOND} times in a second (link cycle?) — updates paused"
                            ),
                            detail: None,
                        },
                    );
                }
                continue;
            }
            if let Err(e) = self.run_instance_changed(id, Some(ChangedTrigger::Slot { slot })) {
                log(&format!("slot re-run of {id}: {e}"));
            }
        }
    }

    /// Abort what is in flight (#139): the given scripts, or all of them when
    /// `None`. The calls keep running on their threads (nothing can undo a sent
    /// mail), but their results are dropped: the waiting script gets the error
    /// `aborted` instead, and the busy counts go to zero at once. Returns the
    /// scripts that were busy.
    pub fn abort(&self, script_ids: Option<&[String]>) -> Vec<String> {
        match script_ids {
            None => {
                self.inner.aborts.all.fetch_add(1, Ordering::SeqCst);
            }
            Some(ids) => {
                let mut map = self.inner.aborts.scripts.lock().expect("aborts mutex poisoned");
                for id in ids {
                    *map.entry(id.clone()).or_insert(0) += 1;
                }
            }
        }
        let mut payloads: Vec<Value> = Vec::new();
        let mut stopped = Vec::new();
        self.inner.env.with_app_state(&mut |state| {
            let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
            for (id, entry) in frames.iter_mut() {
                if entry.busy == 0 || script_ids.is_some_and(|ids| !ids.contains(id)) {
                    continue;
                }
                entry.busy = 0;
                entry.aborted += 1;
                stopped.push(id.clone());
                payloads.push(serde_json::to_value(&*entry).expect("ScriptFrameState serializes"));
            }
        });
        for payload in payloads {
            self.inner.env.emit("script-frames", payload);
        }
        stopped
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
            .send(&BackendMessage::DocumentChanged(DocumentChangedMsg { origin, skip: Vec::new() }))
    }

    /// A non-script (user/external) document change; `skip` lists the
    /// instances that were already re-run because of it.
    pub fn document_changed_external(&self, skip: Vec<String>) {
        let origin = ChangeOrigin { worker: "external".into(), tick: 0 };
        let _ = self
            .inner
            .send(&BackendMessage::DocumentChanged(DocumentChangedMsg { origin, skip }));
    }
}

// ---------------------------------------------------------------------------
// Target → RunScript mapping
// ---------------------------------------------------------------------------

/// What a dispatch addresses (M16): a plain scripted entity or a prototype
/// placement. Both key their host instance by id string — entity ids and
/// instance ids are separate document namespaces (D-025).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchTarget {
    Entity(EntityId),
    Instance(InstanceId),
}

/// Build the `run_script` message for a scripted target from the document.
///
/// - **Plain entity**: source/class key from its own `ScriptData`.
/// - **Prototype placement** (M16, DESIGN §5.4 / PROTOCOL §2.12): source +
///   class key come from the prototype; `scriptId` is the `InstanceId`
///   string, and the message carries `prototype`/`properties`/`hotspots`
///   (resolved: instance values over defaults; instance current points over
///   references; hotspots carry their `operation`). `changed` is the
///   optional §2.12 re-dispatch trigger (property set / hotspot move).
fn build_run_script(
    state: &crate::state::AppState,
    target: DispatchTarget,
    changed: Option<ChangedTrigger>,
) -> Result<RunScriptMsg, String> {
    match target {
        DispatchTarget::Entity(id) => build_run_script_for_entity(state, id, changed),
        DispatchTarget::Instance(id) => build_run_script_for_instance(state, id, changed),
    }
}

fn build_run_script_for_entity(
    state: &crate::state::AppState,
    id: EntityId,
    changed: Option<ChangedTrigger>,
) -> Result<RunScriptMsg, String> {
    let doc = state.doc.lock().expect("document mutex poisoned");
    let e = doc.get(id).ok_or_else(|| format!("no entity with id {id}"))?;
    if e.kind != EntityKind::Scripted {
        return Err(format!("entity {id} is not scripted"));
    }
    let script = e
        .script
        .as_ref()
        .ok_or_else(|| format!("entity {id} has no script"))?;
    if script.source.is_empty() {
        return Err(format!("entity {id} has an empty script source"));
    }

    // Class-key policy: source hash (`class-<fnv1a64>`) — entities with
    // byte-identical scripts share one host worker (PROTOCOL.md §2.2) and an
    // edited script always gets a fresh class. `ScriptData.class_name` is
    // human metadata and may collide across different sources.
    Ok(RunScriptMsg {
        script_id: id.to_string(),
        class_key: class_key_for_source(&script.source),
        source: Some(script.source.clone()),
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
        prototype: None,
        properties: None,
        hotspots: None,
        inputs: None,
        outputs: None,
        changed,
    })
}

/// Build the `run_script` message for a prototype placement (M16). The draw
/// surface is sized by the placement's resolved content bounds (fallback
/// 200 × 150 for empty content); `init` carries the resolved bounds.
fn build_run_script_for_instance(
    state: &crate::state::AppState,
    id: InstanceId,
    changed: Option<ChangedTrigger>,
) -> Result<RunScriptMsg, String> {
    let doc = state.doc.lock().expect("document mutex poisoned");
    let node = doc
        .find_instance(id)
        .ok_or_else(|| format!("no instance with id {id}"))?
        .clone();
    let prototype = doc
        .prototype(node.prototype)
        .ok_or_else(|| format!("instance {id} references missing prototype {}", node.prototype))?
        .clone();
    if prototype.source.is_empty() {
        return Err(format!(
            "instance {id}'s prototype {} has an empty script source",
            node.prototype
        ));
    }

    // Resolved content (hotspot operators + placement applied) → surface
    // size/anchor for `args.init`.
    let resolved = firecanvas_core::resolve_instance(&doc, id)
        .map_err(|e| format!("instance {id} does not resolve: {e}"))?;
    let bounds = firecanvas_core::resolved_bounds(&resolved);
    let (width, height, anchor) = match bounds {
        Some(b) if b.size.width > 0.0 && b.size.height > 0.0 => {
            (b.size.width, b.size.height, b.origin)
        }
        _ => (200.0, 150.0, Point::new(node.origin[0], node.origin[1])),
    };

    let values = node.resolved_properties(&prototype);
    let hotspots = prototype
        .hotspots
        .iter()
        .map(|h| {
            let offset = h.anchor_offset(|k| values.get(k));
            let at = |p: [f32; 2]| [p[0] + offset[0], p[1] + offset[1]];
            let current = at(h.resolved_current(&node.hotspot_values));
            (
                h.key.clone(),
                serde_json::json!({
                    "reference": at(h.reference),
                    "current": current,
                    "operation": h.operation,
                }),
            )
        })
        .collect::<serde_json::Map<String, serde_json::Value>>();

    let (inputs, outputs) = interface::dispatch_slots(state, &doc, id);
    Ok(RunScriptMsg {
        inputs,
        outputs,
        script_id: id.to_string(),
        // Class-key policy (unchanged): source hash — every instance of a
        // prototype shares one worker; editing the prototype's source gives
        // all of them a fresh class.
        class_key: class_key_for_source(&prototype.source),
        source: Some(prototype.source.clone()),
        language: Some(ScriptLanguage::Ts),
        width: f64::from(width),
        height: f64::from(height),
        data: serde_json::Value::Null,
        init: json!({
            "anchor": { "x": anchor.x, "y": anchor.y },
            "size": { "width": width, "height": height },
        }),
        self_meta: json!({ "instanceId": id.to_string() }),
        prototype: Some(PrototypeInfo {
            id: prototype.id.to_string(),
            name: prototype.name.clone(),
        }),
        properties: Some(serde_json::Value::Object(
            node.resolved_properties(&prototype)
                .into_iter()
                .collect::<serde_json::Map<String, serde_json::Value>>(),
        )),
        hotspots: Some(serde_json::Value::Object(hotspots)),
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
        HostMessage::Declarations(m) => {
            let mut changed = false;
            me.env().with_app_state(&mut |state| changed = interface::apply_declarations(state, &m));
            if changed {
                me.env().emit("document-changed", json!({ "reason": "script.declarations" }));
            }
        }
        HostMessage::Outputs(m) => {
            let mut changed = Vec::new();
            me.env().with_app_state(&mut |state| {
                changed = interface::apply_outputs(state, &m.script_id, &m.values);
            });
            me.run_changed_inputs(changed);
            me.env().emit("slot-values", json!({ "scriptId": m.script_id, "values": m.values }));
        }
    }
}

/// Link-driven re-runs allowed per instance per second. A cycle of links
/// whose values never settle is cut off here.
const MAX_SLOT_RUNS_PER_SECOND: u32 = 60;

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
    let mut captured = false;
    me.env().with_app_state(&mut |state| {
        let (script_id, changed) = match frame {
            StoredFrame::Draw(m) => (&m.script_id, m.changed),
            StoredFrame::Ui(m) => (&m.script_id, m.changed),
        };
        if let (StoredFrame::Draw(m), Ok(id)) = (frame, script_id.parse::<InstanceId>()) {
            if let Some(draw) = &m.frame {
                captured = take_snapshot(state, id, draw);
            }
        }
        let doc = state.doc.lock().expect("document mutex poisoned");
        let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
        let entry = frames.entry(script_id.clone()).or_default();
        entry.script_id = script_id.clone();
        // Attribute the frame: entity ids and instance ids are separate
        // namespaces (D-025); a numeric script id matching a `Scripted`
        // entity is an entity frame, one matching a placement is an instance
        // frame (entity wins on collision — documented ambiguity).
        let parsed = script_id.parse().ok();
        if parsed
            .map(|eid| doc.get(eid).is_some_and(|e| e.kind == EntityKind::Scripted))
            .unwrap_or(false)
        {
            entry.entity_id = parsed;
            entry.instance_id = None;
        } else if parsed.map(|iid| doc.find_instance(iid).is_some()).unwrap_or(false) {
            entry.instance_id = parsed;
            entry.entity_id = None;
        } else {
            entry.entity_id = None;
            entry.instance_id = None;
        }
        match frame {
            StoredFrame::Draw(m) => {
                if m.recovered {
                    entry.error = None;
                }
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
    if captured {
        // the document now holds the result
        me.env().emit(model::CHANGED_EVENT, json!({ "reason": "snapshot" }));
    }
    if let Some(payload) = payload {
        me.env().emit("script-frames", payload);
    }
}

/// The first drawing of a snapshot instance is its result, kept in the
/// document with the outputs it published.
fn take_snapshot(state: &AppState, id: InstanceId, draw: &[firecanvas_core::DrawCmd]) -> bool {
    let outputs = state.slots.lock().expect("slots mutex poisoned").outputs.get(&id).cloned().unwrap_or_default();
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let wanted = doc
        .find_instance(id)
        .is_some_and(|n| n.captured.is_none() && doc.prototype(n.prototype).is_some_and(|p| p.snapshot));
    if !wanted {
        return false;
    }
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let node = doc.find_instance_mut(id).expect("found above");
    node.captured = Some(firecanvas_core::Capture {
        draw: draw.to_vec(),
        outputs: outputs.into_iter().collect(),
        at,
    });
    drop(doc);
    state.history.lock().expect("history mutex poisoned").touch();
    true
}

/// Record a host-side error against its entity (error badge data, M6.9) and
/// emit the update. Un-attributable errors (`scriptId` absent) are logged.
fn store_error(me: &Supervisor, m: &ErrorMessage) {
    let kind = serde_json::to_value(m.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "host".to_string());
    // a call the user stopped is not a failure: no badge (#139)
    let quiet = m.message.trim() == "aborted" || m.message.ends_with(": aborted");
    if let Some(script_id) = m.script_id.as_ref().filter(|_| !quiet) {
        let mut payload: Option<Value> = None;
        me.env().with_app_state(&mut |state| {
            let doc = state.doc.lock().expect("document mutex poisoned");
            let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
            let entry = frames.entry(script_id.clone()).or_default();
            entry.script_id = script_id.clone();
            // Same attribution rule as `store_frame`.
            let parsed = script_id.parse().ok();
            if parsed
                .map(|eid| doc.get(eid).is_some_and(|e| e.kind == EntityKind::Scripted))
                .unwrap_or(false)
            {
                entry.entity_id = parsed;
                entry.instance_id = None;
            } else {
                entry.entity_id = None;
                entry.instance_id = if parsed
                    .map(|iid| doc.find_instance(iid).is_some())
                    .unwrap_or(false)
                {
                    parsed
                } else {
                    None
                };
            }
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

/// Mark every scripted target failed (restart budget exhausted / boot
/// failure) — the targets keep their last frames but show the error badge.
/// Covers plain scripted entities **and** prototype placements (M16).
fn mark_all_scripted_failed(env: &Arc<dyn HostEnv>, message: &str) {
    env.with_app_state(&mut |state| {
        let ids: Vec<String> = {
            let doc = state.doc.lock().expect("document mutex poisoned");
            let mut out: Vec<String> = doc
                .entities
                .iter()
                .filter(|e| e.kind == EntityKind::Scripted)
                .map(|e| e.id.to_string())
                .collect();
            for id in crate::prototypes::all_nodes(&doc) {
                if !out.contains(&id.to_string()) {
                    out.push(id.to_string());
                }
            }
            out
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
/// `model` runs inline (DESIGN §5.2 / D-018); `http`, `fs` and `db` check
/// the document's grants and run on their own thread (§5.6, D-029).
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

    // Requests, files and queries can take seconds: off the reader thread.
    if m.capability != Capability::Model {
        let me = me.clone();
        let m = m.clone();
        set_busy(&me, &m.script_id, 1);
        let mark = me.inner.aborts.mark(&m.script_id);
        std::thread::spawn(move || {
            let name = capability_name(m.capability);
            let outcome = if m.capability == Capability::Memory {
                capabilities::memory::execute(me.env().as_ref(), &m.script_id, &m.method, &m.params).map(|(value, changed)| {
                    if changed {
                        // the document now has something to save
                        me.env().emit(model::CHANGED_EVENT, json!({ "reason": "memory" }));
                    }
                    value
                })
            } else if m.capability == Capability::Report {
                capabilities::report::execute(me.env().as_ref(), &m.script_id, &m.method, &m.params)
            } else {
                capabilities::execute(me.env().as_ref(), name, &m.method, &m.params)
            };
            let aborted = me.inner.aborts.aborted_since(&m.script_id, mark);
            let (ok, result, error) = match outcome {
                _ if aborted => (false, None, Some("aborted".to_string())),
                Ok(v) => (true, Some(v), None),
                Err(e) => (false, None, Some(e)),
            };
            let reply = HostCallResultMsg { id: m.id.clone(), ok, result, error };
            if let Err(e) = me.inner.send(&BackendMessage::HostCallResult(reply)) {
                log(&format!("cannot reply to host_call {}: {e}", m.id));
            }
            // an abort already zeroed the count
            if !aborted {
                set_busy(&me, &m.script_id, -1);
            }
        });
        return;
    }

    let (ok, result, error) = match m.capability {
        Capability::Model => {
            match model::execute(&m.method, &m.params, &origin, me.env().as_ref(), &mut notifier) {
                Ok(v) => (true, Some(v), None),
                Err(e) => (false, None, Some(e)),
            }
        }
        _ => unreachable!("handled on its own thread above"),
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

    // `model.set_hotspot` (§2.12): a *cross-instance* hotspot move re-dispatches
    // the moved-to placement with `changed = { hotspot: key }` after the reply
    // is on the wire (`args.id` addresses an `InstanceId` — M16). A script
    // moving its own hotspot gets no re-dispatch — it already knows, and the
    // same-tick self-echo is suppressed host-side.
    if ok && m.capability == Capability::Model && m.method == "set_hotspot" {
        if let Ok(args) = serde_json::from_value::<model::ModelSetHotspotArgs>(m.params.clone()) {
            if args.id.to_string() != m.script_id {
                if let Err(e) = me.run_instance_changed(
                    args.id,
                    Some(ChangedTrigger::Hotspot { hotspot: args.key }),
                ) {
                    log(&format!("set_hotspot re-dispatch: {e}"));
                }
            }
        }
    }
}

/// Count one more (`+1`) or one fewer (`-1`) long-running operation for a
/// script id and tell the front-end (`script-frames`), which shows a loader
/// while the count is above zero.
fn set_busy(me: &Supervisor, script_id: &str, delta: i32) {
    let mut payload: Option<Value> = None;
    me.env().with_app_state(&mut |state| {
        let mut frames = state.script_frames.lock().expect("frames mutex poisoned");
        let entry = frames.entry(script_id.to_string()).or_default();
        entry.script_id = script_id.to_string();
        entry.busy = (entry.busy as i64 + delta as i64).max(0) as u32;
        payload = Some(serde_json::to_value(&*entry).expect("ScriptFrameState serializes"));
    });
    if let Some(payload) = payload {
        me.env().emit("script-frames", payload);
    }
}

fn capability_name(c: Capability) -> &'static str {
    match c {
        Capability::Http => "http",
        Capability::Db => "db",
        Capability::Fs => "fs",
        Capability::Ai => "ai",
        Capability::Mail => "mail",
        Capability::Table => "table",
        Capability::Memory => "memory",
        Capability::Report => "report",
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
        self.start_with(Arc::new(TauriEnv { app }));
    }

    /// Spawn the sidecar against any environment (headless runs).
    pub fn start_with(&self, env: Arc<dyn HostEnv>) {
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
        let msg = build_run_script(&env.state, DispatchTarget::Entity(42), None).unwrap();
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
        assert!(build_run_script(&env.state, DispatchTarget::Entity(1), None).unwrap_err().contains("no entity"));

        scripted_entity(&env, 2, "class K {}");
        // a plain rect (not scripted) is rejected
        let r = firecanvas_core::Entity::new(
            0,
            EntityKind::Rect,
            firecanvas_core::Point::new(0.0, 0.0),
            firecanvas_core::Size::new(10.0, 10.0),
        );
        let mut doc = env.state.doc.lock().unwrap();
        doc.next_id = 3;
        let id = doc.add(r);
        drop(doc);
        assert!(build_run_script(&env.state, DispatchTarget::Entity(id), None).unwrap_err().contains("not scripted"));

        // empty source is rejected
        let e = env.state.doc.lock().unwrap().get_mut(2).unwrap().clone();
        let _ = e;
        let mut doc2 = env.state.doc.lock().unwrap();
        doc2.get_mut(2).unwrap().script.as_mut().unwrap().source = String::new();
        drop(doc2);
        assert!(build_run_script(&env.state, DispatchTarget::Entity(2), None).unwrap_err().contains("empty script"));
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
        sup.document_changed_external(Vec::new()); // must not panic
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
        crate::ops::set_selection(
            &env.state,
            ids.into_iter().map(|id| firecanvas_core::SelectionTarget::Entity { id }).collect(),
        );
    }

    // ------------------------------------------- prototype instance dispatch

    /// Seed a prototype + one root instance placement (prototype pinned at
    /// `proto_id`, placement at `instance_id` — M16 tree model).
    fn prototype_instance(env: &TestEnv, proto_id: u64, instance_id: u64, source: &str) {
        use firecanvas_core::{HotspotDef, HotspotMode, Prototype};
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
                ..Default::default()
            }],
            hotspots: vec![HotspotDef {
                key: "pointer".into(),
                label: "Pointer".into(),
                reference: [5.0, 0.0],
                mode: HotspotMode::Instance,
                ..Default::default()
            }],
            children: Vec::new(),
            ..Default::default()
        });
        assert_eq!(proto_id, 1);
        doc.next_instance_id = instance_id;
        let id = doc.add_root_instance(proto_id, [0.0, 0.0]);
        assert_eq!(id, instance_id);
        doc.find_instance_mut(instance_id).unwrap().property_values
            .insert("threshold".into(), serde_json::json!(85));
        doc.find_instance_mut(instance_id).unwrap().hotspot_values
            .insert("pointer".into(), [3.0, 4.0]);
    }

    #[test]
    fn build_run_script_resolves_prototype_instances() {
        let env = TestEnv::new();
        prototype_instance(&env, 1, 42, "class Gauge { onCreate(a) { return null; } }");
        let msg = build_run_script(
            &env.state,
            DispatchTarget::Instance(42),
            Some(ChangedTrigger::Property { property: "threshold".into() }),
        )
        .unwrap();

        // Source + class key resolve through the prototype; script id is the
        // instance id.
        assert_eq!(msg.script_id, "42");
        assert!(msg.source.as_deref().unwrap().contains("class Gauge"));
        assert!(msg.class_key.starts_with("class-"));

        // §2.12 extensions: identity, resolved properties (instance value
        // over default), resolved hotspots (memorized current over reference,
        // with the operation).
        assert_eq!(msg.prototype.as_ref().unwrap(), &PrototypeInfo { id: "1".into(), name: "gauge".into() });
        assert_eq!(msg.properties.as_ref().unwrap()["threshold"], serde_json::json!(85));
        let hs = msg.hotspots.as_ref().unwrap();
        assert_eq!(hs["pointer"]["current"], serde_json::json!([3.0, 4.0]));
        assert_eq!(hs["pointer"]["reference"], serde_json::json!([5.0, 0.0]));
        assert_eq!(hs["pointer"]["operation"], serde_json::json!("move"));
        assert_eq!(
            msg.changed,
            Some(ChangedTrigger::Property { property: "threshold".into() })
        );
        assert_eq!(msg.self_meta, serde_json::json!({ "instanceId": "42" }));

        // Wire shape matches protocol.ts guards (camelCase keys).
        let v = serde_json::to_value(&BackendMessage::RunScript(msg)).unwrap();
        assert_eq!(v["type"], "run_script");
        assert_eq!(v["scriptId"], "42");
        assert_eq!(v["prototype"], serde_json::json!({ "id": "1", "name": "gauge" }));
        assert_eq!(
            v["hotspots"]["pointer"],
            serde_json::json!({ "reference": [5.0, 0.0], "current": [3.0, 4.0], "operation": "move" })
        );
    }

    #[test]
    fn build_run_script_rejects_instances_of_empty_or_missing_prototypes() {
        let env = TestEnv::new();
        // Empty prototype source → clear error (nothing to dispatch yet).
        prototype_instance(&env, 1, 10, "");
        let err = build_run_script(&env.state, DispatchTarget::Instance(10), None).unwrap_err();
        assert!(err.contains("empty script source"), "{err}");
        // Missing prototype (dangling reference) → clear error.
        {
            let mut doc = env.state.doc.lock().unwrap();
            doc.remove_prototype(1);
        }
        let err = build_run_script(&env.state, DispatchTarget::Instance(10), None).unwrap_err();
        assert!(err.contains("references missing prototype"), "{err}");
        // Unknown instance id → clear error.
        let err = build_run_script(&env.state, DispatchTarget::Instance(999), None).unwrap_err();
        assert!(err.contains("no instance with id 999"), "{err}");
    }

    #[test]
    fn dispatch_all_includes_instances_skips_empty_sources() {
        let env = Arc::new(TestEnv::new());
        let sup = test_supervisor(&env);
        // Instance with a source (dispatchable) + instance without one +
        // a definition-owned placement (nested in a wrapper definition).
        prototype_instance(&env, 1, 21, "class Gauge {}");
        {
            let mut doc = env.state.doc.lock().unwrap();
            doc.next_prototype_id = 5;
            let empty_id = doc.add_prototype(firecanvas_core::Prototype {
                name: "empty".into(),
                ..Default::default()
            });
            doc.next_instance_id = 22;
            doc.add_root_instance(empty_id, [0.0, 0.0]);
            // wrapper (id 6) with a definition-owned placement of prototype 1
            let wrapper = doc.add_prototype(firecanvas_core::Prototype {
                id: 0,
                name: "wrapper".into(),
                ..Default::default()
            });
            doc.next_instance_id = 30;
            doc.add_child_instance(wrapper, 1, [0.0, 0.0]).unwrap();
        }
        // No live process: run_target fails per dispatch (logged) — the
        // contract under test is the *filtering* + the tree coverage: all
        // three placements are attempted (two dispatchable, one skipped).
        // The filtering itself is covered by build_run_script's error paths.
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
    fn e2e_every_builtin_prototype_draws() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        let env = Arc::new(TestEnv::new());
        let placed: Vec<(&str, u64)> = crate::prototypes::library::list()
            .iter()
            .map(|entry| {
                let proto = crate::prototypes::library::import(&env.state, entry.key).unwrap();
                let id = crate::prototypes::instantiate(&env.state, proto, 0.0, 0.0).unwrap();
                (entry.key, id)
            })
            .collect();
        let seeded = env.state.doc.lock().unwrap().prototypes.clone();
        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");

        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let pending: Vec<String> = {
                let frames = env.state.script_frames.lock().unwrap();
                placed
                    .iter()
                    .filter_map(|(key, id)| match frames.get(&id.to_string()) {
                        Some(f) if f.draw.as_ref().is_some_and(|d| !d.is_empty()) => None,
                        f => Some(format!("{key}: {:?}", f.and_then(|f| f.error.as_ref()))),
                    })
                    .collect()
            };
            if pending.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "built-ins without a frame: {pending:#?}");
            std::thread::sleep(Duration::from_millis(50));
        }
        sup.shutdown();
        // What the scripts declare is exactly what the library seeded
        // (declarations are applied before the first frame arrives).
        for (declared, seed) in env.state.doc.lock().unwrap().prototypes.iter().zip(&seeded) {
            assert_eq!(declared, seed, "built-in '{}' declares something else", seed.name);
        }
    }

    /// Poll until `done` or fail with `what`.
    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn frame_text(env: &TestEnv, id: u64) -> String {
        let frames = env.state.script_frames.lock().unwrap();
        let Some(draw) = frames.get(&id.to_string()).and_then(|f| f.draw.as_ref()) else {
            return String::new();
        };
        draw.iter()
            .filter_map(|c| match c {
                firecanvas_core::DrawCmd::Text { content, .. } => Some(content.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn e2e_abort_drops_a_slow_call_and_ignores_its_late_reply() {
        use std::io::{Read, Write};
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        // a server that answers only after a second
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                std::thread::sleep(Duration::from_millis(1500));
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            }
        });
        let env = Arc::new(TestEnv::new());
        let source = format!(
            r#"
            import {{ canvas, http }} from "firecanvas";
            export async function onCreate() {{
              try {{
                const r = await http.fetch("http://127.0.0.1:{port}/slow");
                return canvas.text(0, 0, "got " + r.status);
              }} catch (e) {{
                return canvas.text(0, 0, "failed " + e.message);
              }}
            }}
            "#
        );
        let proto = crate::prototypes::library::create_blank(&env.state, "Slow");
        env.state.doc.lock().unwrap().prototype_mut(proto).unwrap().source = source;
        let id = crate::prototypes::instantiate(&env.state, proto, 0.0, 0.0).unwrap();
        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");
        wait_for("the permission request", || !env.state.permissions.lock().unwrap().list().pending.is_empty());
        let grant = env.state.permissions.lock().unwrap().list().pending[0].grant.clone();
        env.state.permissions.lock().unwrap().grant(grant, None).unwrap();
        sup.restart_for_document();
        let busy = |env: &TestEnv| {
            env.state.script_frames.lock().unwrap().get(&id.to_string()).map_or(0, |f| f.busy)
        };
        wait_for("the call to be in flight", || busy(&env) == 1);
        let stopped = sup.abort(None);
        assert_eq!(stopped, vec![id.to_string()]);
        assert_eq!(busy(&env), 0, "the busy count is zeroed at once");
        assert_eq!(env.state.script_frames.lock().unwrap().get(&id.to_string()).unwrap().aborted, 1);
        wait_for("the script to settle with the abort", || frame_text(&env, id) == "failed aborted");
        // the slow server answers later: nothing changes, the count stays zero
        std::thread::sleep(Duration::from_millis(2000));
        assert_eq!(frame_text(&env, id), "failed aborted");
        assert_eq!(busy(&env), 0);
        sup.shutdown();
    }

    #[test]
    fn abort_of_selected_scripts_only_counts_their_calls() {
        let env = Arc::new(TestEnv::new());
        let sup = test_supervisor(&env);
        {
            let mut frames = env.state.script_frames.lock().unwrap();
            for (id, busy) in [("1", 2), ("2", 1)] {
                let f = frames.entry(id.to_string()).or_default();
                f.script_id = id.to_string();
                f.busy = busy;
            }
        }
        assert_eq!(sup.abort(Some(&["2".to_string()])), vec!["2".to_string()]);
        let frames = env.state.script_frames.lock().unwrap();
        assert_eq!((frames["1"].busy, frames["2"].busy), (2, 0));
        assert!(env.events().iter().any(|(n, p)| n == "script-frames" && p["script_id"] == "2"));
    }

    #[test]
    fn an_aborted_error_leaves_no_badge() {
        let env = Arc::new(TestEnv::new());
        scripted_entity(&env, 9, "class K {}");
        let sup = test_supervisor(&env);
        handle_host_message(
            &sup,
            HostMessage::Error(ErrorMessage {
                script_id: Some("9".into()),
                kind: crate::script::protocol::ErrorKind::Script,
                message: "aborted".into(),
                detail: None,
            }),
        );
        assert!(env.state.script_frames.lock().unwrap().get("9").is_none_or(|f| f.error.is_none()));
    }

    #[test]
    fn e2e_clock_refreshes_and_custom_declarations_reach_the_document() {
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        let env = Arc::new(TestEnv::new());
        let proto = crate::prototypes::library::create_blank(&env.state, "Custom clock");
        let source = r#"
            import { canvas } from "firecanvas";
            $REFRESH(60);
            export function onCreate({ properties }) {
              $TEXT("label", "Label", "now");
              return canvas.text(0, 0, properties.label + " " + new Date().toISOString());
            }
            export const onUpdate = ({ properties }) =>
              canvas.text(0, 0, properties.label + " " + new Date().toISOString());
        "#;
        env.state.doc.lock().unwrap().prototype_mut(proto).unwrap().source = source.into();
        let id = crate::prototypes::instantiate(&env.state, proto, 0.0, 0.0).unwrap();
        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");

        let mut seen = std::collections::HashSet::new();
        wait_for("three different timestamps", || {
            seen.insert(frame_text(&env, id));
            seen.len() > 3
        });
        let doc = env.state.doc.lock().unwrap();
        let p = doc.prototype(proto).unwrap();
        let keys: Vec<_> = p.properties.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["label"], "the script's declaration replaced the blank's");
        drop(doc);
        sup.shutdown();
    }

    #[test]
    fn e2e_a_feedback_cycle_of_links_is_cut_off() {
        use firecanvas_core::SlotRef;
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        let env = Arc::new(TestEnv::new());
        let source = r#"
            $INPUT("in", "In", 0);
            $OUTPUT("out", "Out", 0);
            export const onCreate = ({ inputs, outputs }) => { outputs.out = Number(inputs.in) + 1; };
            export const onUpdate = onCreate;
        "#;
        let proto = crate::prototypes::library::create_blank(&env.state, "Counter");
        env.state.doc.lock().unwrap().prototype_mut(proto).unwrap().source = source.into();
        let a = crate::prototypes::instantiate(&env.state, proto, 0.0, 0.0).unwrap();
        let b = crate::prototypes::instantiate(&env.state, proto, 50.0, 0.0).unwrap();
        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");
        wait_for("the slots to be declared", || {
            env.state.doc.lock().unwrap().prototype(proto).unwrap().slots.len() == 2
        });
        let end = |instance, slot: &str| SlotRef { instance, slot: slot.into() };
        for (from, to) in [(a, b), (b, a)] {
            let (_, changed) = interface::link_create(&env.state, end(from, "out"), end(to, "in")).unwrap();
            sup.run_changed_inputs(changed);
        }
        wait_for("the cycle to be reported", || {
            let frames = env.state.script_frames.lock().unwrap();
            frames.values().any(|f| f.error.as_ref().is_some_and(|e| e.message.contains("link cycle")))
        });
        sup.shutdown();
    }

    #[test]
    fn e2e_a_query_feeds_a_table_once_allowed() {
        use firecanvas_core::{ConnectionDef, DbDriver, SlotRef};
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        let file = std::env::temp_dir().join(format!("fc-e2e-{}.sqlite", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let def = ConnectionDef::new("sales", DbDriver::Sqlite, "", file.display().to_string(), "");
        for sql in ["create table t (region text, amount integer)", "insert into t values ('North', 41)"] {
            crate::capabilities::run_for_test(def.clone(), sql);
        }
        let env = Arc::new(TestEnv::new());
        let place = |key: &str| {
            let proto = crate::prototypes::library::import(&env.state, key).unwrap();
            crate::prototypes::instantiate(&env.state, proto, 0.0, 0.0).unwrap()
        };
        let (query, table) = (place("sql-source"), place("table"));
        env.state.doc.lock().unwrap().connections.push(def);
        for (key, value) in [("connection", "sales"), ("sql", "select * from t")] {
            crate::prototypes::property_set(&env.state, Some(query), None, key, &json!(value)).unwrap();
        }
        let end = |instance, slot: &str| SlotRef { instance, slot: slot.into() };
        interface::link_create(&env.state, end(query, "data"), end(table, "rows")).ok();
        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");

        wait_for("the permission request", || {
            !env.state.permissions.lock().unwrap().list().pending.is_empty()
        });
        // the slots exist once the scripts declared them (seeded already)
        interface::link_create(&env.state, end(query, "data"), end(table, "rows")).unwrap();
        let grant = env.state.permissions.lock().unwrap().list().pending[0].grant.clone();
        env.state.permissions.lock().unwrap().grant(grant, None).unwrap();
        sup.restart_for_document();
        wait_for("the table to show the row", || {
            let text = frame_text(&env, table);
            text.contains("North") && text.contains("41") && text.contains("region")
        });
        sup.shutdown();
        std::fs::remove_file(file).ok();
    }

    #[test]
    fn e2e_slider_drives_a_linked_display() {
        use firecanvas_core::SlotRef;
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipping e2e: bun not available");
            return;
        }
        let env = Arc::new(TestEnv::new());
        let place = |key: &str| {
            let proto = crate::prototypes::library::import(&env.state, key).unwrap();
            crate::prototypes::instantiate(&env.state, proto, 0.0, 0.0).unwrap()
        };
        let (slider, display) = (place("slider"), place("readout"));
        let sup = test_supervisor(&env);
        sup.ensure_running().expect("sidecar spawns");
        wait_for("both drawn", || {
            !frame_text(&env, slider).is_empty() && !frame_text(&env, display).is_empty()
        });

        let end = |instance, slot: &str| SlotRef { instance, slot: slot.into() };
        let (_, changed) = interface::link_create(&env.state, end(slider, "value"), end(display, "value")).unwrap();
        sup.run_changed_inputs(changed);
        wait_for("the display to show the slider", || frame_text(&env, display).contains("50"));

        // drag the knob to the far end (object-local coordinates)
        crate::prototypes::hotspot_set(&env.state, Some(slider), None, "knob", [210.0, 22.0]).unwrap();
        sup.run_instance_changed(slider, Some(ChangedTrigger::Hotspot { hotspot: "knob".into() })).unwrap();
        wait_for("the display to follow", || frame_text(&env, display).contains("100"));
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
