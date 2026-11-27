//! Minimal JSON Schema validation for command args (DESIGN.md §8.1).
//!
//! We only need the subset of JSON Schema that `schemars` emits for our flat
//! arg structs: `type`, `properties`, `required`, `items`, `enum`,
//! `additionalProperties` (checked when `false`). Anything else passes —
//! the registry is the enforcement point, not a general validator.

use serde_json::Value;

/// Validate `value` against `schema`; `where_` names the value in error
/// messages (e.g. `args.points[2]`).
pub fn validate(value: &Value, schema: &Value, where_: &str) -> Result<(), String> {
    // Empty schema (or missing) accepts everything.
    let obj = match schema.as_object() {
        Some(o) if !o.is_empty() => o,
        _ => return Ok(()),
    };

    // ---- enum (checked before type: enum members are self-describing)
    if let Some(enum_vals) = obj.get("enum").and_then(|v| v.as_array()) {
        if !enum_vals.contains(value) {
            return Err(format!(
                "{where_}: value {value} not in enum [{}]",
                enum_vals
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        return Ok(());
    }

    // ---- type
    let type_ok = |t: &str, v: &Value| match t {
        "string" => v.is_string(),
        "number" => v.is_number(),
        // JSON Schema "integer": a number with zero fractional part
        // (so 3.0 passes, 3.5 does not).
        "integer" => v.as_f64().map(|f| f.fract() == 0.0).unwrap_or(false),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => true,
    };
    match obj.get("type") {
        Some(Value::String(t)) => {
            if !type_ok(t, value) {
                return Err(format!("{where_}: expected {t}, got {}", kind_of(value)));
            }
        }
        Some(Value::Array(ts)) => {
            let any = ts
                .iter()
                .filter_map(|t| t.as_str())
                .any(|t| type_ok(t, value));
            if !any {
                return Err(format!(
                    "{where_}: expected one of [{}], got {}",
                    ts.iter().filter_map(|t| t.as_str()).collect::<Vec<_>>().join(", "),
                    kind_of(value)
                ));
            }
        }
        _ => {}
    }

    // ---- object recursion
    if value.is_object() {
        let map = value.as_object().expect("checked");
        for key in required_keys(obj) {
            if !map.contains_key(key) {
                return Err(format!("{where_}: missing required property '{key}'"));
            }
        }
        if let Some(props) = obj.get("properties").and_then(|v| v.as_object()) {
            for (key, prop_schema) in props {
                if let Some(v) = map.get(key) {
                    validate(v, prop_schema, &format!("{where_}.{key}"))?;
                }
            }
        }
        if obj.get("additionalProperties") == Some(&Value::Bool(false)) {
            let allowed: Vec<&String> = obj
                .get("properties")
                .and_then(|v| v.as_object())
                .map(|m| m.keys().collect())
                .unwrap_or_default();
            for key in map.keys() {
                if !allowed.contains(&key) {
                    return Err(format!("{where_}: unexpected property '{key}'"));
                }
            }
        }
    }

    // ---- array recursion
    if let (Some(items), Some(arr)) = (obj.get("items"), value.as_array()) {
        for (i, item) in arr.iter().enumerate() {
            validate(item, items, &format!("{where_}[{i}]"))?;
        }
    }

    Ok(())
}

fn required_keys(obj: &serde_json::Map<String, Value>) -> Vec<&str> {
    obj.get("required")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default()
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_valid_and_rejects_invalid() {
        let schema = json!({
            "type": "object",
            "properties": {
                "x": { "type": "number" },
                "ids": { "type": "array", "items": { "type": "integer" } },
            },
            "required": ["x"],
        });

        assert!(validate(&json!({ "x": 1.5, "ids": [1, 2] }), &schema, "args").is_ok());
        assert!(validate(&json!({ "x": 1.5 }), &schema, "args").is_ok());
        assert!(validate(&json!({}), &schema, "args").is_err()); // missing x
        assert!(validate(&json!({ "x": "no" }), &schema, "args").is_err());
        assert!(validate(&json!({ "x": 1, "ids": [1, "a"] }), &schema, "args").is_err());
        assert!(validate(&Value::Array(vec![]), &schema, "args").is_err());
    }

    #[test]
    fn empty_schema_accepts_everything() {
        assert!(validate(&json!({ "anything": true }), &json!({}), "args").is_ok());
    }

    #[test]
    fn integer_and_enum() {
        let schema = json!({ "type": "integer" });
        assert!(validate(&json!(3), &schema, "args").is_ok());
        assert!(validate(&json!(3.0), &schema, "args").is_ok()); // whole-number f64
        assert!(validate(&json!(3.5), &schema, "args").is_err()); // fractional part
        assert!(validate(&json!("3"), &schema, "args").is_err());

        let schema = json!({ "enum": ["rect", "ellipse"] });
        assert!(validate(&json!("rect"), &schema, "args").is_ok());
        assert!(validate(&json!("line"), &schema, "args").is_err());
    }
}
