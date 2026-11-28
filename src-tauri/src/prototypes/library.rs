//! Built-in prototype library (D-026): read-only definitions that are COPIED
//! into the document on demand (`prototype.library.import`). The copy is a
//! normal prototype — editable, scriptable, saved inside the `.fcx`.
//!
//! Every built-in is a *scripted* prototype declaring its interface with the
//! `$…` API (D-028), so a copy of its source carries its properties, handles
//! and slots with it. The same table seeds the prototype, so the interface is
//! known before the script first runs (click construction needs it).

use firecanvas_core::{
    Construction, ConstructionBase, HotspotDef, HotspotMode, HotspotShape, PropKind, PropertyScope,
    Prototype, PrototypeId, PrototypeProperty, SlotDef, SlotDirection,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::state::AppState;

/// A declared property: key, label, default.
#[derive(Clone, Copy)]
enum Prop {
    Number(&'static str, &'static str, f64),
    Text(&'static str, &'static str, &'static str),
    Color(&'static str, &'static str, &'static str),
    /// The first choice is the default.
    Choice(&'static str, &'static str, &'static [&'static str]),
}

/// A drag handle, measured from `anchor` (fraction of width / height).
#[derive(Clone, Copy)]
struct Spot {
    key: &'static str,
    label: &'static str,
    anchor: [f32; 2],
    at: [f32; 2],
}

/// One library definition.
struct Builtin {
    key: &'static str,
    name: &'static str,
    category: &'static str,
    /// Default width / height.
    size: (u32, u32),
    /// How clicks construct it; the hotspot is the step that follows.
    base: ConstructionBase,
    /// Properties besides the standard size and style ones.
    properties: &'static [Prop],
    hotspot: Option<Spot>,
    /// Slots: key, label.
    inputs: &'static [(&'static str, &'static str)],
    outputs: &'static [(&'static str, &'static str)],
    refresh_ms: Option<u32>,
    /// Body of `draw(args)`; sees `w`, `h`, `style`, `num(key, default)`,
    /// `handle(key)`.
    body: &'static str,
}

/// `prototype.library.list` item.
#[derive(Debug, Clone, Serialize)]
pub struct LibraryEntry {
    pub key: &'static str,
    pub name: &'static str,
    pub category: &'static str,
}

const SHAPES: &str = "Shapes";
const ARROWS: &str = "Arrows";
const DIAGRAM: &str = "Diagram";
const DASHBOARD: &str = "Dashboard";
const INPUTS: &str = "Inputs";

const BUILTINS: &[Builtin] = &[
    Builtin {
        key: "rounded-rect",
        name: "Rounded rectangle",
        category: SHAPES,
        size: (160, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "radius", label: "Corner radius", anchor: [0.0, 0.0], at: [16.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"return canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: Math.max(0, Math.min(w / 2, h / 2, handle("radius")[0])) });"#,
    },
    Builtin {
        key: "ellipse",
        name: "Ellipse",
        category: SHAPES,
        size: (140, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"return poly(ring(64, w / 2, h / 2, w / 2, h / 2));"#,
    },
    Builtin {
        key: "triangle",
        name: "Triangle",
        category: SHAPES,
        size: (120, 104),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"return poly([[w / 2, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "right-triangle",
        name: "Right triangle",
        category: SHAPES,
        size: (120, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"return poly([[0, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "polygon",
        name: "Regular polygon",
        category: SHAPES,
        size: (120, 120),
        base: ConstructionBase::Circle,
        properties: &[Prop::Number("sides", "Sides", 6.0)],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const n = Math.max(3, Math.min(64, Math.round(num("sides", 6))));
  return poly(ring(n, w / 2, h / 2, w / 2, h / 2));"#,
    },
    Builtin {
        key: "star",
        name: "Star",
        category: SHAPES,
        size: (120, 120),
        base: ConstructionBase::Circle,
        properties: &[Prop::Number("points", "Points", 5.0)],
        hotspot: Some(Spot { key: "inner", label: "Inner radius", anchor: [0.5, 0.5], at: [15.9, -21.8] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const n = Math.max(3, Math.min(64, Math.round(num("points", 5))));
  const [ix, iy] = handle("inner");
  const k = Math.max(0.05, Math.min(1, Math.hypot((ix - w / 2) / (w / 2 || 1), (iy - h / 2) / (h / 2 || 1))));
  const pts = [];
  for (let i = 0; i < n * 2; i++) {
    const a = -Math.PI / 2 + (i * Math.PI) / n;
    const r = i % 2 ? k : 1;
    pts.push([w / 2 + Math.cos(a) * (w / 2) * r, h / 2 + Math.sin(a) * (h / 2) * r]);
  }
  return poly(pts);"#,
    },
    Builtin {
        key: "cross",
        name: "Cross",
        category: SHAPES,
        size: (120, 120),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "arm", label: "Arm width", anchor: [0.0, 0.0], at: [40.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const x1 = Math.max(0, Math.min(w * 0.475, handle("arm")[0])), x2 = w - x1, y1 = (x1 * h) / (w || 1), y2 = h - y1;
  return poly([[x1, 0], [x2, 0], [x2, y1], [w, y1], [w, y2], [x2, y2], [x2, h], [x1, h], [x1, y2], [0, y2], [0, y1], [x1, y1]]);"#,
    },
    Builtin {
        key: "arrow",
        name: "Block arrow",
        category: ARROWS,
        size: (160, 90),
        base: ConstructionBase::Segment,
        properties: &[],
        hotspot: Some(Spot { key: "head", label: "Head length", anchor: [1.0, 0.0], at: [-56.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const d = Math.max(0, Math.min(w, w - handle("head")[0]));
  return poly([[0, h * 0.28], [w - d, h * 0.28], [w - d, 0], [w, h / 2], [w - d, h], [w - d, h * 0.72], [0, h * 0.72]]);"#,
    },
    Builtin {
        key: "double-arrow",
        name: "Double arrow",
        category: ARROWS,
        size: (180, 80),
        base: ConstructionBase::Segment,
        properties: &[],
        hotspot: Some(Spot { key: "head", label: "Head length", anchor: [0.0, 0.0], at: [44.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const d = Math.max(0, Math.min(w / 2, handle("head")[0]));
  return poly([[0, h / 2], [d, 0], [d, h * 0.28], [w - d, h * 0.28], [w - d, 0], [w, h / 2], [w - d, h], [w - d, h * 0.72], [d, h * 0.72], [d, h]]);"#,
    },
    Builtin {
        key: "chevron",
        name: "Chevron",
        category: ARROWS,
        size: (150, 80),
        base: ConstructionBase::Segment,
        properties: &[],
        hotspot: Some(Spot { key: "depth", label: "Depth", anchor: [1.0, 0.0], at: [-36.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const d = Math.max(0, Math.min(w / 2, w - handle("depth")[0]));
  return poly([[0, 0], [w - d, 0], [w, h / 2], [w - d, h], [0, h], [d, h / 2]]);"#,
    },
    Builtin {
        key: "diamond",
        name: "Decision diamond",
        category: DIAGRAM,
        size: (140, 100),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"return poly([[w / 2, 0], [w, h / 2], [w / 2, h], [0, h / 2]]);"#,
    },
    Builtin {
        key: "parallelogram",
        name: "Parallelogram",
        category: DIAGRAM,
        size: (160, 90),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "skew", label: "Skew", anchor: [0.0, 0.0], at: [32.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const d = Math.max(0, Math.min(w, handle("skew")[0]));
  return poly([[d, 0], [w, 0], [w - d, h], [0, h]]);"#,
    },
    Builtin {
        key: "trapezoid",
        name: "Trapezoid",
        category: DIAGRAM,
        size: (160, 90),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "inset", label: "Top inset", anchor: [0.0, 0.0], at: [32.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const d = Math.max(0, Math.min(w / 2, handle("inset")[0]));
  return poly([[d, 0], [w - d, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "callout",
        name: "Callout bubble",
        category: DIAGRAM,
        size: (180, 120),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: Some(Spot { key: "tail", label: "Tail tip", anchor: [0.0, 1.0], at: [32.0, 0.0] }),
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const b = h * 0.77;
  const [tx, ty] = handle("tail");
  return poly([[0, 0], [w, 0], [w, b], [w * 0.4, b], [tx, ty], [w * 0.22, b], [0, b]]);"#,
    },
    Builtin {
        key: "cylinder",
        name: "Database cylinder",
        category: DIAGRAM,
        size: (110, 130),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"const ry = Math.min(h / 4, w / 5);
  const arc = (cy, from, to) => Array.from({ length: 25 }, (_, i) => {
    const a = from + ((to - from) * i) / 24;
    return [w / 2 + Math.cos(a) * (w / 2), cy + Math.sin(a) * ry];
  });
  return [
    poly([...arc(ry, Math.PI, Math.PI * 2), ...arc(h - ry, 0, Math.PI)]),
    poly(ring(48, w / 2, ry, w / 2, ry)),
  ];"#,
    },
    Builtin {
        key: "stat-card",
        name: "Stat card",
        category: DASHBOARD,
        size: (220, 120),
        base: ConstructionBase::Box,
        properties: &[Prop::Number("value", "Value", 42198.0), Prop::Number("delta", "Delta %", 12.4), Prop::Text("title", "Title", "Revenue")],
        hotspot: None,
        inputs: &[("value", "Value")],
        outputs: &[],
        refresh_ms: None,
        body: r##"const fed = Number(args.inputs.value ?? NaN);
  const value = Number.isFinite(fed) ? fed : num("value", 0), delta = num("delta", 0);
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(16, 28, String(args.properties?.title ?? "Revenue"), { size: 13, color: "#475569ff", weight: 600 }),
    canvas.text(16, 74, value.toLocaleString("en-US"), { size: 32, color: "#0f172aff", weight: 700 }),
    canvas.text(16, h - 16, (delta < 0 ? "▼ " : "▲ ") + Math.abs(delta).toFixed(1) + "%", { size: 13, color: delta < 0 ? "#dc2626ff" : "#16a34aff" }),
  ];"##,
    },
    Builtin {
        key: "bar-chart",
        name: "Bar chart",
        category: DASHBOARD,
        size: (260, 160),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("values", "Values (comma separated)", "4,8,6,11,9")],
        hotspot: None,
        inputs: &[("values", "Values")],
        outputs: &[],
        refresh_ms: None,
        body: r##"const source = args.inputs.values ?? args.properties.values ?? "";
  const data = (Array.isArray(source) ? source : String(source).split(",")).map(Number).filter(Number.isFinite);
  const max = Math.max(1, ...data), gap = 8, bw = (w - gap * (data.length + 1)) / Math.max(1, data.length);
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    ...data.map((v, i) => {
      const bh = (Math.max(0, v) / max) * (h - gap * 2);
      return canvas.rect(gap + i * (bw + gap), h - gap - bh, bw, bh, { fill: style.fill });
    }),
  ];"##,
    },
    Builtin {
        key: "readout",
        name: "Value display",
        category: DASHBOARD,
        size: (200, 80),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Value")],
        hotspot: None,
        inputs: &[("value", "Value")],
        outputs: &[],
        refresh_ms: None,
        body: r##"const value = args.inputs.value;
  const shown = value === null || value === undefined ? "—" : typeof value === "object" ? JSON.stringify(value) : String(value);
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 8 }),
    canvas.text(12, 22, String(args.properties.title), { size: 12, color: "#475569ff", weight: 600 }),
    canvas.text(12, h - 18, shown.slice(0, 64), { size: 22, color: "#0f172aff", weight: 700 }),
  ];"##,
    },
    Builtin {
        key: "clock",
        name: "Clock",
        category: DASHBOARD,
        size: (260, 70),
        base: ConstructionBase::Box,
        properties: &[Prop::Choice("format", "Format", &["time", "date", "iso"])],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: Some(1000),
        body: r##"const now = new Date();
  const shown = { time: now.toLocaleTimeString(), date: now.toLocaleDateString(), iso: now.toISOString() };
  return [
    canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: 10 }),
    canvas.text(16, h / 2 + 8, shown[args.properties.format] ?? shown.time, { size: 24, color: "#0f172aff", weight: 700 }),
  ];"##,
    },
    Builtin {
        key: "slider",
        name: "Slider",
        category: INPUTS,
        size: (220, 44),
        base: ConstructionBase::Box,
        properties: &[Prop::Text("title", "Title", "Level"), Prop::Number("min", "Minimum", 0.0), Prop::Number("max", "Maximum", 100.0)],
        hotspot: Some(Spot { key: "knob", label: "Value knob", anchor: [0.0, 0.5], at: [110.0, 0.0] }),
        inputs: &[],
        outputs: &[("value", "Value")],
        refresh_ms: None,
        body: r##"const min = num("min", 0), max = num("max", 100);
  const t = Math.max(0, Math.min(1, (handle("knob")[0] - 10) / Math.max(1, w - 20)));
  const value = Math.round(min + t * (max - min));
  args.outputs.value = value;
  const x = 10 + t * (w - 20);
  return [
    canvas.rect(0, h / 2 - 3, w, 6, { fill: "#cbd5e1ff", radius: 3 }),
    canvas.rect(0, h / 2 - 3, x, 6, { fill: style.fill, radius: 3 }),
    canvas.circle(x, h / 2, 9, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width }),
    canvas.text(0, h / 2 - 14, `${args.properties.title}: ${value}`, { size: 13, color: "#0f172aff" }),
  ];"##,
    },
];

fn default_fill(category: &str) -> &'static str {
    if category == DASHBOARD || category == INPUTS {
        "#bfdbfeff"
    } else {
        "#93c5fdff"
    }
}

/// Size, then style, then the shape's own properties.
fn all_properties(
    (width, height): (u32, u32),
    fill: &'static str,
    own: &[Prop],
) -> Vec<Prop> {
    let mut out = vec![
        Prop::Number("width", "Width", f64::from(width)),
        Prop::Number("height", "Height", f64::from(height)),
        Prop::Color("fill", "Fill", fill),
        Prop::Color("stroke", "Stroke", "#1e3a8aff"),
        Prop::Number("strokeWidth", "Stroke width", 2.0),
    ];
    out.extend_from_slice(own);
    out
}

/// A string literal usable in both JavaScript and the generated source.
fn js(s: &str) -> String {
    Value::from(s).to_string()
}

/// A number as JSON sees it from a script: integers without a fraction.
fn number(n: f64) -> Value {
    if n.fract() == 0.0 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn declaration(prop: &Prop) -> String {
    match *prop {
        Prop::Number(k, l, d) => format!("$NUMBER({}, {}, {});", js(k), js(l), number(d)),
        Prop::Text(k, l, d) => format!("$TEXT({}, {}, {});", js(k), js(l), js(d)),
        Prop::Color(k, l, d) => format!("$COLOR({}, {}, {});", js(k), js(l), js(d)),
        Prop::Choice(k, l, choices) => {
            let list: Vec<String> = choices.iter().map(|c| js(c)).collect();
            format!("$LIST({}, [{}], {});", js(k), list.join(", "), js(l))
        }
    }
}

fn definition_property(prop: &Prop) -> PrototypeProperty {
    let (key, label, kind, default) = match *prop {
        Prop::Number(k, l, d) => (k, l, PropKind::Number, number(d)),
        Prop::Text(k, l, d) => (k, l, PropKind::Text, json!(d)),
        Prop::Color(k, l, d) => (k, l, PropKind::Color, json!(d)),
        Prop::Choice(k, l, c) => {
            let options = c.iter().map(|s| s.to_string()).collect();
            (k, l, PropKind::Enum { options }, json!(c[0]))
        }
    };
    PrototypeProperty {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        script_default: Some(default.clone()),
        default,
        scope: PropertyScope::Instance,
        declared: true,
    }
}

const HANDLE_COLOR: [u8; 4] = [255, 140, 0, 255];

/// The script of a built-in: declarations + shared prelude + the shape body.
fn script(b: &Builtin) -> String {
    let fill = default_fill(b.category);
    let (width, height) = b.size;
    let mut top = vec![];
    if let Some(ms) = b.refresh_ms {
        top.push(format!("$REFRESH({ms}); // call onUpdate periodically"));
    }
    let base = format!("{:?}", b.base).to_lowercase();
    let steps = b.hotspot.map(|s| format!(", {}", js(s.key))).unwrap_or_default();
    top.push(format!("$CONSTRUCTION({}{steps}); // clicks that place a new one", js(&base)));

    let mut declared: Vec<String> =
        all_properties(b.size, fill, b.properties).iter().map(declaration).collect();
    if let Some(s) = b.hotspot {
        declared.push(format!(
            "$HOTSPOT([{}, {}], {}, {}, $HOTSPOT_SHAPE_DIAMOND, \"#ff8c00ff\", {{ anchor: [{}, {}] }});",
            number(s.at[0].into()), number(s.at[1].into()), js(s.key), js(s.label),
            number(s.anchor[0].into()), number(s.anchor[1].into()),
        ));
    }
    declared.extend(b.inputs.iter().map(|(k, l)| format!("$INPUT({}, {});", js(k), js(l))));
    declared.extend(b.outputs.iter().map(|(k, l)| format!("$OUTPUT({}, {});", js(k), js(l))));

    format!(
        r##"// Object script. Declare the interface with $TEXT, $NUMBER, $CHECKBOX,
// $COLOR, $LIST, $HOTSPOT, $INPUT and $OUTPUT: at the top level a value is
// shared by every instance, inside onCreate each instance has its own.
// Return the drawables, in local coordinates (0,0 = the instance origin).
import {{ canvas }} from "firecanvas";

{top}

function draw(args) {{
  const num = (key, fallback) => {{
    const v = Number(args.properties[key] ?? fallback);
    return Number.isFinite(v) ? v : fallback;
  }};
  const handle = (key) => args.hotspots[key].current;
  const w = num("width", {width}), h = num("height", {height});
  const style = {{
    fill: args.properties.fill,
    color: args.properties.stroke,
    width: num("strokeWidth", 2),
  }};
  const poly = (points) => canvas.path(points, {{ ...style, close: true }});
  const ring = (n, cx, cy, rx, ry) => Array.from({{ length: n }}, (_, i) => {{
    const a = -Math.PI / 2 + (i * 2 * Math.PI) / n;
    return [cx + Math.cos(a) * rx, cy + Math.sin(a) * ry];
  }});
  {body}
}}

export function onCreate(args) {{
  {declared}
  return draw(args);
}}

export function onUpdate(args) {{
  return draw(args);
}}
"##,
        top = top.join("\n"),
        body = b.body,
        declared = declared.join("\n  "),
    )
}

fn definition(b: &Builtin) -> Prototype {
    let fill = default_fill(b.category);
    let hotspots = b
        .hotspot
        .iter()
        .map(|s| HotspotDef {
            key: s.key.to_string(),
            label: s.label.to_string(),
            reference: s.at,
            anchor: s.anchor,
            mode: HotspotMode::Instance,
            shape: HotspotShape::Diamond,
            color: HANDLE_COLOR,
            declared: true,
            ..Default::default()
        })
        .collect();
    let slot = |direction: SlotDirection| {
        move |(key, label): &(&str, &str)| SlotDef {
            key: key.to_string(),
            label: label.to_string(),
            direction,
            declared: true,
            script_default: Some(Value::Null),
            ..Default::default()
        }
    };
    Prototype {
        name: b.name.to_string(),
        source: script(b),
        properties: all_properties(b.size, fill, b.properties)
            .iter()
            .map(definition_property)
            .collect(),
        hotspots,
        slots: b
            .inputs
            .iter()
            .map(slot(SlotDirection::Input))
            .chain(b.outputs.iter().map(slot(SlotDirection::Output)))
            .collect(),
        construction: Some(Construction {
            base: b.base,
            steps: b.hotspot.iter().map(|s| s.key.to_string()).collect(),
        }),
        ..Default::default()
    }
}

/// All built-ins, in display order.
pub fn list() -> Vec<LibraryEntry> {
    BUILTINS
        .iter()
        .map(|b| LibraryEntry { key: b.key, name: b.name, category: b.category })
        .collect()
}

/// Copy built-in `key` into the document. A prototype that already carries the
/// built-in's name is reused (so repeated inserts share one definition).
pub fn import(state: &AppState, key: &str) -> Result<PrototypeId, String> {
    let builtin = BUILTINS
        .iter()
        .find(|b| b.key == key)
        .ok_or_else(|| format!("no built-in prototype '{key}'"))?;
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    if let Some(existing) = doc.prototypes.iter().find(|p| p.name == builtin.name) {
        return Ok(existing.id);
    }
    Ok(doc.add_prototype(definition(builtin)))
}

/// A new, empty-handed prototype: a starter script drawing a rectangle from
/// its width/height/fill properties, ready to be edited.
pub fn create_blank(state: &AppState, name: &str) -> PrototypeId {
    let blank = Builtin {
        key: "blank",
        name: "blank",
        category: SHAPES,
        size: (140, 90),
        base: ConstructionBase::Box,
        properties: &[],
        hotspot: None,
        inputs: &[],
        outputs: &[],
        refresh_ms: None,
        body: r#"return poly([[0, 0], [w, 0], [w, h], [0, h]]);"#,
    };
    let prototype = Prototype { name: name.to_string(), ..definition(&blank) };
    state
        .doc
        .lock()
        .expect("document mutex poisoned")
        .add_prototype(prototype)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_names_are_unique() {
        let mut keys: Vec<_> = BUILTINS.iter().map(|b| b.key).collect();
        let mut names: Vec<_> = BUILTINS.iter().map(|b| b.name).collect();
        keys.sort();
        keys.dedup();
        names.sort();
        names.dedup();
        assert_eq!(keys.len(), BUILTINS.len());
        assert_eq!(names.len(), BUILTINS.len());
    }

    #[test]
    fn import_copies_once_and_stays_editable() {
        let state = AppState::new();
        let a = import(&state, "star").unwrap();
        assert_eq!(import(&state, "star").unwrap(), a);
        let doc = state.doc.lock().unwrap();
        let p = doc.prototype(a).unwrap();
        assert!(p.property("points").is_some() && p.property("width").is_some());
        assert!(p.source.contains("onCreate"));
        assert_eq!(doc.prototypes.len(), 1);
    }

    #[test]
    fn unknown_key_errors() {
        assert!(import(&AppState::new(), "nope").is_err());
    }

    #[test]
    fn blank_prototypes_are_distinct() {
        let state = AppState::new();
        assert_ne!(create_blank(&state, "A"), create_blank(&state, "A"));
    }

    #[test]
    fn exploding_a_script_drawn_object_is_refused() {
        let state = AppState::new();
        let proto = import(&state, "star").unwrap();
        let id = crate::prototypes::instantiate(&state, proto, 0.0, 0.0).unwrap();
        assert!(crate::prototypes::prototype_explode(&state, id).is_err());
        assert!(state.doc.lock().unwrap().find_instance(id).is_some());
    }
}
