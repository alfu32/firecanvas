# FireCanvas — decision log

Every architectural or behavioral decision that shapes the project gets an
entry here: date, context, decision, consequences. **No decision may live only
in a conversation.** Superseded decisions are kept, not deleted (marked
SUPERSEDED, pointing to their successor). Newest first.

| ID | Date | Decision | Status |
|----|------|----------|--------|
| D-022 | 2025-11-26 | M14 integration bindings (prototype lanes, wave 3): (a) `prototype.delete` **deletes its instances** (detach would orphan Scripted entities; flip-later if user disagrees); (b) **Prototype-scope property set clears every instance's override** of that key (otherwise instance values would win resolution and silently swallow propagation); (c) `create_from_selection` **re-anchors** drawing entities to prototype-local coords (bounding-box origin) and renumbers them 0..n (drawing entities are prototype-internal); (d) `model.set_hotspot` (script-initiated) re-dispatches the moved-to instance with `changed={hotspot:key}` only on **cross-entity** moves — self-moves get no re-dispatch (script already knows; same-tick self-echo suppressed anyway). Known wart: affected instances currently also receive the generic `document_changed` plain re-dispatch → `onUpdate` runs twice per prototype-op mutation (TASKS 14.10) | Accepted |
| D-021 | 2025-11-26 | Script-host lifecycle clarifications (host-bridge Q1–Q3): `selection.set` is NOT a document mutation → no `document_changed`; `document.new/open` do NOT emit synthetic external changes (host restart + full re-dispatch is the contract); the compiled script host ships as a **Tauri `externalBin` resource** (TASKS 6.11), not path-relative resolution | Accepted |
| D-019 | 2025-11-26 | **Object prototypes** are first-class document citizens (script + base drawing + declared properties + hotspot definitions; DESIGN §5.3). Base drawing = entity list (editable in the editor canvas), not a DrawList snapshot. Properties are dual-scope (Instance | Prototype — prototype edits propagate to all instances). Hotspots dual-mode (reference point prototype-local; current point memorized per instance or shared). Hotspot moves fire `onUpdate` | Accepted |
| D-018 | 2025-11-26 | Scripts get **model access** (`model.get/query/selection/update/create/delete`, async over the HostCall bridge; exact contract DESIGN §5.2). Reads granted by default; mutations through the backend ops layer; re-entrancy guard (same-tick self-suppression + cascade depth 3). Not in the command registry — script-bridge capability | Accepted |
| D-017 | 2025-11-26 | Script-host runtime policies: (a) `DrawCmd::Path` gains `fill: Option<Rgba>` (serde-default; pie/area charts; SVG export renders `<polygon>`, PDF fills then strokes); (b) `stop_script` = **terminate-on-empty** (worker re-boot on re-placement is cheap, no idle memory); (c) per-tick budget default **1000 ms** (`FC_BUDGET_MS` env override) — worker threads never block the webview | Accepted |
| D-016 | 2025-11-26 | Canonical `DbDriver` + `ConnectionDef` live in **`firecanvas-core::connections`** (serde-derived for `.fcx`); `firecanvas-db` re-exports them and owns drivers/secrets runtime. Rationale: documents serialize connection *definitions* (DESIGN §3), and core must stay the base crate (no core→db dep) | Accepted |
| D-015 | 2025-11-26 | UI component framework: **shadcn/ui (Radix) + Tailwind v4 + TanStack Table** — copy-owned components in `ui/src/components` (best D-014 fit: registry exposes our own source), cmdk for the command palette, dark-first CSS-variable theming shared with component panels + HTML export; Mantine/MUI rejected (foreign components, weaker D-014 / look) | Accepted |
| D-014 | 2025-11-26 | Component JSX hooks get **the app's own component library**: script JSX serializes to `UiNode {type, props, children}`; webview `ComponentRegistry` maps names → the app's real React components (incl. privileged ones like the Monaco editor), props schema-validated at the boundary; built-in UiTree kinds are just the first registry entries | Accepted |
| D-013 | 2025-11-26 | Front-end framework: **React + TypeScript + Vite** — most mature Monaco integrations, largest ecosystem/hiring pool, safest for agent handover; Svelte rejected (smaller Monaco story) | Accepted |
| D-012 | 2025-11-26 | Component templates: `component.create(templateId)` scaffolds fully stubbed scripts (commented hooks, sample + marked-mandatory code); templates in `script-runtime/templates/*.ts` (blank, chart, table, kpi-card, data-panel), user-extensible gallery | Accepted |
| D-011 | 2025-11-26 | UI panels authored in **JSX** via custom Bun jsx-runtime (`firecanvas/jsx-runtime`) compiling to the serializable `UiTree`; renderer provided by us (`ui/src/uirender`, also used by HTML export) | Accepted |
| D-010 | 2025-11-26 | Hooks **return** drawables/trees instead of painting directly (`onCreate`/`onUpdate` → `Drawable[]`/`{draw, ui}`); host diffs returned frames for content-change detection (repaint skip, dirty flags, export snapshots); `canvas.*` kept as builders that return nodes | Accepted |
| D-009 | 2025-11-26 | **UI-agnostic command registry** in the Rust backend (`Command{id,title,icon,args-schema,category}`); buttons/keybindings/palette/MCP/CLI all dispatch the same commands; MCP server via `--mcp`; headless `firecanvas run <id>` | Accepted |
| D-008 | 2025-11-26 | Icon-driven UI: one bundled SVG sprite sheet, buttons reference icons by name, registry entries carry icon names | Accepted |
| D-007 | 2025-11-26 | Component UI hooks `onUiInit`/`onUiChanged` produce a declarative `UiTree` rendered as a component-owned panel (inspector / overlay / modal); control values persist in `.fcx`, tree re-derived from script | Accepted |
| D-006 | 2025-11-26 | DB access is an **imperative script API** (`db.query`); refresh scheduling is NOT bundled — script authors self-schedule via timers | Accepted |
| D-005 | 2025-11-26 | Script runtime: **Bun sidecar only** (TS primary, JS accepted); compiled standalone via `bun build --compile`; one host process per document, one Worker per script class; JSON-lines RPC over stdio | Accepted |
| D-004 | 2025-11-26 | UI stack: **Tauri** replaces GPUI (webview front-end with Monaco); `firecanvas-core` retained; GPUI app + QuickJS engine archived to `legacy/` | Accepted |
| D-003 | 2025-11-26 | Process: full speed — architecture doc + core canvas shell first (v1 milestone plan in DESIGN.md §6, now §9) | Accepted |
| D-002 | 2025-11-26 | Project lives at `~/Development/firecanvas`; this folder is the single home of project + conversation context | Accepted |
| D-001 | 2025-11-26 | v1 scripting engine: rquickjs (QuickJS) instead of Apple JSC — SUPERSEDED by D-005 (Bun sidecar) | Superseded |

## Decision record format

For any *new* decision, append a detailed entry below (and a row above):

```
### D-0XX — <title> (<date>)
- **Context:** why this came up
- **Decision:** what we chose
- **Alternatives rejected:** what else was considered and why not
- **Consequences:** what this commits us to / what it forbids
```

### D-004 — Tauri pivot (2025-11-26)
- **Context:** v2 feature list (Monaco-grade editor, TS scripting, DB
  connectors, PowerBI direction). No editor widget exists in the GPUI
  ecosystem; QuickJS cannot run TS natively.
- **Decision:** rewrite UI on Tauri; reuse `firecanvas-core` in the Rust
  backend; archive `src/` (GPUI) and `firecanvas-script` (QuickJS) to
  `legacy/` without deleting (git history keeps everything).
- **Alternatives rejected:** stay-GPUI (hand-rolled editor = months, lowest
  payoff); GPUI + embedded wry hybrid (split-brain, two UI toolkits).
- **Consequences:** amends the founding "rust, gpui" enounce (user-approved);
  HTML export becomes static DrawList snapshots (scripts are host-only).

### D-005 — Bun sidecar (2025-11-26)
- **Context:** TS scripting, rich built-in APIs, JSX authoring.
- **Decision:** one compiled Bun sidecar binary per app; per-document host
  process; per-script-class Worker; JSON-lines stdio RPC; per-tick interrupt
  budget (v1's timeout idea, kept).
- **Alternatives rejected:** QuickJS-only (no TS/JSX, bridge everything);
  both-engines-behind-one-API (more work; revisit only if headless script
  execution in HTML export ever becomes a requirement).
- **Consequences:** scripts are host-only (see D-004 consequence); capability
  gating must be enforced in the Rust bridge, not the engine.

### D-006..D-012 — v2 feature decisions (2025-11-26)
Recorded in summary above; full rationale in the conversation of 2025-11-26
and in DESIGN.md §5/§5.1/§8.1. Key shared consequence: **the script API
surface (`canvas`, `graph`, `http`, `db`, `fs`, JSX/UiTree) must be specified
once in `firecanvas.d.ts` (M7) and kept in sync with the sidecar runtime —
d.ts drift is a bug.**

### D-022 — M14 prototype integration bindings (2025-11-26)
- **Context:** three parallel lanes (core/backend, UI, script host) landed
  object prototypes & hotspots; several §5.3 points were left to integration.
- **Decision:** (a) `prototype.delete` deletes its instances — a detached
  `Scripted` entity would have no script anywhere; (b) a Prototype-scope
  property set writes the default **and clears every instance's override** of
  that key, so propagation is real (instance values would otherwise win the
  resolution rule and silently swallow it); (c) `create_from_selection`
  re-anchors the selected entities into the prototype's drawing (prototype-
  local coords via the bounding-box origin) and renumbers them 0..n — drawing
  entities are prototype-internal; (d) `model.set_hotspot` re-dispatches the
  moved-to instance with `changed = { hotspot: key }` only on cross-entity
  moves; a script moving its own hotspot gets no re-dispatch (same-tick
  self-echo is suppressed host-side regardless).
- **Alternatives rejected:** detach-on-delete (orphans); keep-overrides
  propagation (silent no-op for instances that touched the key); frozen
  DrawList base drawing (makes the editor's drawing-canvas panel impossible);
  re-dispatch on self-moves (infinite-loop risk for scripts that set their
  own hotspot in `onUpdate`).
- **Consequences:** `.fcx` version bumps to 2 (v1 loads unchanged, re-saves
  as v2); prototype ops re-dispatch affected instances explicitly **and**
  emit `document_changed` — the host's generic broadcast then duplicates the
  affected instances' `onUpdate` (runs twice per mutation; TASKS 14.10
  tracks the dedupe). Prototype editor preview is a local render; a
  `prototype.preview` backend op (live script execution in preview) is an
  open enhancement, not yet specced.
