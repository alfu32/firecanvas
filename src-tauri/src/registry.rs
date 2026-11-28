//! UI-agnostic command registry (DESIGN.md §8.1, DECISIONS.md D-009).
//!
//! Every action the app can perform is a registered command: id, human
//! title, icon-sheet name (§4.1), JSON Schema for its args (schemars) and a
//! category. Buttons, keybindings, the command palette, MCP and headless CLI
//! all dispatch the same commands via `commands.run(id, args)`; args are
//! validated against the schema before the handler runs.

use std::sync::OnceLock;

use schemars::schema_for;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::state::EntityPatch;

/// One registry entry. Metadata only — behavior lives in `dispatch`.
#[derive(Debug, Clone, Serialize)]
pub struct Command {
    /// Stable id, e.g. `"entity.delete"`.
    pub id: String,
    /// Human label for palette / tooltips.
    pub title: String,
    /// Icon-sheet name (§4.1) — same icon in button, palette and MCP listing.
    pub icon: String,
    /// Grouping for the command panel.
    pub category: String,
    /// JSON Schema of the args object (schemars-derived).
    pub args: Value,
}

// ------------------------------------------------------------- arg structs
//
// Flat, primitive-only fields keep the schemars output free of `$ref`s, so
// the tiny validator in `validate.rs` covers everything.

/// `document.open` / `document.save`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PathArgs {
    /// Absolute file path. Omitted when the UI wants a native dialog /
    /// implicit save-to-current-file.
    pub path: Option<String>,
}

/// `entity.create.*` — world-space position and size.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EntityCreateArgs {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Initial text content (`entity.create.text`).
    pub text: Option<String>,
    /// World-space points (`entity.create.line` / `entity.create.ink`).
    pub points: Option<Vec<[f32; 2]>>,
}

/// `entity.delete`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EntityIdArgs {
    pub id: u64,
}

/// `selection.set`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SelectionSetArgs {
    pub ids: Vec<u64>,
}

/// `script.run` / `script.stop` — (re-)run or stop one scripted entity's
/// script. `script.run` re-dispatches the host (`onCreate` on first send,
/// `onUpdate` on repeats); `script.stop` drops the instance.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScriptIdArgs {
    /// Entity id of the scripted entity.
    pub id: u64,
}

/// `component.create(templateId)` — scaffold a `Scripted` entity from a
/// component template (D-012: `script-runtime/templates/*.ts`).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentCreateArgs {
    /// Template id (file stem): blank | chart | table | kpi-card | data-panel.
    pub template_id: String,
    /// World-space position of the new entity.
    pub x: f32,
    pub y: f32,
    /// Size; defaults to 300 × 200.
    pub w: Option<f32>,
    pub h: Option<f32>,
}

/// `entity.update` reuses [`EntityPatch`]; schema generated from it.
/// `zoom.*` take no args (`{}` accepts anything — permissive by design).

// ---------------------------------------------------------------- registry

/// Build the full registry. Static first batch (M5.5); more commands are
/// appended as milestones land. Single source of truth for buttons, palette,
/// keybindings, MCP and headless invocation.
pub fn registry() -> &'static [Command] {
    static REGISTRY: OnceLock<Vec<Command>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let shape_args = serde_json::to_value(schema_for!(EntityCreateArgs))
            .expect("EntityCreateArgs schema");
        let patch_args = serde_json::to_value(schema_for!(EntityPatch))
            .expect("EntityPatch schema");

        vec![
            // ---- document ------------------------------------------------
            Command {
                id: "document.new".into(),
                title: "New document".into(),
                icon: "new".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "document.open".into(),
                title: "Open document…".into(),
                icon: "open".into(),
                category: "Document".into(),
                args: serde_json::to_value(schema_for!(PathArgs)).expect("PathArgs schema"),
            },
            Command {
                id: "document.save".into(),
                title: "Save document".into(),
                icon: "save".into(),
                category: "Document".into(),
                args: serde_json::to_value(schema_for!(PathArgs)).expect("PathArgs schema"),
            },
            // Undo/redo: registered placeholders — the real journal/undo stack
            // is a later milestone (DESIGN §5.2 notes model mutations are
            // "journalled" with it in mind). Dispatching them today returns a
            // clear typed error instead of an unknown-command failure, so the
            // UI keybindings can be wired now.
            Command {
                id: "document.undo".into(),
                title: "Undo".into(),
                icon: "refresh".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "document.redo".into(),
                title: "Redo".into(),
                icon: "refresh".into(),
                category: "Document".into(),
                args: serde_json::json!({}),
            },
            // ---- entity creation ------------------------------------------
            Command {
                id: "entity.create.rect".into(),
                title: "Create rectangle".into(),
                icon: "rect".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.ellipse".into(),
                title: "Create ellipse".into(),
                icon: "ellipse".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.line".into(),
                title: "Create line".into(),
                icon: "line".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.ink".into(),
                title: "Create ink stroke".into(),
                icon: "ink".into(),
                category: "Entity".into(),
                args: shape_args.clone(),
            },
            Command {
                id: "entity.create.text".into(),
                title: "Create text box".into(),
                icon: "text".into(),
                category: "Entity".into(),
                args: shape_args,
            },
            Command {
                id: "entity.update".into(),
                title: "Update entity".into(),
                icon: "cursor".into(),
                category: "Entity".into(),
                args: patch_args,
            },
            Command {
                id: "entity.delete".into(),
                title: "Delete entity".into(),
                icon: "trash".into(),
                category: "Entity".into(),
                args: serde_json::to_value(schema_for!(EntityIdArgs))
                    .expect("EntityIdArgs schema"),
            },
            // ---- selection --------------------------------------------------
            Command {
                id: "selection.set".into(),
                title: "Set selection".into(),
                icon: "cursor".into(),
                category: "Selection".into(),
                args: serde_json::to_value(schema_for!(SelectionSetArgs))
                    .expect("SelectionSetArgs schema"),
            },
            // ---- zoom --------------------------------------------------------
            Command {
                id: "zoom.in".into(),
                title: "Zoom in".into(),
                icon: "zoom-in".into(),
                category: "View".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "zoom.out".into(),
                title: "Zoom out".into(),
                icon: "zoom-out".into(),
                category: "View".into(),
                args: serde_json::json!({}),
            },
            Command {
                id: "zoom.reset".into(),
                title: "Reset zoom".into(),
                icon: "refresh".into(),
                category: "View".into(),
                args: serde_json::json!({}),
            },
            // ---- script host (M6) -----------------------------------------
            Command {
                id: "script.run".into(),
                title: "Run / refresh script".into(),
                icon: "play".into(),
                category: "Script".into(),
                args: serde_json::to_value(schema_for!(ScriptIdArgs)).expect("ScriptIdArgs schema"),
            },
            Command {
                id: "script.stop".into(),
                title: "Stop script".into(),
                icon: "script".into(),
                category: "Script".into(),
                args: serde_json::to_value(schema_for!(ScriptIdArgs)).expect("ScriptIdArgs schema"),
            },
            // ---- component templates (D-012) -------------------------------
            Command {
                id: "component.create".into(),
                title: "Create scripted component…".into(),
                icon: "script".into(),
                category: "Components".into(),
                args: serde_json::to_value(schema_for!(ComponentCreateArgs))
                    .expect("ComponentCreateArgs schema"),
            },
            Command {
                id: "component.templates".into(),
                title: "List component templates".into(),
                icon: "command".into(),
                category: "Components".into(),
                args: serde_json::json!({}),
            },
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_prefixed() {
        let reg = registry();
        assert!(reg.len() >= 17);
        let mut ids: Vec<&str> = reg.iter().map(|c| c.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), reg.len(), "duplicate command ids");
        for c in reg {
            assert!(c.id.contains('.'), "command id should be namespaced: {}", c.id);
            assert!(!c.title.is_empty());
            assert!(!c.icon.is_empty());
            assert!(c.args.is_object(), "args schema must be an object");
        }
    }

    #[test]
    fn schemas_have_no_refs() {
        // The tiny validator does not resolve $ref; keep arg schemas flat.
        for c in registry() {
            assert!(
                !c.args.to_string().contains("$ref"),
                "schema for {} contains $ref",
                c.id
            );
        }
    }
}
