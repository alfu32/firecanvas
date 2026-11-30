//! `memory.*` (D-042): what an object keeps in the document between runs — an
//! answer it paid for, when it last asked.

use serde_json::{json, Value};

use crate::script::env::HostEnv;

const MAX: usize = 1024 * 1024;

/// Run a call for the object that made it. Returns whether the document
/// changed, with the result.
pub fn execute(env: &dyn HostEnv, script_id: &str, method: &str, params: &Value) -> Result<(Value, bool), String> {
    let id = script_id.parse().map_err(|_| "only objects can keep memory".to_string())?;
    let value = match method {
        "load" => None,
        "save" => {
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            if value.to_string().len() > MAX {
                return Err("an object can keep at most 1 MB".into());
            }
            Some(value)
        }
        other => return Err(format!("unknown call memory.{other}")),
    };
    let mut outcome = Err("no application state".to_string());
    env.with_app_state(&mut |state| {
        let mut doc = state.doc.lock().expect("document mutex poisoned");
        let Some(node) = doc.find_instance_mut(id) else {
            outcome = Err("only objects can keep memory".into());
            return;
        };
        outcome = Ok(match &value {
            None => (node.memory.clone().unwrap_or(Value::Null), false),
            Some(value) => {
                let new = (!value.is_null()).then(|| value.clone());
                let changed = node.memory != new;
                node.memory = new;
                drop(doc);
                if changed {
                    state.history.lock().expect("history mutex poisoned").touch();
                }
                (json!(null), changed)
            }
        });
    });
    outcome
}
