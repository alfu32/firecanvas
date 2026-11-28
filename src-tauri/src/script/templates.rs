//! Component templates (DESIGN §5, D-012): `component.create(templateId)`
//! scaffolds a `Scripted` entity with the fully stubbed template source from
//! `script-runtime/templates/*.ts` (blank, chart, table, kpi-card,
//! data-panel — user-extensible gallery).
//!
//! Template directory resolution (first hit wins):
//! 1. `FC_TEMPLATES_DIR` env override (tests / custom installs);
//! 2. next to the executable: `<exeDir>/templates`, `<exeDir>/dist/templates`
//!    (the packaged layout ships `script-runtime/dist/` wholesale — §8);
//! 3. the dev checkout: `<workspaceRoot>/script-runtime/templates`.

use std::path::PathBuf;

/// One gallery entry (`component.templates` command result).
#[derive(Debug, Clone, serde::Serialize)]
pub struct TemplateInfo {
    /// Template id (file stem) — `component.create(templateId)`.
    pub id: String,
    /// Absolute path of the `.ts` source (user-inspectable, D-012).
    pub path: String,
}

/// Resolve the templates directory; `None` when nothing exists anywhere.
pub fn templates_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("FC_TEMPLATES_DIR") {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            for candidate in [exe_dir.join("templates"), exe_dir.join("dist/templates")] {
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dev = manifest_dir
        .parent()
        .unwrap_or(&manifest_dir)
        .join("script-runtime/templates");
    if dev.is_dir() {
        return Some(dev);
    }
    None
}

/// List available templates (`*.ts` files, sorted by id).
pub fn list_templates() -> Vec<TemplateInfo> {
    let Some(dir) = templates_dir() else { return Vec::new() };
    let mut out: Vec<TemplateInfo> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("ts") {
                let id = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                if !id.is_empty() {
                    out.push(TemplateInfo { id, path: path.display().to_string() });
                }
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Load a template's full source by id (file stem; `../..` and separators in
/// the id are rejected — ids are plain file stems).
pub fn load_template(id: &str) -> Result<String, String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("invalid template id: '{id}'"));
    }
    let dir = templates_dir().ok_or_else(|| {
        "templates directory not found (expected script-runtime/templates)".to_string()
    })?;
    let path = dir.join(format!("{id}.ts"));
    std::fs::read_to_string(&path).map_err(|e| format!("template '{id}' not readable: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_checkout_finds_builtin_templates() {
        // In this repo the templates exist — the gallery must be non-empty
        // and include the five D-012 built-ins.
        let dir = templates_dir().expect("templates dir in dev checkout");
        assert!(dir.ends_with("script-runtime/templates") || dir.is_dir());
        let ids: Vec<String> = list_templates().into_iter().map(|t| t.id).collect();
        for builtin in ["blank", "chart", "table", "kpi-card", "data-panel"] {
            assert!(ids.iter().any(|i| i == builtin), "missing template {builtin} in {ids:?}");
        }
    }

    #[test]
    fn load_template_returns_source_and_rejects_traversal() {
        let src = load_template("blank").expect("blank template");
        assert!(src.contains("onCreate"), "template must contain hook stubs");
        for bad in ["../blank", "a/b", "", "x.y", ".."] {
            assert!(load_template(bad).is_err(), "id '{bad}' must be rejected");
        }
        assert!(load_template("no-such-template-zz").is_err());
    }
}
