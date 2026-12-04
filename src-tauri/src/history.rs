//! Undo / redo (DESIGN §4.3, D-032): snapshots of the document taken before
//! each command that changes it. A *transaction* (`history.begin` … `end`)
//! makes a gesture of many commands — a drag, a click construction, deleting
//! a selection — one step.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use firecanvas_core::{Document, SelectionTarget};
use serde_json::Value;

use crate::prototypes::all_nodes;
use crate::script::supervisor::DispatchTarget;
use crate::state::AppState;

/// Steps kept.
const LIMIT: usize = 100;
/// A transaction nobody closed stops grouping after this long.
const STALE: Duration = Duration::from_secs(120);

#[derive(Default)]
pub struct History {
    unsaved: bool,
    undo: Vec<Document>,
    redo: Vec<Document>,
    /// Open transactions (nested calls count).
    depth: u32,
    /// The open transaction already stored its checkpoint.
    captured: bool,
    opened: Option<Instant>,
}

/// What a user can change: the camera, the edit context and the id counters
/// are not part of a step.
fn content(doc: &Document) -> Value {
    let mut v = serde_json::to_value(doc).expect("documents serialize");
    if let Some(map) = v.as_object_mut() {
        // what scripts write in a database is no step: only which there are
        if let Some(list) = map.get_mut("databases").and_then(Value::as_array_mut) {
            list.iter_mut().filter_map(Value::as_object_mut).for_each(|d| {
                d.remove("image");
            });
        }
        for key in ["camera", "editContext", "next_id", "next_prototype_id", "nextInstanceId", "nextLinkId"] {
            map.remove(key);
        }
    }
    v
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether the document changed since it was created, opened or saved.
    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    pub fn saved(&mut self) {
        self.unsaved = false;
    }

    /// Note a change that makes no undo step (a script writing the document).
    pub fn touch(&mut self) {
        self.unsaved = true;
    }

    pub fn begin(&mut self) {
        if self.opened.is_some_and(|at| at.elapsed() > STALE) {
            self.depth = 0;
        }
        if self.depth == 0 {
            self.captured = false;
            self.opened = Some(Instant::now());
        }
        self.depth += 1;
    }

    /// Close a transaction; one that changed nothing in the end leaves no step.
    pub fn end(&mut self, current: &Document) {
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        if self.depth == 0 && self.captured && self.undo.last().is_some_and(|d| content(d) == content(current)) {
            self.undo.pop();
        }
    }

    /// Note that a command turned `before` into `after`.
    pub fn record(&mut self, before: Document, after: &Document) {
        let grouped = self.depth > 0 && self.opened.is_some_and(|at| at.elapsed() <= STALE);
        if content(&before) == content(after) {
            return;
        }
        self.unsaved = true;
        let mut before = before;
        if grouped && self.captured {
            // removed later in the same transaction: keep its data
            if let Some(step) = self.undo.last_mut() {
                for gone in before.databases.iter().filter(|d| !after.databases.iter().any(|a| a.name == d.name)) {
                    if let Some(kept) = step.databases.iter_mut().find(|d| d.name == gone.name) {
                        kept.image = gone.image.clone();
                    }
                }
            }
            return;
        }
        drop_kept_data(&mut before, after);
        self.undo.push(before);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.captured = grouped;
    }
}

/// A step holds the data of a database only when the document after it no
/// longer has that database; otherwise going back takes the data of then.
fn drop_kept_data(step: &mut Document, other: &Document) {
    for database in &mut step.databases {
        if other.databases.iter().any(|d| d.name == database.name) {
            database.image = "".into();
        }
    }
}

/// A script declares its interface when it first runs, which is not something
/// the user did: keep those entries for a prototype whose source is the same.
fn keep_declarations(restored: &mut Document, current: &Document) {
    // nor does what was written into a database since
    for database in &mut restored.databases {
        if let Some(now) = current.databases.iter().find(|d| d.name == database.name) {
            database.image = now.image.clone();
        }
    }
    // what objects remember (a paid answer) does not go back with an undo
    for id in all_nodes(restored) {
        let Some(now) = current.find_instance(id) else { continue };
        let (memory, cache) = (now.memory.clone(), now.cache.clone());
        if let Some(node) = restored.find_instance_mut(id) {
            node.memory = memory;
            node.cache = cache;
        }
    }
    // a snapshot is taken once: going back a step must not take it again
    for id in all_nodes(restored) {
        let Some(captured) = current.find_instance(id).and_then(|n| n.captured.clone()) else { continue };
        let Some(node) = restored.find_instance(id) else { continue };
        let same_script = current.prototype(node.prototype).map(|p| &p.source)
            == restored.prototype(node.prototype).map(|p| &p.source);
        if node.captured.is_none() && same_script {
            restored.find_instance_mut(id).expect("found above").captured = Some(captured);
        }
    }
    for p in &mut restored.prototypes {
        let Some(now) = current.prototype(p.id).filter(|n| n.source == p.source) else { continue };
        for prop in now.properties.iter().filter(|x| x.declared) {
            if p.property(&prop.key).is_none() {
                p.properties.push(prop.clone());
            }
        }
        for spot in now.hotspots.iter().filter(|x| x.declared) {
            if p.hotspot(&spot.key).is_none() {
                p.hotspots.push(spot.clone());
            }
        }
        for slot in now.slots.iter().filter(|x| x.declared) {
            if p.slot(&slot.key, slot.direction).is_none() {
                p.slots.push(slot.clone());
            }
        }
        if p.construction.is_none() {
            p.construction = now.construction.clone();
        }
    }
}

fn script_targets(doc: &Document) -> HashSet<(bool, u64)> {
    let entities = doc.entities.iter().filter(|e| e.script.is_some()).map(|e| (false, e.id));
    entities.chain(all_nodes(doc).into_iter().map(|id| (true, id))).collect()
}

/// Undo (or redo) one step. Returns the script targets that no longer exist,
/// or `None` when there is nothing to step to.
pub fn step(state: &AppState, redo: bool) -> Option<Vec<DispatchTarget>> {
    let mut doc = state.doc.lock().expect("document mutex poisoned");
    let mut history = state.history.lock().expect("history mutex poisoned");
    history.depth = 0;
    let mut next = if redo { history.redo.pop() } else { history.undo.pop() }?;
    history.unsaved = true;
    let mut current = doc.clone();

    keep_declarations(&mut next, &current);
    next.camera = current.camera;
    next.edit_context = current.edit_context.filter(|id| next.prototype(*id).is_some());
    // ids are never handed out twice, even across undo
    next.next_id = next.next_id.max(current.next_id);
    next.next_prototype_id = next.next_prototype_id.max(current.next_prototype_id);
    next.next_instance_id = next.next_instance_id.max(current.next_instance_id);
    next.next_link_id = next.next_link_id.max(current.next_link_id);

    let removed = script_targets(&current)
        .difference(&script_targets(&next))
        .map(|&(instance, id)| {
            if instance {
                DispatchTarget::Instance(id)
            } else {
                DispatchTarget::Entity(id)
            }
        })
        .collect();
    state.selection.lock().expect("selection mutex poisoned").retain(|t| match t {
        SelectionTarget::Entity { id } => next.get(*id).is_some(),
        SelectionTarget::Instance { id } => next.find_instance(*id).is_some(),
    });
    drop_kept_data(&mut current, &next);
    *doc = next;
    if redo {
        history.undo.push(current);
    } else {
        history.redo.push(current);
    }
    Some(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops;

    /// What `commands_run` does around a command.
    fn run(state: &AppState, command: impl FnOnce()) {
        let before = state.doc.lock().unwrap().clone();
        command();
        let doc = state.doc.lock().unwrap();
        state.history.lock().unwrap().record(before, &doc);
    }
    fn rect(state: &AppState) -> u64 {
        ops::create_entity(state, "rect", 0.0, 0.0, 5.0, 5.0, None, None).unwrap()
    }
    fn count(state: &AppState) -> usize {
        state.doc.lock().unwrap().entities.len()
    }

    #[test]
    fn changes_are_unsaved_until_saved_or_replaced() {
        let state = AppState::new();
        assert!(!state.history.lock().unwrap().unsaved());
        let before = state.doc.lock().unwrap().clone();
        // looking around is not a change
        state.doc.lock().unwrap().camera.zoom = 2.0;
        state.history.lock().unwrap().record(before.clone(), &state.doc.lock().unwrap());
        assert!(!state.history.lock().unwrap().unsaved());
        crate::ops::create_entity(&state, "rect", 0.0, 0.0, 1.0, 1.0, None, None).unwrap();
        state.history.lock().unwrap().record(before, &state.doc.lock().unwrap());
        assert!(state.history.lock().unwrap().unsaved());
        let path = std::env::temp_dir().join(format!("fc-unsaved-{}.fcx", std::process::id()));
        crate::ops::save_document(&state, Some(&path)).unwrap();
        assert!(!state.history.lock().unwrap().unsaved());
        step(&state, false);
        assert!(state.history.lock().unwrap().unsaved(), "undo changes the document");
        crate::ops::new_document(&state);
        assert!(!state.history.lock().unwrap().unsaved());
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn undo_and_redo_walk_the_steps() {
        let state = AppState::new();
        let mut ids = Vec::new();
        run(&state, || ids.push(rect(&state)));
        run(&state, || ids.push(rect(&state)));
        run(&state, || {}); // no change, no step
        assert!(step(&state, false).is_some());
        assert_eq!(count(&state), 1);
        assert!(step(&state, false).is_some());
        assert_eq!(count(&state), 0);
        assert!(step(&state, false).is_none());
        step(&state, true).unwrap();
        step(&state, true).unwrap();
        assert_eq!(count(&state), 2);
        step(&state, false).unwrap();
        // a new change discards the redo branch and never reuses an id
        let mut fresh = 0;
        run(&state, || fresh = rect(&state));
        assert!(!ids.contains(&fresh));
        assert!(step(&state, true).is_none());
    }

    #[test]
    fn a_transaction_is_one_step_and_an_empty_one_none() {
        let state = AppState::new();
        state.history.lock().unwrap().begin();
        run(&state, || {
            rect(&state);
        });
        run(&state, || {
            rect(&state);
        });
        state.history.lock().unwrap().end(&state.doc.lock().unwrap());
        step(&state, false).unwrap();
        assert_eq!(count(&state), 0);

        state.history.lock().unwrap().clear();
        state.history.lock().unwrap().begin();
        let mut id = 0;
        run(&state, || id = rect(&state));
        run(&state, || {
            ops::delete_entity(&state, id).unwrap();
        });
        state.history.lock().unwrap().end(&state.doc.lock().unwrap());
        assert!(!state.history.lock().unwrap().can_undo(), "cancelled gesture");
    }

    #[test]
    fn removed_scripts_are_reported_and_the_camera_stays() {
        let state = AppState::new();
        let proto = crate::prototypes::library::import(&state, "star").unwrap();
        let mut id = 0;
        run(&state, || id = crate::prototypes::instantiate(&state, proto, 0.0, 0.0).unwrap());
        state.doc.lock().unwrap().camera.zoom = 3.0;
        let removed = step(&state, false).unwrap();
        assert_eq!(removed, vec![DispatchTarget::Instance(id)]);
        assert_eq!(state.camera().zoom, 3.0);
        assert!(step(&state, true).unwrap().is_empty());
    }
}
