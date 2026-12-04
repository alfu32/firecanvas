//! Object prototypes & hotspots (DESIGN §5.3 as reworked by §5.4, D-019/D-025).
//!
//! A **prototype** is a first-class document citizen bundling a script
//! source, a base drawing (plain entities, prototype-local coordinates),
//! declared properties, hotspot definitions and **definition-owned child
//! placements** ([`InstanceNode`]s, shared by all instances — M16).
//!
//! Since M16 instances are [`InstanceNode`]s in a tree
//! (`Document.instances` roots + `Prototype.children`), NOT entities; see
//! `crate::instance`. The resolution rules below are kept (D-025):
//! - **Properties**: instance values win over prototype defaults
//!   ([`InstanceNode::resolved_properties`]). `Prototype`-scope edits change
//!   the shared default and propagate to every placement (backend ops layer);
//!   `Instance`-scope edits write only that instance's `property_values`.
//! - **Hotspots**: a hotspot has a prototype-local `reference` point (moved
//!   only in the prototype editor, or by the declaring script) and a
//!   *current* point. `Instance`-mode hotspots memorize it per instance
//!   ([`InstanceNode::hotspot_values`]); `Prototype`-mode hotspots share one
//!   ([`HotspotDef::current`]), resolving to the reference until dragged.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::instance::InstanceNode;
use crate::{Entity, EntityId};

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
    /// Nested placements owned by the DEFINITION (shared by all instances of
    /// this prototype — M16, D-025; per-instance child overrides are future
    /// work).
    pub children: Vec<InstanceNode>,
    /// Input / output slots (DESIGN §5.5, D-028).
    pub slots: Vec<SlotDef>,
    /// How clicks build a new instance (`$CONSTRUCTION`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub construction: Option<Construction>,
    /// `$SNAPSHOT`: an instance runs once and keeps what it produced.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub snapshot: bool,
    /// `$NOCACHE`: its results are not saved in the document.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub volatile: bool,
}

/// A slot's direction: inputs are fed by links, outputs feed them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlotDirection {
    #[default]
    Input,
    Output,
}

/// A prototype-level slot definition (D-028).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotDef {
    pub key: String,
    pub label: String,
    pub direction: SlotDirection,
    /// `Prototype`: one value shared by every instance (static member);
    /// `Instance`: a value per instance (field).
    pub scope: PropertyScope,
    /// Value used while nothing is linked (and no instance value is set).
    pub default: serde_json::Value,
    /// Declared by the script (`$INPUT`/`$OUTPUT`): the script owns it.
    pub declared: bool,
    /// The default the script last declared (tells user edits apart).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_default: Option<serde_json::Value>,
    /// This slot is the first of a series: every instance has as many as its
    /// property of this name says (see [`series_key`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub each: Option<String>,
    /// An input read by level (a toggle): while linked and nothing has
    /// arrived yet it reads [`PENDING`], not as unlinked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub level: bool,
}

/// What a linked level input reads before its source has said anything.
pub const PENDING: &str = "pending";

/// Not a limit of the design: a guard so that a mistyped count cannot freeze
/// the app.
pub const MAX_SERIES: usize = 10_000;

/// A count property read as a number of slots.
pub fn series_count(value: Option<&serde_json::Value>) -> usize {
    match value.and_then(serde_json::Value::as_f64) {
        Some(n) if n.is_finite() => (n.round().max(1.0) as usize).min(MAX_SERIES),
        _ => 1,
    }
}

/// `a`, `b`, … `z`, `aa`, `ab`, … for 1, 2, …
fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'a' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).expect("ascii")
}

/// The text before the letter of a lettered series (`set_a` → `set_`), or
/// `None` for a numbered one.
fn letter_prefix(first: &str) -> Option<&str> {
    let prefix = first.strip_suffix('a')?;
    (prefix.is_empty() || prefix.ends_with('_')).then_some(prefix)
}

/// The key of the `n`th slot (from 1) of the series whose first is `first`:
/// letters when `first` is `a` or ends in `_a`, else `pulse`, `pulse2`, ….
pub fn series_key(first: &str, n: usize) -> String {
    match letter_prefix(first) {
        Some(prefix) => format!("{prefix}{}", letters(n)),
        None if n == 1 => first.to_string(),
        None => format!("{first}{n}"),
    }
}

/// The position (from 1) of `key` in the series whose first is `first`.
pub fn series_index(first: &str, key: &str) -> Option<usize> {
    let n = match letter_prefix(first) {
        Some(prefix) => key.strip_prefix(prefix)?.bytes().try_fold(0usize, |n, c| {
            c.is_ascii_lowercase().then(|| n.saturating_mul(26).saturating_add((c - b'a') as usize + 1))
        })?,
        None if key == first => 1,
        None => {
            let digits = key.strip_prefix(first)?;
            if digits.starts_with('0') || digits == "1" || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            digits.parse().ok()?
        }
    };
    (1..=MAX_SERIES).contains(&n).then_some(n)
}

impl SlotDef {
    /// The `n`th slot of a series.
    pub fn nth(&self, n: usize) -> SlotDef {
        let mut slot = self.clone();
        slot.key = series_key(&self.key, n);
        let label = self.label.trim();
        slot.label = match letter_prefix(&self.key) {
            Some(_) => {
                let name = letters(n).to_uppercase();
                if label.is_empty() { name } else { format!("{label} {name}") }
            }
            None if n == 1 => label.to_string(),
            None => format!("{label} {n}"),
        };
        slot
    }
}

impl Default for SlotDef {
    fn default() -> Self {
        Self {
            key: String::new(),
            label: String::new(),
            direction: SlotDirection::Input,
            scope: PropertyScope::Instance,
            default: serde_json::Value::Null,
            declared: false,
            script_default: None,
            each: None,
            level: false,
        }
    }
}

/// How the first clicks of an interactive placement are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConstructionBase {
    /// One click: the position.
    #[default]
    Point,
    /// Two clicks: opposite corners (`width` / `height`).
    Box,
    /// Two clicks: start and end (`width` and direction).
    Segment,
    /// Two clicks: centre and radius (`width` / `height`).
    Circle,
}

/// Click construction of an instance: the base, then one click per hotspot.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Construction {
    pub base: ConstructionBase,
    pub steps: Vec<String>,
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
    /// On a text property: what the value names (`"apikey"`, `"ai-account"`,
    /// `"mail-account"`, `"db-connection"`: the editor offers the existing
    /// entries) or the kind of path it is (`"file"`, `"folder"`,
    /// `"save-file"`: the editor has Browse). Only the text is stored, and it
    /// grants no access. A field beside `kind`, not a kind of
    /// its own, so that older versions still open the document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Of a path: the file name extensions the picker offers (empty: all).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    /// Prototype-scope default / initial value for instances.
    pub default: serde_json::Value,
    /// Who may edit it and where the edit lands (see [`PropertyScope`]).
    pub scope: PropertyScope,
    /// Declared by the script (`$TEXT`, `$NUMBER`…): the script owns it.
    pub declared: bool,
    /// The default the script last declared (tells user edits apart).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_default: Option<serde_json::Value>,
}

impl Default for PrototypeProperty {
    fn default() -> Self {
        Self {
            key: String::new(),
            label: String::new(),
            kind: PropKind::Text,
            reference: None,
            extensions: Vec::new(),
            default: serde_json::Value::Null,
            scope: PropertyScope::Instance,
            declared: false,
            script_default: None,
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
    /// Text of several lines (`$TEXTAREA`).
    Multiline,
    /// A place on the map (`$LOCATION`): `{ name, lat, lon }`, or unset.
    Location,
    /// A button (`$BUTTON`): the value is when it was last pressed, in ms.
    Button,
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

/// A prototype-level hotspot definition (DESIGN §5.4 — v3; §5.3 fields kept).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotspotDef {
    /// Stable key (scripts read resolved positions under this key).
    pub key: String,
    /// Human label shown in the editor / on canvas.
    pub label: String,
    /// Reference point in **prototype-local** coordinates (moved only in the
    /// prototype editor). Operator anchor for v3; for `Prototype`-mode
    /// hotspots it doubles as the shared current point.
    pub reference: [f32; 2],
    /// Where the current point lives (see [`HotspotMode`]).
    pub mode: HotspotMode,
    /// Which affine operator the hotspot applies to its attached entities
    /// (derived at resolution from the stored current — never accumulated).
    pub operation: HotspotOperation,
    /// Canvas handle shape.
    pub shape: HotspotShape,
    /// RGBA handle color (0–255 per channel).
    pub color: [u8; 4],
    /// Prototype-drawing entity ids the operator transforms at resolution.
    pub attached: Vec<EntityId>,
    /// Shared current point of a `Prototype`-mode hotspot once dragged
    /// (`None` = at the reference).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<[f32; 2]>,
    /// Declared by the script (`$HOTSPOT`): the script owns it.
    pub declared: bool,
    /// Fraction of the object's `width` / `height` the points are measured
    /// from (`[1, 0]` = the top-right corner), so handles follow a resize.
    pub anchor: [f32; 2],
}

impl Default for HotspotDef {
    fn default() -> Self {
        Self {
            key: String::new(),
            label: String::new(),
            reference: [0.0, 0.0],
            mode: HotspotMode::Instance,
            operation: HotspotOperation::Move,
            shape: HotspotShape::Square,
            color: [255, 140, 0, 255],
            attached: Vec::new(),
            current: None,
            declared: false,
            anchor: [0.0, 0.0],
        }
    }
}

impl HotspotDef {
    /// Where the anchor sits for an object of these resolved property values;
    /// add it to a stored point to get object-local coordinates.
    pub fn anchor_offset<'a>(
        &self,
        property: impl Fn(&str) -> Option<&'a serde_json::Value>,
    ) -> [f32; 2] {
        let size = |key| property(key).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        [self.anchor[0] * size("width"), self.anchor[1] * size("height")]
    }

    /// The current point this hotspot resolves to given the instance's
    /// memorized values (prototype-local, §5.3 semantics).
    pub fn resolved_current(&self, values: &HashMap<String, [f32; 2]>) -> [f32; 2] {
        match self.mode {
            HotspotMode::Prototype => self.current.unwrap_or(self.reference),
            HotspotMode::Instance => values.get(&self.key).copied().unwrap_or(self.reference),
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

/// The core hotspot operator set (DESIGN §5.4, D-025): which affine operator
/// the hotspot applies to its attached entities at resolution. Derived from
/// the stored current point — never accumulated. Wire tags are camelCase
/// (`"move"`, `"scale"`, `"rotate"`, `"stretch"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HotspotOperation {
    /// Translate attached entities by `current − reference`.
    #[default]
    Move,
    /// Uniform scale about the attached-set bbox center by
    /// `|current−pivot| / |reference−pivot|`.
    Scale,
    /// Rotate about that center by
    /// `angle(current−pivot) − angle(reference−pivot)`.
    Rotate,
    /// Translate attached vertices on the +X side of `reference` by
    /// `current − reference`.
    Stretch,
}

/// Canvas handle shape of a hotspot (DESIGN §5.4). Wire tags camelCase
/// (`"triangleUp"`, `"square"`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HotspotShape {
    TriangleUp,
    #[default]
    Square,
    Circle,
    Diamond,
    TriangleDown,
}

impl Prototype {
    /// Look up a declared property by key.
    pub fn property(&self, key: &str) -> Option<&PrototypeProperty> {
        self.properties.iter().find(|p| p.key == key)
    }

    /// Look up a declared slot by key and direction.
    pub fn slot(&self, key: &str, direction: SlotDirection) -> Option<&SlotDef> {
        self.slots.iter().find(|s| s.key == key && s.direction == direction).or_else(|| {
            // a member of a series is described by its first
            self.slots
                .iter()
                .find(|s| s.direction == direction && s.each.is_some() && series_index(&s.key, key).is_some())
        })
    }

    /// Look up a declared hotspot by key.
    pub fn hotspot(&self, key: &str) -> Option<&HotspotDef> {
        self.hotspots.iter().find(|h| h.key == key)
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
            PropKind::Number | PropKind::Button => value.is_number(),
            PropKind::Location => value.is_null() || is_place(value),
            PropKind::Text | PropKind::Multiline => value.is_string(),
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
            PropKind::Location => "location",
            PropKind::Button => "button",
            PropKind::Text => "text",
            PropKind::Multiline => "multiline",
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

/// `{ lat, lon }` within the globe; a name may come with it.
fn is_place(value: &serde_json::Value) -> bool {
    let within = |key: &str, limit: f64| value.get(key).and_then(serde_json::Value::as_f64).is_some_and(|v| v.abs() <= limit);
    within("lat", 90.0) && within("lon", 180.0) && value.get("name").is_none_or(serde_json::Value::is_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entity, EntityKind, Point, Size};
    use serde_json::json;

    #[test]
    fn a_location_is_a_point_on_the_globe_or_unset() {
        let p = PrototypeProperty { key: "at".into(), kind: PropKind::Location, ..Default::default() };
        for good in [json!(null), json!({ "lat": 46.7, "lon": 23.6, "name": "Cluj" }), json!({ "lat": -90, "lon": 180 })] {
            assert!(p.validate_value(&good).is_ok(), "{good}");
        }
        for bad in [json!("Cluj"), json!({ "lat": 91, "lon": 0 }), json!({ "lat": 1 }), json!({ "lat": 1, "lon": 2, "name": 3 })] {
            assert!(p.validate_value(&bad).is_err(), "{bad}");
        }
    }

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
                    ..Default::default()
                },
                PrototypeProperty {
                    key: "unit".into(),
                    label: "Unit".into(),
                    kind: PropKind::Enum { options: vec!["C".into(), "F".into()] },
                    default: json!("C"),
                    scope: PropertyScope::Prototype,
                    ..Default::default()
                },
                PrototypeProperty {
                    key: "accent".into(),
                    label: "Accent".into(),
                    kind: PropKind::Color,
                    default: json!("#ff0000"),
                    scope: PropertyScope::Instance,
                    ..Default::default()
                },
            ],
            hotspots: vec![
                HotspotDef {
                    key: "pointer".into(),
                    label: "Pointer".into(),
                    reference: [5.0, 0.0],
                    mode: HotspotMode::Instance,
                    ..Default::default()
                },
                HotspotDef {
                    key: "pivot".into(),
                    label: "Pivot".into(),
                    reference: [0.0, 5.0],
                    mode: HotspotMode::Prototype,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    fn instance_node() -> InstanceNode {
        let mut n = InstanceNode::new(1, 7, [0.0, 0.0]);
        n.property_values.insert("threshold".into(), json!(90));
        n.hotspot_values.insert("pointer".into(), [3.0, 4.0]);
        n
    }

    #[test]
    fn resolved_properties_instance_over_prototype() {
        let p = proto();
        let r = instance_node();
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
        let bare = InstanceNode::new(1, 7, [0.0, 0.0]);
        let resolved = bare.resolved_properties(&p);
        assert_eq!(resolved["threshold"], json!(40));
        assert!(!bare.has_property_override("threshold"));
        assert!(r.has_property_override("threshold"));
    }

    #[test]
    fn resolved_hotspots_instance_current_and_prototype_reference() {
        let p = proto();
        let r = instance_node();
        let resolved = r.resolved_hotspots(&p);
        // Instance mode: memorized current point wins…
        assert_eq!(resolved["pointer"], [3.0, 4.0]);
        // …and falls back to the reference when never moved.
        let bare = InstanceNode::new(1, 7, [0.0, 0.0]);
        assert_eq!(bare.resolved_hotspots(&p)["pointer"], [5.0, 0.0]);
        // Prototype mode: shared — always the reference, values map ignored.
        let mut shared = instance_node();
        shared.hotspot_values.insert("pivot".into(), [9.0, 9.0]);
        assert_eq!(shared.resolved_hotspots(&p)["pivot"], [0.0, 5.0]);
        // HotspotDef::resolved_current mirrors both rules.
        assert_eq!(p.hotspot("pointer").unwrap().resolved_current(&r.hotspot_values), [3.0, 4.0]);
        assert_eq!(
            p.hotspot("pivot").unwrap().resolved_current(&shared.hotspot_values),
            [0.0, 5.0]
        );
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
    fn a_reference_is_a_text_property_that_says_what_it_names() {
        let old: PrototypeProperty = serde_json::from_value(json!({ "key": "key", "kind": { "kind": "text" } })).unwrap();
        assert_eq!(old.reference, None);
        assert!(serde_json::to_value(&old).unwrap().get("reference").is_none());
        let named = PrototypeProperty { reference: Some("apikey".into()), ..old };
        let wire = serde_json::to_value(&named).unwrap();
        assert_eq!(wire["kind"], json!({ "kind": "text" }));
        assert_eq!(wire["reference"], "apikey");
        assert_eq!(serde_json::from_value::<PrototypeProperty>(wire).unwrap(), named);
        let file = PrototypeProperty { reference: Some("file".into()), extensions: vec!["csv".into()], ..named.clone() };
        assert_eq!(serde_json::to_value(&file).unwrap()["extensions"], json!(["csv"]));
        // any name is a value: a missing entry is not an invalid document
        assert!(named.validate_value(&json!("gone")).is_ok());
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
        // Hotspot wire shape: lowercase mode tag + v3 operator/shape/color/
        // attached fields with their defaults.
        assert_eq!(value["hotspots"][0]["mode"], json!("instance"));
        assert_eq!(value["hotspots"][1]["mode"], json!("prototype"));
        assert_eq!(value["hotspots"][0]["operation"], json!("move"));
        assert_eq!(value["hotspots"][0]["shape"], json!("square"));
        assert_eq!(value["hotspots"][0]["color"], json!([255, 140, 0, 255]));
        assert_eq!(value["hotspots"][0]["attached"], json!([]));
        // Definition-owned child placements serialize as an empty array.
        assert_eq!(value["children"], json!([]));
        let back: Prototype = serde_json::from_value(value).unwrap();
        assert_eq!(back, proto());
    }

    #[test]
    fn hotspot_operation_and_shape_wire_tags() {
        for (op, tag) in [
            (HotspotOperation::Move, "move"),
            (HotspotOperation::Scale, "scale"),
            (HotspotOperation::Rotate, "rotate"),
            (HotspotOperation::Stretch, "stretch"),
        ] {
            assert_eq!(serde_json::to_value(op).unwrap(), json!(tag));
        }
        for (shape, tag) in [
            (HotspotShape::TriangleUp, "triangleUp"),
            (HotspotShape::Square, "square"),
            (HotspotShape::Circle, "circle"),
            (HotspotShape::Diamond, "diamond"),
            (HotspotShape::TriangleDown, "triangleDown"),
        ] {
            assert_eq!(serde_json::to_value(shape).unwrap(), json!(tag));
        }
        // Defaults: Move + Square.
        assert_eq!(HotspotOperation::default(), HotspotOperation::Move);
        assert_eq!(HotspotShape::default(), HotspotShape::Square);
    }
}
