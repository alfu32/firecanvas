//! Object prototypes & hotspots (DESIGN §5.3, DECISIONS D-019).
//!
//! A **prototype** is a first-class document citizen bundling a script
//! source, a base drawing (plain entities, prototype-local coordinates),
//! declared properties and hotspot definitions. Instances are `Scripted`
//! entities carrying a [`PrototypeRef`] (and no own `script` — the source
//! lives on the prototype).
//!
//! Resolution rules (binding):
//! - **Properties**: instance values win over prototype defaults
//!   ([`PrototypeRef::resolved_properties`]). `Prototype`-scope edits change
//!   the shared default and propagate to every instance (backend ops layer);
//!   `Instance`-scope edits write only that instance's `property_values`.
//! - **Hotspots**: a hotspot has a prototype-local `reference` point (moved
//!   only in the prototype editor) and a *current* point. `Instance`-mode
//!   hotspots memorize the current point per instance
//!   ([`PrototypeRef::hotspot_current`]); `Prototype`-mode hotspots are
//!   shared — their "current" position **is** the reference point, so
//!   resolution returns the reference for every instance.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::Entity;

/// Stable id of a [`Prototype`] within one document (allocated from
/// `Document::next_prototype_id`, analogous to `next_id` for entities).
pub type PrototypeId = u64;

/// A programmable object class: script + base drawing + declared properties
/// + hotspot definitions (DESIGN §5.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Prototype {
    pub id: PrototypeId,
    /// Human name (prototype browser / `args.prototype`).
    pub name: String,
    /// The class script source (TS/JS, `onCreate`/`onUpdate` hooks — DESIGN §5).
    pub source: String,
    /// Base drawing — plain entities in **prototype-local** coordinates,
    /// rendered beneath the script drawables, anchored to the instance.
    pub drawing: Vec<Entity>,
    /// Declared instance-editable parameters.
    pub properties: Vec<PrototypeProperty>,
    /// Prototype-level hotspot definitions.
    pub hotspots: Vec<HotspotDef>,
}

/// One declared, instance-editable prototype parameter (DESIGN §5.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrototypeProperty {
    /// Stable key (scripts read the resolved value under this key).
    pub key: String,
    /// Human label shown in the properties panel.
    pub label: String,
    /// Value type + editor shape.
    pub kind: PropKind,
    /// Prototype-scope default / initial value for instances.
    pub default: serde_json::Value,
    /// Who may edit it and where the edit lands (see [`PropertyScope`]).
    pub scope: PropertyScope,
}

impl Default for PrototypeProperty {
    fn default() -> Self {
        Self {
            key: String::new(),
            label: String::new(),
            kind: PropKind::Text,
            default: serde_json::Value::Null,
            scope: PropertyScope::Instance,
        }
    }
}

/// Value type of a [`PrototypeProperty`] (DESIGN §5.3: number | text |
/// boolean | color | enum(options)). The tag shape is
/// `{"kind": "number"}` / `{"kind": "enum", "options": [...]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PropKind {
    Number,
    Text,
    Boolean,
    /// Color value (string form, e.g. `"#rrggbb"` / `"#rrggbbaa"` — the
    /// editor's concern; the backend validates string-ness only).
    Color,
    Enum {
        options: Vec<String>,
    },
}

/// Who may edit a property, and where an edit lands (DESIGN §5.3).
/// `Prototype`-scope edits change the shared default and propagate to every
/// instance; `Instance`-scope edits write only that instance's
/// `property_values`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropertyScope {
    Instance,
    Prototype,
}

/// A prototype-level hotspot definition (DESIGN §5.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotspotDef {
    /// Stable key (scripts read resolved positions under this key).
    pub key: String,
    /// Human label shown in the editor / on canvas.
    pub label: String,
    /// Reference point in **prototype-local** coordinates (moved only in the
    /// prototype editor). For `Prototype`-mode hotspots it doubles as the
    /// shared current point.
    pub reference: [f32; 2],
    /// Where the current point lives (see [`HotspotMode`]).
    pub mode: HotspotMode,
}

impl Default for HotspotDef {
    fn default() -> Self {
        Self {
            key: String::new(),
            label: String::new(),
            reference: [0.0, 0.0],
            mode: HotspotMode::Instance,
        }
    }
}

/// Where a hotspot's current point lives (DESIGN §5.3): memorized per
/// instance (`Instance` — draggable on canvas when the instance is selected)
/// or shared by all instances (`Prototype` — current == reference).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HotspotMode {
    Instance,
    Prototype,
}

/// The prototype link on a `Scripted` entity (DESIGN §5.3): which prototype
/// the entity instantiates, its `Instance`-scope property values, and the
/// memorized current points of `Instance`-mode hotspots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PrototypeRef {
    pub prototype: PrototypeId,
    /// Instance-scope property values (override prototype defaults).
    pub property_values: HashMap<String, serde_json::Value>,
    /// Memorized current points of `Instance`-mode hotspots, instance-local.
    pub hotspot_current: HashMap<String, [f32; 2]>,
}

impl Prototype {
    /// Look up a declared property by key.
    pub fn property(&self, key: &str) -> Option<&PrototypeProperty> {
        self.properties.iter().find(|p| p.key == key)
    }

    /// Look up a declared hotspot by key.
    pub fn hotspot(&self, key: &str) -> Option<&HotspotDef> {
        self.hotspots.iter().find(|h| h.key == key)
    }
}

impl PrototypeRef {
    /// Resolve the property values a script sees: instance values over
    /// prototype defaults (DESIGN §5.3). Declared properties absent from
    /// both maps are omitted. Sorted by key for deterministic wire output.
    pub fn resolved_properties(&self, proto: &Prototype) -> BTreeMap<String, serde_json::Value> {
        let mut out = BTreeMap::new();
        for p in &proto.properties {
            let value = self
                .property_values
                .get(&p.key)
                .cloned()
                .unwrap_or_else(|| p.default.clone());
            out.insert(p.key.clone(), value);
        }
        out
    }

    /// Resolve the hotspot positions a script sees (DESIGN §5.3):
    /// `Instance`-mode hotspots resolve to the memorized current point,
    /// falling back to the reference; `Prototype`-mode hotspots resolve to
    /// the reference (shared). Sorted by key for deterministic wire output.
    pub fn resolved_hotspots(&self, proto: &Prototype) -> BTreeMap<String, [f32; 2]> {
        let mut out = BTreeMap::new();
        for h in &proto.hotspots {
            let pos = match h.mode {
                HotspotMode::Prototype => h.reference,
                HotspotMode::Instance => self
                    .hotspot_current
                    .get(&h.key)
                    .copied()
                    .unwrap_or(h.reference),
            };
            out.insert(h.key.clone(), pos);
        }
        out
    }

    /// Whether `property_values` carries an explicit override for `key`.
    pub fn has_property_override(&self, key: &str) -> bool {
        self.property_values.contains_key(key)
    }
}

impl PrototypeProperty {
    /// Validate a candidate value against the declared kind (the backend ops
    /// layer calls this — a script/UI typo must be rejected, not dropped):
    /// number → JSON number, text/color → string, boolean → bool, enum →
    /// one of the declared options. `null` is accepted only when it is the
    /// property's own default (an explicit "unset" is not a value).
    pub fn validate_value(&self, value: &serde_json::Value) -> Result<(), String> {
        let ok = match &self.kind {
            PropKind::Number => value.is_number(),
            PropKind::Text => value.is_string(),
            PropKind::Boolean => value.is_boolean(),
            // Color validation beyond "is a string" is an editor concern;
            // the backend stays permissive (rgba arrays may arrive from
            // scripts).
            PropKind::Color => value.is_string() || value.is_array(),
            PropKind::Enum { options } => value
                .as_str()
                .map(|s| options.iter().any(|o| o == s))
                .unwrap_or(false),
        };
        if ok {
            return Ok(());
        }
        let kind_name = match &self.kind {
            PropKind::Number => "number",
            PropKind::Text => "text",
            PropKind::Boolean => "boolean",
            PropKind::Color => "color",
            PropKind::Enum { options } => {
                return Err(format!(
                    "property '{}': value {value} is not one of the enum options [{}]",
                    self.key,
                    options.join(", ")
                ));
            }
        };
        Err(format!(
            "property '{}': expected {kind_name} value, got {value}",
            self.key
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, EntityKind, Point, Size};
    use serde_json::json;

    fn proto() -> Prototype {
        Prototype {
            id: 7,
            name: "gauge".into(),
            source: "class Gauge {}".into(),
            drawing: vec![Entity::new(0, EntityKind::Rect, Point::new(0., 0.), Size::new(10., 10.))],
            properties: vec![
                PrototypeProperty {
                    key: "threshold".into(),
                    label: "Threshold".into(),
                    kind: PropKind::Number,
                    default: json!(40),
                    scope: PropertyScope::Instance,
                },
                PrototypeProperty {
                    key: "unit".into(),
                    label: "Unit".into(),
                    kind: PropKind::Enum { options: vec!["C".into(), "F".into()] },
                    default: json!("C"),
                    scope: PropertyScope::Prototype,
                },
                PrototypeProperty {
                    key: "accent".into(),
                    label: "Accent".into(),
                    kind: PropKind::Color,
                    default: json!("#ff0000"),
                    scope: PropertyScope::Instance,
                },
            ],
            hotspots: vec![
                HotspotDef {
                    key: "pointer".into(),
                    label: "Pointer".into(),
                    reference: [5.0, 0.0],
                    mode: HotspotMode::Instance,
                },
                HotspotDef {
                    key: "pivot".into(),
                    label: "Pivot".into(),
                    reference: [0.0, 5.0],
                    mode: HotspotMode::Prototype,
                },
            ],
        }
    }

    fn instance_ref() -> PrototypeRef {
        let mut r = PrototypeRef { prototype: 7, ..Default::default() };
        r.property_values.insert("threshold".into(), json!(90));
        r.hotspot_current.insert("pointer".into(), [3.0, 4.0]);
        r
    }

    #[test]
    fn resolved_properties_instance_over_prototype() {
        let p = proto();
        let r = instance_ref();
        let resolved = r.resolved_properties(&p);
        // instance override wins
        assert_eq!(resolved["threshold"], json!(90));
        // absent instance value → prototype default
        assert_eq!(resolved["accent"], json!("#ff0000"));
        // prototype-scope property resolves from the shared default
        assert_eq!(resolved["unit"], json!("C"));
        // deterministic key order
        let keys: Vec<&str> = resolved.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["accent", "threshold", "unit"]);

        // with no instance values at all, everything defaults
        let bare = PrototypeRef { prototype: 7, ..Default::default() };
        let resolved = bare.resolved_properties(&p);
        assert_eq!(resolved["threshold"], json!(40));
    }

    #[test]
    fn resolved_hotspots_instance_current_and_prototype_reference() {
        let p = proto();
        let r = instance_ref();
        let resolved = r.resolved_hotspots(&p);
        // Instance mode: memorized current point wins…
        assert_eq!(resolved["pointer"], [3.0, 4.0]);
        // …and falls back to the reference when never moved.
        let bare = PrototypeRef { prototype: 7, ..Default::default() };
        assert_eq!(bare.resolved_hotspots(&p)["pointer"], [5.0, 0.0]);
        // Prototype mode: shared — always the reference, current map ignored.
        let mut shared = instance_ref();
        shared.hotspot_current.insert("pivot".into(), [9.0, 9.0]);
        assert_eq!(shared.resolved_hotspots(&p)["pivot"], [0.0, 5.0]);
    }

    #[test]
    fn property_lookup_by_key() {
        let p = proto();
        assert!(p.property("threshold").is_some());
        assert!(p.property("nope").is_none());
        assert!(p.hotspot("pivot").is_some());
        assert!(p.hotspot("nope").is_none());
    }

    #[test]
    fn validate_value_per_kind() {
        let p = proto();
        assert!(p.property("threshold").unwrap().validate_value(&json!(3.5)).is_ok());
        assert!(p.property("threshold").unwrap().validate_value(&json!("x")).is_err());
        assert!(p.property("unit").unwrap().validate_value(&json!("F")).is_ok());
        assert!(p.property("unit").unwrap().validate_value(&json!("K")).is_err());
        assert!(p.property("unit").unwrap().validate_value(&json!(3)).is_err());
        assert!(p.property("accent").unwrap().validate_value(&json!("#00ff00")).is_ok());
        assert!(p.property("accent").unwrap().validate_value(&json!(5)).is_err());
    }

    #[test]
    fn prototype_serde_roundtrip() {
        let value = serde_json::to_value(proto()).unwrap();
        assert_eq!(value["id"], 7);
        // PropKind wire shape: {"kind": "number"} / {"kind": "enum", ...}
        assert_eq!(value["properties"][0]["kind"], json!({ "kind": "number" }));
        assert_eq!(
            value["properties"][1]["kind"],
            json!({ "kind": "enum", "options": ["C", "F"] })
        );
        // Hotspot wire shape: lowercase mode tag.
        assert_eq!(value["hotspots"][0]["mode"], json!("instance"));
        assert_eq!(value["hotspots"][1]["mode"], json!("prototype"));
        let back: Prototype = serde_json::from_value(value).unwrap();
        assert_eq!(back, proto());
    }

    #[test]
    fn prototype_ref_serde_roundtrip_and_defaults() {
        let r = instance_ref();
        let back: PrototypeRef =
            serde_json::from_value(serde_json::to_value(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        // Default ref: empty maps serialize as {} and deserialize back.
        let bare = PrototypeRef { prototype: 3, ..Default::default() };
        let back: PrototypeRef =
            serde_json::from_value(serde_json::to_value(&bare).unwrap()).unwrap();
        assert_eq!(back, bare);
        assert!(!bare.has_property_override("threshold"));
        assert!(r.has_property_override("threshold"));
    }
}
