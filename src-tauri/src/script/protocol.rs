//! Rust RPC types for the FireCanvas Bun script host — the mirror of
//! `script-runtime/PROTOCOL.md` (the contract) and `script-runtime/src/protocol.ts`
//! (the TS implementation). **Keep in sync with both** (same rule as the
//! `firecanvas.d.ts` sync requirement in DECISIONS.md, D-006..D-012 note).
//!
//! One host process per open document; JSON lines over the sidecar's
//! stdin/stdout. Every message is a JSON object with a `"type"` discriminator
//! (`#[serde(tag = "type", rename_all = "snake_case")]`); field names are
//! camelCase exactly as in `protocol.ts`.
//!
//! Message families:
//!
//!   Backend → Host : `run_script`, `ui_event`, `timer_fire`, `host_call_result`,
//!                    `stop_script`*, `document_changed`*, `shutdown`
//!   Host → Backend : `ready`*, `draw_list_frame`, `ui_frame`, `host_call`, `error`
//!
//! (`*` = documented PROTOCOL.md extensions.)
//!
//! Capability note: PROTOCOL.md §2.7 lists `capability ∈ "http" | "db" |
//! "fs" | "model"` — `model` is the DESIGN §5.2 / D-018 script-bridge
//! capability (§2.7.2), fully implemented in [`super::model`]; `http`/`fs`
//! resolve to clear `NotImplemented` results until M8, `db` until M9.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use firecanvas_core::DrawCmd;

// ---------------------------------------------------------------------------
// Small wire enums
// ---------------------------------------------------------------------------

/// Script language metadata flag (execution is identical — Bun transpiles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptLanguage {
    Ts,
    Js,
}

/// Component-UI panel placement (DESIGN.md §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiPlacement {
    #[default]
    Inspector,
    Overlay,
    Modal,
}

/// Capability carried by a `host_call`. `http`/`db`/`fs` are the PROTOCOL.md
/// §2.7 set; `model` is the D-018 / DESIGN §5.2 addition (documented mismatch
/// between PROTOCOL.md §2.7 and the design — accepted here).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Capability {
    Http,
    Db,
    Fs,
    Table,
    Memory,
    Report,
    Ai,
    Mail,
    Model,
}

/// `error.kind` (PROTOCOL.md §2.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Script,
    Timeout,
    WorkerCrash,
    Protocol,
    Host,
}

// ---------------------------------------------------------------------------
// UiNode — the serialized JSX element tree (D-014: open element names)
// ---------------------------------------------------------------------------

/// One child of a [`UiNode`]: a nested node, a string or a number.
/// (The host drops null/bool children and collapses fragments before send.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UiChild {
    Node(UiNode),
    Text(String),
    Number(f64),
}

/// A serialized element: component name, resolved props, children.
/// The webview's ComponentRegistry (`ui/src/uirender`, M6.7) resolves
/// `type` → a real React component; unknown names are rejected there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiNode {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub props: serde_json::Map<String, Value>,
    #[serde(default)]
    pub children: Vec<UiChild>,
}

// ---------------------------------------------------------------------------
// Backend → Host messages
// ---------------------------------------------------------------------------

/// `run_script` (§2.2): load or re-address a script instance.
/// First dispatch for a `scriptId` → `onCreate`; repeat → `onUpdate`.
///
/// Prototype/hotspot extensions (PROTOCOL.md §2.12, mirrored from
/// `script-runtime/src/protocol.ts` — keep in sync): the `prototype`,
/// `properties`, `hotspots` and `changed` fields are optional and only set
/// for prototype instances ([`firecanvas_core::PrototypeRef`]); plain
/// (own-script) scripted entities omit them (backward compatible — old
/// frames never carry the fields).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunScriptMsg {
    /// Instance id — one instance per placed entity (the entity id as string).
    pub script_id: String,
    /// Script class key (workers are pooled per class).
    pub class_key: String,
    /// Full script source; optional on re-dispatch of a known instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<ScriptLanguage>,
    /// Draw-surface size, canvas units.
    pub width: f64,
    pub height: f64,
    /// Instance payload (`args.data` in hooks).
    #[serde(default)]
    pub data: Value,
    /// Placement/init arguments (`args.init`).
    #[serde(default)]
    pub init: Value,
    /// Entity metadata (`args.self`).
    #[serde(rename = "self", default)]
    pub self_meta: Value,
    /// Prototype identity (`args.prototype`, §2.12) — `{ id, name }`, with
    /// the core `PrototypeId` serialized as a string. `None` = plain
    /// non-prototype instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prototype: Option<PrototypeInfo>,
    /// Resolved property values (`args.properties`, §2.12): instance values
    /// layered over prototype defaults — flat map, key → JSON value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<Value>,
    /// Resolved hotspot positions (`args.hotspots`, §2.12): key →
    /// `{ reference: [x, y], current: [x, y] }`, both prototype-local.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotspots: Option<Value>,
    /// Resolved input slot values (`args.inputs`, §2.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Value>,
    /// Shared (static) output values this instance should see (§2.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Value>,
    /// Change trigger for this re-dispatch (`args.changed`, §2.12): set when
    /// the update is a property set or hotspot move; absent on plain
    /// data/geometry refreshes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<ChangedTrigger>,
}

/// `args.prototype` on the wire (PROTOCOL.md §2.12): the core `PrototypeId`
/// as a string (scripts treat ids opaquely) plus the human name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeInfo {
    /// Core `PrototypeId`, serialized as a string on the wire.
    pub id: String,
    pub name: String,
}

/// `args.changed` re-dispatch trigger (PROTOCOL.md §2.12): which declared
/// property or hotspot caused this `onUpdate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChangedTrigger {
    /// Instance property set, or prototype-scope default propagated here.
    Property { property: String },
    /// Hotspot moved (instance current point or prototype reference).
    Hotspot { hotspot: String },
    /// An input slot's value changed.
    Slot { slot: String },
}

/// `ui_event` (§2.9): a control in the component UI panel changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiEventMsg {
    pub script_id: String,
    /// Control key (`key` prop in the JSX element).
    pub key: String,
    /// Registry component name that produced the event.
    pub component: String,
    pub value: Value,
    /// Full control state known to the backend (persisted in `.fcx`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<Value>,
}

/// `timer_fire` (§2.8): backend-driven tick for headless/testing use.
/// Forwarded verbatim — the backend never schedules scripts itself (D-006).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerFireMsg {
    pub script_id: String,
    pub timer_id: String,
}

/// `host_call_result` (§2.7 extension): reply to a `host_call`, same `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCallResultMsg {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Change-origin tag carried by `document_changed` (DESIGN.md §5.2, D-018).
/// `worker` is the `scriptId` of the script instance whose `model.*` mutation
/// produced the change, or a backend token (`"external"`, `"ui"`, …) for
/// non-script changes; `tick` echoes the originating `host_call.tick`
/// verbatim (`0` = not attributable to a script tick). The re-entrancy guard
/// itself is host-side (PROTOCOL.md §2.11) — the backend only tags/emits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeOrigin {
    pub worker: String,
    pub tick: u64,
}

/// `document_changed` (§2.11 extension, D-018): the open document changed.
/// The host re-dispatches `onUpdate` to live script instances under its own
/// re-entrancy guard; the event carries no payload beyond the origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentChangedMsg {
    pub origin: ChangeOrigin,
    /// Instances already re-run for this change: no second `onUpdate`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<String>,
}

/// `stop_script` (§2.3 extension): drop one instance. The host terminates
/// the class worker when this was its last instance (D-017b).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopScriptMsg {
    pub script_id: String,
}

/// `shutdown` (§2.4): graceful host shutdown (workers terminated, exit 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShutdownMsg {}

/// Union of everything the backend sends to the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BackendMessage {
    RunScript(RunScriptMsg),
    UiEvent(UiEventMsg),
    TimerFire(TimerFireMsg),
    HostCallResult(HostCallResultMsg),
    StopScript(StopScriptMsg),
    DocumentChanged(DocumentChangedMsg),
    Shutdown(ShutdownMsg),
}

// ---------------------------------------------------------------------------
// Host → Backend messages
// ---------------------------------------------------------------------------

/// `ready` (§2.1 extension): boot greeting. Anything on stdout before this is
/// a fatal boot failure (supervision marks scripted entities failed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadyMsg {
    pub version: u8,
}

/// `draw_list_frame` (§2.5): draw-surface update, already diffed by the host
/// (D-010 — `changed: false` first frames; the verdict is advisory-trusted).
/// `frame` is exactly the `DrawCmd` enum from `firecanvas-core::draw_list`;
/// `null` = the hook produced no draw update (e.g. `canvas.done()`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawListFrameMsg {
    pub script_id: String,
    /// Monotonic per-instance counter of *changed* frames.
    pub revision: u64,
    #[serde(default)]
    pub frame: Option<Vec<DrawCmd>>,
    pub changed: bool,
    /// The script failed before and has now run: drop its error.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recovered: bool,
}

/// `ui_frame` (§2.6): component-UI panel update, already diffed by the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiFrameMsg {
    pub script_id: String,
    pub revision: u64,
    #[serde(default)]
    pub ui: Option<UiNode>,
    #[serde(default)]
    pub placement: UiPlacement,
    pub changed: bool,
}

/// `host_call` (§2.7): capability call bridged to Rust. The Rust side is the
/// enforcement point (D-005): logging, capability gating, path jailing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCallMsg {
    pub id: String,
    /// Best-effort attribution: the entity id inside a hook dispatch, the
    /// class key otherwise (PROTOCOL.md §2.7).
    pub script_id: String,
    pub capability: Capability,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    /// The host's dispatch sequence number of the hook dispatch the call was
    /// made during; `0` when not inside a hook dispatch. Echoed verbatim on
    /// `document_changed.origin.tick` for mutations caused by this call
    /// (§2.7/§2.11 — the backend never computes ticks itself).
    #[serde(default)]
    pub tick: u64,
}

/// `error` (§2.10): per-entity failure surface — drives error badges (M6.9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorMessage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_id: Option<String>,
    pub kind: ErrorKind,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// `declarations` (§2.13): the interface an object script declared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclarationsMsg {
    pub script_id: String,
    #[serde(default)]
    pub declarations: Vec<Declaration>,
    #[serde(default)]
    pub refresh_ms: Option<u32>,
    #[serde(default)]
    pub construction: Option<firecanvas_core::Construction>,
    #[serde(default)]
    pub snapshot: bool,
    #[serde(default)]
    pub volatile: bool,
}

/// One `$…` declaration (`script-runtime/src/declare.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Declaration {
    Property {
        key: String,
        label: String,
        scope: firecanvas_core::PropertyScope,
        #[serde(flatten)]
        kind: firecanvas_core::PropKind,
        #[serde(default)]
        default: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        extensions: Vec<String>,
    },
    Hotspot {
        key: String,
        label: String,
        scope: firecanvas_core::PropertyScope,
        position: [f32; 2],
        shape: firecanvas_core::HotspotShape,
        color: [u8; 4],
        operation: firecanvas_core::HotspotOperation,
        #[serde(default)]
        anchor: [f32; 2],
    },
    Slot {
        key: String,
        label: String,
        scope: firecanvas_core::PropertyScope,
        direction: firecanvas_core::SlotDirection,
        #[serde(default)]
        default: Value,
        #[serde(default)]
        each: Option<String>,
        #[serde(default)]
        level: bool,
    },
}

/// `outputs` (§2.13): an instance's output slot values changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputsMsg {
    pub script_id: String,
    pub values: serde_json::Map<String, Value>,
}

/// Union of everything the host sends to the backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostMessage {
    Ready(ReadyMsg),
    DrawListFrame(DrawListFrameMsg),
    UiFrame(UiFrameMsg),
    HostCall(HostCallMsg),
    Error(ErrorMessage),
    Declarations(DeclarationsMsg),
    Outputs(OutputsMsg),
}

// ---------------------------------------------------------------------------
// Line codec
// ---------------------------------------------------------------------------

/// Serialize a backend message to one JSON line (including the `\n`).
pub fn backend_to_line(msg: &BackendMessage) -> String {
    serde_json::to_string(msg).expect("backend message serializes") + "\n"
}

/// Parse one host JSON line. Returns `None` for unknown `type` discriminators
/// (forward-compat: unknown messages are logged and skipped, never fatal —
/// a malformed line must not take the pipeline down, PROTOCOL.md §3).
pub fn parse_host_line(line: &str) -> Result<Option<HostMessage>, String> {
    let raw: Value = serde_json::from_str(line).map_err(|e| format!("malformed JSON line: {e}"))?;
    if !raw.is_object() {
        return Err("message must be a JSON object".into());
    }
    let tag = raw
        .get("type")
        .and_then(|t| t.as_str())
        .map(str::to_string)
        .ok_or_else(|| "message must carry a string \"type\"".to_string())?;
    if !matches!(
        tag.as_str(),
        "ready" | "draw_list_frame" | "ui_frame" | "host_call" | "error" | "declarations" | "outputs"
    ) {
        // Unknown host message type — tolerate (log upstream), skip.
        return Ok(None);
    }
    let msg: HostMessage =
        serde_json::from_value(raw).map_err(|e| format!("host message '{tag}' invalid: {e}"))?;
    Ok(Some(msg))
}

// ---------------------------------------------------------------------------
// Helper: class key for a scripted entity
// ---------------------------------------------------------------------------

/// FNV-1a 64-bit — a tiny dependency-free hash used to derive the script
/// class key from the source text: entities whose scripts are byte-identical
/// share one host worker (PROTOCOL.md §2.2, "workers are pooled per
/// classKey"). PROTOCOL leaves the class-key *policy* to the backend.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Class key for a script source: `class-<fnv1a64(source)>`. Entities with
/// identical source share a worker; edited scripts get a fresh class.
pub fn class_key_for_source(source: &str) -> String {
    format!("class-{:016x}", fnv1a64(source.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // -- Round-trip tests against the JSON samples in PROTOCOL.md §2 and
    //    the shapes serialized by script-runtime/src/protocol.ts (which are
    //    plain JSON.stringify of the typed objects). --------------------------

    #[test]
    fn ready_roundtrip() {
        let sample = json!({ "type": "ready", "version": 1 });
        let msg: HostMessage = serde_json::from_value(sample.clone()).unwrap();
        assert_eq!(msg, HostMessage::Ready(ReadyMsg { version: 1 }));
        assert_eq!(serde_json::to_value(&msg).unwrap(), sample);
    }

    #[test]
    fn run_script_roundtrip_full_sample() {
        let sample = json!({
            "type": "run_script",
            "scriptId": "entity-42",
            "classKey": "my-chart-class",
            "source": "class Chart { onCreate(a) { return a.canvas.rect(0,0,10,10); } }",
            "language": "ts",
            "width": 400.0,
            "height": 300.0,
            "data": { "rows": [1, 2, 3] },
            "init": { "placement": "canvas" },
            "self": { "entityId": "42" }
        });
        let msg: BackendMessage = serde_json::from_value(sample.clone()).unwrap();
        let BackendMessage::RunScript(inner) = &msg else { panic!("expected run_script") };
        assert_eq!(inner.script_id, "entity-42");
        assert_eq!(inner.class_key, "my-chart-class");
        assert_eq!(inner.language, Some(ScriptLanguage::Ts));
        assert_eq!(inner.width, 400.0);
        assert_eq!(serde_json::to_value(&msg).unwrap(), sample);

        // Repeat dispatch without source (PROTOCOL: "may be omitted").
        let repeat = json!({
            "type": "run_script",
            "scriptId": "entity-42",
            "classKey": "my-chart-class",
            "width": 400.0,
            "height": 300.0,
            "data": {},
            "init": {},
            "self": { "entityId": "42" }
        });
        let msg: RunScriptMsg = serde_json::from_value(repeat).unwrap();
        assert!(msg.source.is_none());
    }

    #[test]
    fn draw_list_frame_roundtrip_with_core_drawcmd() {
        // frame body = exactly core's DrawCmd serialization (PROTOCOL §2.5).
        let rect = DrawCmd::Rect {
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 300.0,
            fill: Some([30, 34, 42, 255]),
            stroke: None,
            stroke_width: 0.0,
            radius: 8.0,
        };
        let sample = json!({
            "type": "draw_list_frame",
            "scriptId": "entity-42",
            "revision": 3,
            "frame": [rect],
            "changed": true
        });
        let msg: HostMessage = serde_json::from_value(sample.clone()).unwrap();
        let HostMessage::DrawListFrame(inner) = &msg else { panic!("expected draw_list_frame") };
        assert_eq!(inner.revision, 3);
        assert_eq!(inner.frame.as_deref(), Some(&[rect][..]));
        assert_eq!(serde_json::to_value(&msg).unwrap(), sample);

        // `canvas.done()` → frame: null (PROTOCOL §2.5 / protocol.ts).
        let none = json!({
            "type": "draw_list_frame",
            "scriptId": "e1",
            "revision": 1,
            "frame": null,
            "changed": false
        });
        let msg: HostMessage = serde_json::from_value(none.clone()).unwrap();
        let HostMessage::DrawListFrame(inner) = &msg else { panic!("expected draw_list_frame") };
        assert!(inner.frame.is_none());
        assert_eq!(serde_json::to_value(&msg).unwrap(), none);
    }

    #[test]
    fn path_cmd_fill_default_matches_core_serde() {
        // D-017: Path.fill is #[serde(default)] in core — old frames without
        // it must deserialize (protocol.ts isDrawCmd accepts absent fill).
        let raw = json!({
            "type": "draw_list_frame",
            "scriptId": "e1",
            "revision": 1,
            "frame": [{ "type": "path", "points": [[0, 0], [10, 10]],
                        "color": [255, 0, 0, 255], "width": 2.0, "close": true }],
            "changed": true
        });
        let msg: DrawListFrameMsg = serde_json::from_value(raw).unwrap();
        match &msg.frame.unwrap()[0] {
            DrawCmd::Path { fill, .. } => assert_eq!(*fill, None),
            other => panic!("expected path, got {other:?}"),
        }
    }

    #[test]
    fn ui_frame_roundtrip() {
        let sample = json!({
            "type": "ui_frame",
            "scriptId": "entity-42",
            "revision": 1,
            "ui": {
                "type": "panel",
                "props": { "title": "Chart", "key": "root" },
                "children": [
                    { "type": "select",
                      "props": { "key": "kind", "label": "Chart kind",
                                 "options": ["line", "bar"] },
                      "children": [] }
                ]
            },
            "placement": "inspector",
            "changed": true
        });
        let msg: HostMessage = serde_json::from_value(sample.clone()).unwrap();
        let HostMessage::UiFrame(inner) = &msg else { panic!("expected ui_frame") };
        assert_eq!(inner.placement, UiPlacement::Inspector);
        let ui = inner.ui.as_ref().unwrap();
        assert_eq!(ui.kind, "panel");
        assert_eq!(ui.children.len(), 1);
        match &ui.children[0] {
            UiChild::Node(n) => assert_eq!(n.props["key"], json!("kind")),
            other => panic!("expected nested node, got {other:?}"),
        }
        assert_eq!(serde_json::to_value(&msg).unwrap(), sample);

        // ui: null + default placement tolerated (protocol.ts allows it).
        let bare = json!({
            "type": "ui_frame", "scriptId": "e1", "revision": 2,
            "ui": null, "changed": false
        });
        let msg: UiFrameMsg = serde_json::from_value(bare).unwrap();
        assert_eq!(msg.placement, UiPlacement::Inspector);
        assert!(msg.ui.is_none());
    }

    #[test]
    fn ui_node_mixed_children() {
        let node: UiNode = serde_json::from_value(json!({
            "type": "panel",
            "props": {},
            "children": ["hello", 42, { "type": "button", "props": { "key": "b" }, "children": [] }]
        }))
        .unwrap();
        assert_eq!(node.children.len(), 3);
        assert_eq!(node.children[0], UiChild::Text("hello".into()));
        assert_eq!(node.children[1], UiChild::Number(42.0));
        // Round-trip preserves the exact wire shape.
        let back = serde_json::to_value(&node).unwrap();
        let again: UiNode = serde_json::from_value(back).unwrap();
        assert_eq!(node, again);
    }

    #[test]
    fn host_call_and_result_roundtrip() {
        let call = json!({
            "type": "host_call", "id": "hc-1-9f3a", "scriptId": "entity-42",
            "capability": "http", "method": "fetch", "tick": 17,
            "params": { "url": "https://example.com", "init": { "method": "GET" } }
        });
        let msg: HostMessage = serde_json::from_value(call.clone()).unwrap();
        let HostMessage::HostCall(inner) = &msg else { panic!("expected host_call") };
        assert_eq!(inner.capability, Capability::Http);
        assert_eq!(inner.tick, 17);
        assert_eq!(serde_json::to_value(&msg).unwrap(), call);

        // model capability with the §2.7.2 sample (PascalCase kind + core Rect).
        let model_call = json!({
            "type": "host_call", "id": "hc-2-01ab", "scriptId": "entity-42",
            "capability": "model", "method": "query", "tick": 17,
            "params": { "kind": "Rect",
                        "within": { "origin": { "x": 0, "y": 0 },
                                    "size": { "width": 400, "height": 300 } },
                        "limit": 20 }
        });
        let msg: HostMessage = serde_json::from_value(model_call).unwrap();
        let HostMessage::HostCall(inner) = &msg else { panic!("expected host_call") };
        assert_eq!(inner.capability, Capability::Model);
        // tick defaults to 0 when the host omits it (tolerant).
        let no_tick: HostMessage = serde_json::from_value(json!({
            "type": "host_call", "id": "hc-3", "scriptId": "e1",
            "capability": "db", "method": "query", "params": {}
        }))
        .unwrap();
        match &no_tick {
            HostMessage::HostCall(c) => assert_eq!(c.tick, 0),
            _ => panic!("expected host_call"),
        }

        let ok = json!({
            "type": "host_call_result", "id": "hc-1-9f3a", "ok": true,
            "result": { "status": 200, "headers": {}, "body": "…" }
        });
        let msg: HostCallResultMsg = serde_json::from_value(ok.clone()).unwrap();
        assert_eq!(msg.id, "hc-1-9f3a");
        assert_eq!(msg.result.as_ref().unwrap()["status"], 200);
        assert!(msg.error.is_none());

        let err = json!({
            "type": "host_call_result", "id": "hc-1-9f3a", "ok": false,
            "error": "capability denied by user"
        });
        let msg: HostCallResultMsg = serde_json::from_value(err).unwrap();
        assert!(!msg.ok);
        assert!(msg.result.is_none());
        // Serialized shape matches protocol.ts (undefined fields omitted).
        let v = serde_json::to_value(&msg).unwrap();
        assert!(v.get("result").is_none());
    }

    #[test]
    fn timer_fire_ui_event_stop_shutdown_error_roundtrip() {
        let timer = json!({ "type": "timer_fire", "scriptId": "entity-42", "timerId": "poll" });
        let msg: BackendMessage = serde_json::from_value(timer.clone()).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), timer);

        let ev = json!({
            "type": "ui_event", "scriptId": "entity-42", "key": "region",
            "component": "select", "value": "EMEA",
            "ui": { "region": "EMEA", "threshold": 40 }
        });
        let msg: BackendMessage = serde_json::from_value(ev.clone()).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), ev);

        // ui_event without the optional ui map.
        let ev2: UiEventMsg =
            serde_json::from_value(json!({ "type": "ui_event", "scriptId": "e", "key": "k", "component": "select", "value": 1 }))
                .unwrap();
        assert!(ev2.ui.is_none());

        let stop = json!({ "type": "stop_script", "scriptId": "entity-42" });
        let msg: BackendMessage = serde_json::from_value(stop.clone()).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), stop);

        // document_changed (§2.11): origin {worker, tick} is required.
        let dc = json!({
            "type": "document_changed",
            "origin": { "worker": "entity-42", "tick": 17 }
        });
        let msg: BackendMessage = serde_json::from_value(dc.clone()).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), dc);
        // external change (user edit): worker token + tick 0.
        let dc2 = json!({
            "type": "document_changed",
            "origin": { "worker": "external", "tick": 0 }
        });
        let msg: BackendMessage = serde_json::from_value(dc2.clone()).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), dc2);
        // missing origin → parse error (typed BackendMessage path)
        assert!(serde_json::from_value::<BackendMessage>(json!({
            "type": "document_changed"
        }))
        .is_err());

        let msg: BackendMessage = serde_json::from_value(json!({ "type": "shutdown" })).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), json!({ "type": "shutdown" }));

        let err = json!({
            "type": "error", "scriptId": "entity-42", "kind": "script",
            "message": "boom\n    at onCreate (…)", "detail": "stack…"
        });
        let msg: HostMessage = serde_json::from_value(err.clone()).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), err);
        let HostMessage::Error(e) = msg else { panic!("expected error") };
        assert_eq!(e.kind, ErrorKind::Script);

        // All five error kinds parse (worker_crash → snake_case).
        for (raw, expected) in [
            ("script", ErrorKind::Script),
            ("timeout", ErrorKind::Timeout),
            ("worker_crash", ErrorKind::WorkerCrash),
            ("protocol", ErrorKind::Protocol),
            ("host", ErrorKind::Host),
        ] {
            let msg: HostMessage = serde_json::from_value(json!({
                "type": "error", "kind": raw, "message": "x"
            }))
            .unwrap();
            let HostMessage::Error(e) = msg else { panic!("expected error") };
            assert_eq!(e.kind, expected);
            assert!(e.script_id.is_none()); // optional attribution
        }
    }

    #[test]
    fn backend_message_enum_tags() {
        let m = BackendMessage::StopScript(StopScriptMsg { script_id: "7".into() });
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({ "type": "stop_script", "scriptId": "7" })
        );
        let m = BackendMessage::Shutdown(ShutdownMsg {});
        assert_eq!(serde_json::to_value(&m).unwrap(), json!({ "type": "shutdown" }));
        let m = BackendMessage::TimerFire(TimerFireMsg { script_id: "1".into(), timer_id: "t".into() });
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({ "type": "timer_fire", "scriptId": "1", "timerId": "t" })
        );
        let m = BackendMessage::DocumentChanged(DocumentChangedMsg {
            skip: Vec::new(),
            origin: ChangeOrigin { worker: "entity-9".into(), tick: 4 },
        });
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({ "type": "document_changed", "origin": { "worker": "entity-9", "tick": 4 } })
        );
    }

    #[test]
    fn run_script_prototype_fields_wire_shape() {
        // PROTOCOL.md §2.12 wire shape (mirrors script-runtime/src/protocol.ts
        // guards): prototype {id: string, name}, properties flat map,
        // hotspots {reference, current} pairs, changed trigger.
        let sample = json!({
            "type": "run_script",
            "scriptId": "42",
            "classKey": "class-abc",
            "source": "class Gauge {}",
            "width": 200.0,
            "height": 100.0,
            "data": {},
            "init": {},
            "self": { "entityId": "42" },
            "prototype": { "id": "7", "name": "gauge" },
            "properties": { "threshold": 85, "unit": "C" },
            "hotspots": { "pointer": { "reference": [5.0, 0.0], "current": [3.0, 4.0] } },
            "changed": { "hotspot": "pointer" }
        });
        let msg: BackendMessage = serde_json::from_value(sample.clone()).unwrap();
        let BackendMessage::RunScript(inner) = &msg else { panic!("expected run_script") };
        assert_eq!(inner.prototype.as_ref().unwrap().id, "7");
        assert_eq!(inner.properties.as_ref().unwrap()["threshold"], 85);
        assert_eq!(
            inner.hotspots.as_ref().unwrap()["pointer"]["current"],
            json!([3.0, 4.0])
        );
        assert_eq!(inner.changed, Some(ChangedTrigger::Hotspot { hotspot: "pointer".into() }));
        // Serialized shape matches the sample exactly (camelCase, optional
        // fields present).
        assert_eq!(serde_json::to_value(&msg).unwrap(), sample);

        // Property trigger variant.
        let msg: RunScriptMsg = serde_json::from_value(json!({
            "type": "run_script", "scriptId": "1", "classKey": "k",
            "width": 1.0, "height": 1.0, "data": {}, "init": {}, "self": {},
            "changed": { "property": "threshold" }
        }))
        .unwrap();
        assert_eq!(msg.changed, Some(ChangedTrigger::Property { property: "threshold".into() }));

        // Old-style message without the extensions still parses (backward
        // compatible), and they are omitted when None on serialize.
        let plain: RunScriptMsg = serde_json::from_value(json!({
            "type": "run_script", "scriptId": "1", "classKey": "k",
            "width": 1.0, "height": 1.0, "data": {}, "init": {}, "self": {}
        }))
        .unwrap();
        assert!(plain.prototype.is_none());
        assert!(plain.properties.is_none());
        assert!(plain.hotspots.is_none());
        assert!(plain.changed.is_none());
        let v = serde_json::to_value(&plain).unwrap();
        assert!(v.get("prototype").is_none());
        assert!(v.get("changed").is_none());

        // Malformed extension → parse error (fail loudly at the boundary,
        // same policy as protocol.ts).
        assert!(serde_json::from_value::<BackendMessage>(json!({
            "type": "run_script", "scriptId": "1", "classKey": "k",
            "width": 1.0, "height": 1.0, "data": {}, "init": {}, "self": {},
            "prototype": { "id": 7, "name": "gauge" }
        }))
        .is_err());
        assert!(serde_json::from_value::<BackendMessage>(json!({
            "type": "run_script", "scriptId": "1", "classKey": "k",
            "width": 1.0, "height": 1.0, "data": {}, "init": {}, "self": {},
            "changed": { "property": 5 }
        }))
        .is_err());
    }

    #[test]
    fn parse_host_line_lenient() {
        // Unknown type → None (skip, never fatal).
        assert!(parse_host_line(r#"{ "type": "future_msg", "x": 1 }"#).unwrap().is_none());
        // Malformed JSON → Err.
        assert!(parse_host_line("not json").is_err());
        // Missing type → Err.
        assert!(parse_host_line(r#"{ "x": 1 }"#).is_err());
        // Known type with wrong shape → Err.
        assert!(parse_host_line(r#"{ "type": "ready", "version": "nope" }"#).is_err());
        // Known type parses.
        assert!(parse_host_line(r#"{ "type": "ready", "version": 1 }"#).unwrap().is_some());
    }

    #[test]
    fn line_codec_roundtrip() {
        for m in [
            BackendMessage::RunScript(RunScriptMsg {
                script_id: "42".into(),
                class_key: "k".into(),
                source: Some("class C {}".into()),
                language: Some(ScriptLanguage::Ts),
                width: 100.0,
                height: 50.0,
                data: json!({}),
                init: json!({}),
                self_meta: json!({ "entityId": "42" }),
                prototype: None,
                properties: None,
                hotspots: None,
                changed: None,
                inputs: None,
                outputs: None,
            }),
            BackendMessage::HostCallResult(HostCallResultMsg {
                id: "hc-1".into(),
                ok: true,
                result: Some(json!(1)),
                error: None,
            }),
            BackendMessage::Shutdown(ShutdownMsg {}),
        ] {
            let line = backend_to_line(&m);
            assert!(line.ends_with('\n'));
            // The emitted line round-trips through the backend enum with the
            // same type tag.
            let typed: BackendMessage = serde_json::from_str(line.trim()).unwrap();
            assert_eq!(serde_json::to_value(&typed).unwrap()["type"],
                       serde_json::to_value(&m).unwrap()["type"]);
        }
    }

    #[test]
    fn class_key_is_stable_and_source_sensitive() {
        let a = class_key_for_source("class A {}");
        let b = class_key_for_source("class A {}");
        let c = class_key_for_source("class B {}");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with("class-"));
    }
}
