//! Library copies stored in documents take the current built-ins (D-064).
//!
//! A copy is "untouched" when its script is one the library shipped (the table
//! in `shipped.txt`) and nothing was added to its definition by hand. Such a
//! copy is replaced on opening, keeping what the user set. Anything else that
//! carries a built-in's name is left alone and listed, so that the user can
//! update it on request.

use std::collections::HashMap;

use firecanvas_core::{Document, InstanceId, Prototype, PrototypeId};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{all_placements_of, library, prune_instance_leftovers};
use crate::state::AppState;

/// `key sha256-of-script first-release`, one line per script ever shipped.
const SHIPPED: &str = include_str!("shipped.txt");

/// What the front-end shows about library copies.
#[derive(Debug, Clone, Default, Serialize)]
pub struct LibraryState {
    /// Names of the copies brought up to date on opening.
    pub upgraded: Vec<String>,
    /// Changed copies the opened file already had: left as they were.
    pub left: Vec<EditedCopy>,
    /// Changed copies that differ from the current library.
    pub edited: Vec<EditedCopy>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EditedCopy {
    pub id: PrototypeId,
    pub name: String,
}

fn hash(source: &str) -> String {
    Sha256::digest(source.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The built-in that once shipped this script.
fn shipped_key(source: &str) -> Option<&'static str> {
    static BY_HASH: std::sync::OnceLock<HashMap<&str, &str>> = std::sync::OnceLock::new();
    let table = BY_HASH.get_or_init(|| {
        SHIPPED
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut words = l.split_whitespace();
                let key = words.next()?;
                Some((words.next()?, key))
            })
            .collect()
    });
    table.get(hash(source).as_str()).copied()
}

fn is_current(p: &Prototype) -> bool {
    library::current().iter().any(|(_, _, now)| now.source == p.source)
}

/// Whether something was added to the definition besides what its script says.
fn added_by_hand(p: &Prototype) -> bool {
    !p.drawing.is_empty()
        || !p.children.is_empty()
        || p.properties.iter().any(|x| !x.declared)
        || p.hotspots.iter().any(|x| !x.declared)
        || p.slots.iter().any(|x| !x.declared)
}

/// `old` with the definition of built-in `key`. Every value `old` already had
/// stays in effect, including defaults the library has changed since (a box
/// that never had its size set keeps its size); what was added by hand stays.
fn replaced(old: &Prototype, key: &str) -> Option<Prototype> {
    let (_, _, now) = library::current().iter().find(|(k, ..)| *k == key)?;
    let mut next = now.clone();
    next.id = old.id;
    next.name = old.name.clone();
    next.drawing = old.drawing.clone();
    next.children = old.children.clone();
    for p in &mut next.properties {
        if let Some(had) = old.property(&p.key) {
            if p.validate_value(&had.default).is_ok() {
                p.default = had.default.clone();
            }
        }
    }
    for h in &mut next.hotspots {
        if let Some(had) = old.hotspot(&h.key) {
            h.attached = had.attached.clone();
            h.current = had.current;
        }
    }
    for s in &mut next.slots {
        if let Some(had) = old.slot(&s.key, s.direction) {
            s.default = had.default.clone();
        }
    }
    let properties: Vec<_> = old.properties.iter().filter(|x| !x.declared && next.property(&x.key).is_none()).cloned().collect();
    let hotspots: Vec<_> = old.hotspots.iter().filter(|x| !x.declared && next.hotspot(&x.key).is_none()).cloned().collect();
    let slots: Vec<_> = old.slots.iter().filter(|x| !x.declared && next.slot(&x.key, x.direction).is_none()).cloned().collect();
    next.properties.extend(properties);
    next.hotspots.extend(hotspots);
    next.slots.extend(slots);
    Some(next)
}

fn put(doc: &mut Document, next: Prototype) {
    let id = next.id;
    *doc.prototype_mut(id).expect("taken from this document") = next;
    prune_instance_leftovers(doc, id);
    doc.prune_links();
}

/// Bring every untouched earlier copy up to date; returns their names.
pub fn upgrade(doc: &mut Document) -> Vec<String> {
    let outdated: Vec<Prototype> = doc
        .prototypes
        .iter()
        .filter(|p| !is_current(p) && !added_by_hand(p))
        .filter_map(|p| replaced(p, shipped_key(&p.source)?))
        .collect();
    let names = outdated.iter().map(|p| p.name.clone()).collect();
    for next in outdated {
        put(doc, next);
    }
    names
}

/// The built-in a changed copy comes from: by its script when that is a
/// shipped one, else by its name.
fn origin(p: &Prototype) -> Option<&'static str> {
    if is_current(p) {
        return None;
    }
    shipped_key(&p.source).or_else(|| {
        library::current()
            .iter()
            .find(|(_, name, _)| library::is_named(&p.name, name))
            .map(|(key, ..)| *key)
    })
}

/// The changed copies of a document.
pub fn edited(doc: &Document) -> Vec<EditedCopy> {
    doc.prototypes
        .iter()
        .filter(|p| origin(p).is_some())
        .map(|p| EditedCopy { id: p.id, name: p.name.clone() })
        .collect()
}

/// What opening a document did, kept for as long as it is open.
#[derive(Debug, Clone, Default)]
pub struct Opened {
    upgraded: Vec<String>,
    left: Vec<PrototypeId>,
}

/// Upgrade a document just read from its file.
pub fn on_open(doc: &mut Document) -> Opened {
    let upgraded = upgrade(doc);
    Opened { upgraded, left: edited(doc).into_iter().map(|e| e.id).collect() }
}

/// The document's library copies, for the front-end.
pub fn report(opened: &Opened, doc: &Document) -> LibraryState {
    let edited = edited(doc);
    LibraryState {
        upgraded: opened.upgraded.clone(),
        left: edited.iter().filter(|e| opened.left.contains(&e.id)).cloned().collect(),
        edited,
    }
}

/// `prototype.library.update`: the user asks for the current script in place
/// of their changed one. Returns the placements to run again.
pub fn update_to_latest(state: &AppState, id: PrototypeId) -> Result<Vec<InstanceId>, String> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let old = doc.prototype(id).ok_or_else(|| format!("no prototype with id {id}"))?;
    let next = origin(old)
        .and_then(|key| replaced(old, key))
        .ok_or_else(|| format!("'{}' is not a changed copy of a library box", old.name))?;
    put(&mut doc, next);
    Ok(all_placements_of(&doc, id))
}

#[cfg(test)]
mod tests {
    use firecanvas_core::{load_document, SlotDirection};
    use serde_json::json;

    use super::*;
    use crate::{history, ops};

    /// A document saved by an old release (tools/library-history).
    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/prototypes/fixtures").join(format!("{name}.fcx"))
    }

    fn open(name: &str) -> (AppState, Document) {
        let state = AppState::new();
        ops::open_document(&state, &fixture(name)).unwrap();
        (state, load_document(&fixture(name)).unwrap())
    }

    fn definition<'a>(doc: &'a Document, name: &str) -> &'a Prototype {
        doc.prototypes.iter().find(|p| p.name == name).unwrap()
    }

    fn current(key: &str) -> &'static Prototype {
        &library::current().iter().find(|(k, ..)| *k == key).unwrap().2
    }

    #[test]
    fn untouched_copies_take_the_current_box_and_keep_what_was_set() {
        let (state, old) = open("v0.22.0-effects");
        let doc = state.doc.lock().unwrap();
        assert_eq!(doc.instances, old.instances, "values, positions, memory and results");
        assert_eq!(doc.links, old.links);
        // report and table-select did not change in every release
        let upgraded = state.opened.lock().unwrap().upgraded.clone();
        for name in ["Send email", "AI agent", "Table file"] {
            assert!(upgraded.iter().any(|n| n == name), "{name}: {upgraded:?}");
        }
        for (name, key) in [("Send email", "send-email"), ("Table file", "table-file")] {
            assert_eq!(definition(&doc, name).source, current(key).source, "{name}");
        }
        let table = definition(&doc, "Table file");
        assert!(table.slot("records", SlotDirection::Input).is_some() && table.slot("json", SlotDirection::Output).is_some());
        assert_eq!(table.property("file").unwrap().reference.as_deref(), Some("file"));
        assert!(!state.history.lock().unwrap().unsaved() && !state.history.lock().unwrap().can_undo());
        // the changed copy stays as it was, and is listed
        assert_eq!(definition(&doc, "Table file 2"), definition(&old, "Table file 2"));
        assert_eq!(edited(&doc).iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Table file 2"]);
    }

    #[test]
    fn boxes_of_v0_28_get_their_controls_and_keep_outputs_and_links() {
        let (state, old) = open("v0.28.0-controls");
        let doc = state.doc.lock().unwrap();
        assert_eq!(doc.links, old.links, "every link stays, also the one past the count");
        assert_eq!(doc.instances, old.instances);
        assert!(edited(&doc).is_empty());
        let keys = |id| doc.slots_of(id).into_iter().filter(|s| s.direction == SlotDirection::Output).map(|s| s.key).collect::<Vec<_>>();
        assert_eq!(keys(5), ["pulse", "down"]);
        assert_eq!(keys(6), ["a", "b", "c"]);
        for (name, key) in [("Push button", "push-button"), ("Switches", "switch"), ("Interval", "interval"), ("Send email", "send-email"), ("AI agent", "ai-agent"), ("Report", "report")] {
            assert_eq!(definition(&doc, name).source, current(key).source, "{name}");
        }
    }

    #[test]
    fn a_changed_default_does_not_resize_old_boxes() {
        let (state, old) = open("v0.7.0-table");
        let doc = state.doc.lock().unwrap();
        let table = definition(&doc, "Table");
        assert_eq!(table.source, current("table").source);
        assert_eq!(table.property("width").unwrap().default, json!(360));
        assert_eq!(table.property("height").unwrap().default, json!(180));
        assert_eq!(table.property("columns").unwrap().default, json!("*"));
        assert_eq!(doc.instances, old.instances);
        assert!(edited(&doc).is_empty());
    }

    #[test]
    fn inserting_again_gives_the_current_box() {
        let (state, _) = open("v0.22.0-effects");
        let kept = definition(&state.doc.lock().unwrap(), "Table file").id;
        assert_eq!(library::import(&state, "table-file").unwrap(), kept, "the upgraded copy is current");
        // with only a changed copy under the name, a new one gets a number
        state.doc.lock().unwrap().prototype_mut(kept).unwrap().source.push_str("// mine\n");
        let new = library::import(&state, "table-file").unwrap();
        assert_ne!(new, kept);
        assert_eq!(library::import(&state, "table-file").unwrap(), new);
        let doc = state.doc.lock().unwrap();
        assert_eq!(doc.prototype(new).unwrap().name, "Table file 3");
        assert_eq!(doc.prototype(new).unwrap().source, current("table-file").source);
    }

    #[test]
    fn a_changed_copy_is_updated_only_on_request_and_undo_brings_it_back() {
        let (state, old) = open("v0.22.0-effects");
        let id = definition(&old, "Table file 2").id;
        assert!(update_to_latest(&state, definition(&old, "Table file").id).is_err(), "already current");
        let before = state.doc.lock().unwrap().clone();
        update_to_latest(&state, id).unwrap();
        state.history.lock().unwrap().record(before.clone(), &state.doc.lock().unwrap());
        assert_eq!(state.doc.lock().unwrap().prototype(id).unwrap().source, current("table-file").source);
        assert!(edited(&state.doc.lock().unwrap()).is_empty());
        assert!(state.history.lock().unwrap().unsaved());
        history::step(&state, false).unwrap();
        assert_eq!(state.doc.lock().unwrap().prototypes, before.prototypes);
    }

    #[test]
    fn an_old_copy_with_something_added_by_hand_is_left_alone() {
        let mut doc = load_document(&fixture("v0.15.0-send")).unwrap();
        let mut added = doc.prototypes[0].properties[0].clone();
        (added.key, added.declared) = ("mine".into(), false);
        doc.prototypes[0].properties.push(added);
        let kept = doc.prototypes[0].clone();
        assert_eq!(upgrade(&mut doc), ["Table file"]);
        assert_eq!(doc.prototypes[0], kept);
        assert_eq!(edited(&doc).len(), 1);
    }

    #[test]
    fn saving_and_reopening_changes_nothing_further() {
        let (state, _) = open("v0.22.0-effects");
        let path = std::env::temp_dir().join(format!("fc-upgrade-{}.fcx", std::process::id()));
        ops::save_document(&state, Some(&path)).unwrap();
        let again = AppState::new();
        ops::open_document(&again, &path).unwrap();
        assert!(again.opened.lock().unwrap().upgraded.is_empty());
        std::fs::remove_file(path).ok();
    }

    /// Every script the library ships must be in the table, or documents saved
    /// by that release would not be recognised later. After changing a
    /// built-in, record it with
    /// `FIRECANVAS_RECORD_SHIPPED=1 cargo test -p firecanvas shipped`.
    #[test]
    fn every_current_script_is_recorded_as_shipped() {
        let missing: String = library::current()
            .iter()
            .filter(|(key, _, p)| shipped_key(&p.source) != Some(key))
            .map(|(key, _, p)| format!("{key} {} after-{}\n", hash(&p.source), env!("CARGO_PKG_VERSION")))
            .collect();
        if std::env::var_os("FIRECANVAS_RECORD_SHIPPED").is_some() {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/prototypes/shipped.txt");
            let table = std::fs::read_to_string(path).unwrap();
            // read at run time: SHIPPED is what this build was made with
            let new: String = missing.lines().filter(|l| !table.contains(l)).map(|l| format!("{l}\n")).collect();
            std::fs::write(path, table + &new).unwrap();
            return;
        }
        assert!(missing.is_empty(), "not in shipped.txt (see this test's comment):\n{missing}");
    }
}
