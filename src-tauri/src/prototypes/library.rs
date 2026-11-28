//! Built-in prototype library (D-026): read-only definitions that are COPIED
//! into the document on demand (`prototype.library.import`). The copy is a
//! normal prototype — editable, scriptable, saved inside the `.fcx`.
//!
//! Every built-in is a *scripted* prototype: its script draws the shape from
//! declared, instance-editable properties (Meshcraft-style object interface:
//! `onCreate(args)` / `onUpdate(args)` reading `args.properties`).

use firecanvas_core::{PropKind, PropertyScope, Prototype, PrototypeId, PrototypeProperty};
use serde::Serialize;
use serde_json::{json, Value};

use crate::state::AppState;

/// One library definition.
struct Builtin {
    key: &'static str,
    name: &'static str,
    category: &'static str,
    /// Default width / height.
    size: (u32, u32),
    /// Extra numeric properties: (key, label, default).
    numbers: &'static [(&'static str, &'static str, f64)],
    /// Body of `draw(args)`; sees `w`, `h`, `style`, `num(key, default)`.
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

const BUILTINS: &[Builtin] = &[
    Builtin {
        key: "rounded-rect",
        name: "Rounded rectangle",
        category: SHAPES,
        size: (160, 100),
        numbers: &[("radius", "Corner radius", 16.0)],
        body: r#"return canvas.rect(0, 0, w, h, { fill: style.fill, stroke: style.color, strokeWidth: style.width, radius: num("radius", 16) });"#,
    },
    Builtin {
        key: "ellipse",
        name: "Ellipse",
        category: SHAPES,
        size: (140, 100),
        numbers: &[],
        body: r#"return poly(ring(64, w / 2, h / 2, w / 2, h / 2));"#,
    },
    Builtin {
        key: "triangle",
        name: "Triangle",
        category: SHAPES,
        size: (120, 104),
        numbers: &[],
        body: r#"return poly([[w / 2, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "right-triangle",
        name: "Right triangle",
        category: SHAPES,
        size: (120, 100),
        numbers: &[],
        body: r#"return poly([[0, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "polygon",
        name: "Regular polygon",
        category: SHAPES,
        size: (120, 120),
        numbers: &[("sides", "Sides", 6.0)],
        body: r#"const n = Math.max(3, Math.min(64, Math.round(num("sides", 6))));
  return poly(ring(n, w / 2, h / 2, w / 2, h / 2));"#,
    },
    Builtin {
        key: "star",
        name: "Star",
        category: SHAPES,
        size: (120, 120),
        numbers: &[("points", "Points", 5.0), ("inner", "Inner radius %", 45.0)],
        body: r#"const n = Math.max(3, Math.min(64, Math.round(num("points", 5))));
  const k = Math.max(0.05, Math.min(1, num("inner", 45) / 100));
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
        numbers: &[("arm", "Arm width %", 34.0)],
        body: r#"const k = Math.max(0.05, Math.min(0.95, num("arm", 34) / 100));
  const x1 = (w * (1 - k)) / 2, x2 = w - x1, y1 = (h * (1 - k)) / 2, y2 = h - y1;
  return poly([[x1, 0], [x2, 0], [x2, y1], [w, y1], [w, y2], [x2, y2], [x2, h], [x1, h], [x1, y2], [0, y2], [0, y1], [x1, y1]]);"#,
    },
    Builtin {
        key: "arrow",
        name: "Block arrow",
        category: ARROWS,
        size: (160, 90),
        numbers: &[("head", "Head length", 56.0)],
        body: r#"const d = Math.max(0, Math.min(w, num("head", 56)));
  return poly([[0, h * 0.28], [w - d, h * 0.28], [w - d, 0], [w, h / 2], [w - d, h], [w - d, h * 0.72], [0, h * 0.72]]);"#,
    },
    Builtin {
        key: "double-arrow",
        name: "Double arrow",
        category: ARROWS,
        size: (180, 80),
        numbers: &[("head", "Head length", 44.0)],
        body: r#"const d = Math.max(0, Math.min(w / 2, num("head", 44)));
  return poly([[0, h / 2], [d, 0], [d, h * 0.28], [w - d, h * 0.28], [w - d, 0], [w, h / 2], [w - d, h], [w - d, h * 0.72], [d, h * 0.72], [d, h]]);"#,
    },
    Builtin {
        key: "chevron",
        name: "Chevron",
        category: ARROWS,
        size: (150, 80),
        numbers: &[("depth", "Depth", 36.0)],
        body: r#"const d = Math.max(0, Math.min(w / 2, num("depth", 36)));
  return poly([[0, 0], [w - d, 0], [w, h / 2], [w - d, h], [0, h], [d, h / 2]]);"#,
    },
    Builtin {
        key: "diamond",
        name: "Decision diamond",
        category: DIAGRAM,
        size: (140, 100),
        numbers: &[],
        body: r#"return poly([[w / 2, 0], [w, h / 2], [w / 2, h], [0, h / 2]]);"#,
    },
    Builtin {
        key: "parallelogram",
        name: "Parallelogram",
        category: DIAGRAM,
        size: (160, 90),
        numbers: &[("skew", "Skew", 32.0)],
        body: r#"const d = Math.max(0, Math.min(w, num("skew", 32)));
  return poly([[d, 0], [w, 0], [w - d, h], [0, h]]);"#,
    },
    Builtin {
        key: "trapezoid",
        name: "Trapezoid",
        category: DIAGRAM,
        size: (160, 90),
        numbers: &[("inset", "Top inset", 32.0)],
        body: r#"const d = Math.max(0, Math.min(w / 2, num("inset", 32)));
  return poly([[d, 0], [w - d, 0], [w, h], [0, h]]);"#,
    },
    Builtin {
        key: "callout",
        name: "Callout bubble",
        category: DIAGRAM,
        size: (180, 120),
        numbers: &[("tail", "Tail height", 28.0)],
        body: r#"const t = Math.max(0, Math.min(h, num("tail", 28)));
  const b = h - t;
  return poly([[0, 0], [w, 0], [w, b], [w * 0.4, b], [w * 0.18, h], [w * 0.22, b], [0, b]]);"#,
    },
    Builtin {
        key: "cylinder",
        name: "Database cylinder",
        category: DIAGRAM,
        size: (110, 130),
        numbers: &[],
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
        numbers: &[("value", "Value", 42198.0), ("delta", "Delta %", 12.4)],
        body: r##"const value = num("value", 0), delta = num("delta", 0);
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
        size: (280, 160),
        numbers: &[],
        body: r##"const data = String(args.properties?.values ?? "4,8,6,11,9").split(",").map(Number).filter(Number.isFinite);
  const max = Math.max(1, ...data), gap = 8, bw = (w - gap * (data.length + 1)) / Math.max(1, data.length);
  return [
    canvas.rect(0, 0, w, h, { fill: "#ffffffff", stroke: style.color, strokeWidth: style.width, radius: 8 }),
    ...data.map((v, i) => {
      const bh = (Math.max(0, v) / max) * (h - gap * 2);
      return canvas.rect(gap + i * (bw + gap), h - gap - bh, bw, bh, { fill: style.fill });
    }),
  ];"##,
    },
];

/// Declared text properties of the built-ins that take free-form data.
fn text_properties(key: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match key {
        "stat-card" => &[("title", "Title", "Revenue")],
        "bar-chart" => &[("values", "Values (comma separated)", "4,8,6,11,9")],
        _ => &[],
    }
}

fn default_fill(category: &str) -> &'static str {
    if category == DASHBOARD {
        "#bfdbfeff"
    } else {
        "#93c5fdff"
    }
}

/// The script of a shape prototype: shared prelude + the shape body.
fn script(width: u32, height: u32, fill: &str, body: &str) -> String {
    format!(
        r##"// Object script. `args.properties` holds this instance's property values;
// return the drawables, in local coordinates (0,0 = the instance origin).
import {{ canvas }} from "firecanvas";

function draw(args) {{
  const num = (key, fallback) => {{
    const v = Number(args.properties?.[key] ?? fallback);
    return Number.isFinite(v) ? v : fallback;
  }};
  const w = num("width", {width}), h = num("height", {height});
  const style = {{
    fill: args.properties?.fill ?? "{fill}",
    color: args.properties?.stroke ?? "#1e3a8aff",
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
  return draw(args);
}}

export function onUpdate(args) {{
  return draw(args);
}}
"##
    )
}

fn property(key: &str, label: &str, kind: PropKind, default: Value) -> PrototypeProperty {
    PrototypeProperty {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        default,
        scope: PropertyScope::Instance,
    }
}

fn standard_properties(width: u32, height: u32, fill: &str) -> Vec<PrototypeProperty> {
    vec![
        property("width", "Width", PropKind::Number, json!(width)),
        property("height", "Height", PropKind::Number, json!(height)),
        property("fill", "Fill", PropKind::Color, json!(fill)),
        property("stroke", "Stroke", PropKind::Color, json!("#1e3a8aff")),
        property("strokeWidth", "Stroke width", PropKind::Number, json!(2)),
    ]
}

fn definition(b: &Builtin) -> Prototype {
    let fill = default_fill(b.category);
    let mut properties = standard_properties(b.size.0, b.size.1, fill);
    for (key, label, default) in b.numbers {
        properties.push(property(key, label, PropKind::Number, json!(default)));
    }
    for (key, label, default) in text_properties(b.key) {
        properties.push(property(key, label, PropKind::Text, json!(default)));
    }
    Prototype {
        name: b.name.to_string(),
        source: script(b.size.0, b.size.1, fill, b.body),
        properties,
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
    let (w, h, fill) = (140, 90, "#93c5fdff");
    let body = r#"return poly([[0, 0], [w, 0], [w, h], [0, h]]);"#;
    let prototype = Prototype {
        name: name.to_string(),
        source: script(w, h, fill, body),
        properties: standard_properties(w, h, fill),
        ..Default::default()
    };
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
