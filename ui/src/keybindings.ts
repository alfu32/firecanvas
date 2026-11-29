/**
 * Keybinding table (M5.11 / DESIGN.md §8.1): ONE data table binding key
 * combos to **command ids / tool ids** — no bespoke hot-path handlers in
 * components. The palette (M13), the keybinding editor and this table share
 * the same registry semantics.
 *
 * A binding is `{ key, ctrl?, shift?, alt?, target, … }`:
 * - `target: { kind: "tool" }` → sets the active canvas tool (local UI state;
 *   entity *creation* itself is still dispatched by the canvas through the
 *   registry `entity.create.*` on commit).
 * - `target: { kind: "command" }` → dispatches a registry command via
 *   `runCommand`. `perSelected: true` runs it once per selected entity with
 *   per-entity args resolved by `argsFor` (data in the table, not in handlers).
 * - `target: { kind: "ui" }` → the two UI-local actions that are not registry
 *   commands (open the command panel).
 *
 * `document.undo` / `document.redo` are placeholders: the registry does not
 * carry them yet (M-future); dispatch errors are swallowed with a note.
 */

import type { Entity } from "@/types";
import type { Tool } from "@/actions";

export type BindingTarget =
  | { kind: "tool"; tool: Tool }
  | { kind: "command"; commandId: string }
  | { kind: "ui"; action: "commandPanel" | "duplicate" };

export interface KeybindingEntry {
  /** Stable name (keybinding editor / display). */
  id: string;
  /** Canonical key name: lowercase `ev.key` ("v", "delete", "arrowup", "escape"). */
  key: string;
  ctrl?: boolean;
  shift?: boolean;
  alt?: boolean;
  target: BindingTarget;
  /** Run once per selected entity (args resolved per entity). */
  perSelected?: boolean;
  /** Static args, or per-entity args when `perSelected` is set. */
  args?: Record<string, unknown> | ((entity: Entity) => Record<string, unknown>);
  /** M16 (§5.4): run once per selected INSTANCE (args per instance id). */
  perInstance?: boolean;
  /** Per-instance args when `perInstance` is set (default `{instanceId}`). */
  argsForInstance?: (instanceId: number) => Record<string, unknown>;
  /** Allow firing while focus is in a text field (default: skip there). */
  allowInTextField?: boolean;
  /** Human-readable hint (palette / keybinding editor). */
  description: string;
}

/** Nudge distance in world units (plain arrows / shift+arrows). */
export const NUDGE_SMALL = 1;
export const NUDGE_LARGE = 10;

/** The single keybinding table (order = match priority; first match wins). */
export const KEYBINDINGS: KeybindingEntry[] = [
  // ---- tools (select is also Escape's landing tool) ------------------------
  { id: "tool.select", key: "v", target: { kind: "tool", tool: "select" }, description: "Select tool" },
  { id: "tool.rect", key: "r", target: { kind: "tool", tool: "rect" }, description: "Rectangle tool" },
  { id: "tool.ellipse", key: "o", target: { kind: "tool", tool: "ellipse" }, description: "Ellipse tool" },
  { id: "tool.line", key: "l", target: { kind: "tool", tool: "line" }, description: "Line tool" },
  { id: "tool.ink", key: "i", target: { kind: "tool", tool: "ink" }, description: "Ink tool" },
  { id: "tool.path", key: "p", target: { kind: "tool", tool: "path" }, description: "Path (pen) tool" },
  { id: "tool.text", key: "t", target: { kind: "tool", tool: "text" }, description: "Text tool" },
  { id: "tool.escape", key: "escape", target: { kind: "tool", tool: "select" }, allowInTextField: true, description: "Back to select tool" },
  {
    id: "ui.commandPanel",
    key: "p",
    ctrl: true,
    shift: true,
    target: { kind: "ui", action: "commandPanel" },
    allowInTextField: true,
    description: "Open the command panel",
  },

  // ---- editing (registry commands) -----------------------------------------
  {
    id: "entity.delete",
    key: "delete",
    target: { kind: "command", commandId: "entity.delete" },
    perSelected: true,
    args: (e) => ({ id: e.id }),
    description: "Delete selected entities",
  },
  {
    id: "entity.delete.backspace",
    key: "backspace",
    target: { kind: "command", commandId: "entity.delete" },
    perSelected: true,
    args: (e) => ({ id: e.id }),
    description: "Delete selected entities (Backspace)",
  },
  // ---- M16 (§5.4): instance selection (SelectionTarget "instance") --------
  // Delete also removes selected INSTANCES: `handleKeybinding` dispatches the
  // entity entry per selected entity and (jointly) the instance entry per
  // selected instance; when only instances are selected the entity entry is
  // skipped (empty selection) and these match instead.
  {
    id: "instance.delete",
    key: "delete",
    target: { kind: "command", commandId: "instance.delete" },
    perInstance: true,
    argsForInstance: (id) => ({ instanceId: id }),
    description: "Delete selected instances",
  },
  {
    id: "instance.delete.backspace",
    key: "backspace",
    target: { kind: "command", commandId: "instance.delete" },
    perInstance: true,
    argsForInstance: (id) => ({ instanceId: id }),
    description: "Delete selected instances (Backspace)",
  },
  {
    id: "document.undo",
    key: "z",
    ctrl: true,
    target: { kind: "command", commandId: "document.undo" },
    description: "Undo",
  },
  {
    id: "document.redo",
    key: "z",
    ctrl: true,
    shift: true,
    target: { kind: "command", commandId: "document.redo" },
    description: "Redo",
  },
  {
    id: "document.redo.y",
    key: "y",
    ctrl: true,
    target: { kind: "command", commandId: "document.redo" },
    description: "Redo",
  },

  {
    id: "selection.duplicate",
    key: "d",
    ctrl: true,
    target: { kind: "ui", action: "duplicate" },
    description: "Duplicate the selection",
  },

  // ---- nudge selection (arrows = 1 unit, shift+arrows = 10 units) ----------
  ...nudgeEntries(),
];

/** Generate the eight arrow-nudge entries from one loop (still table data). */
function nudgeEntries(): KeybindingEntry[] {
  const dirs = [
    { key: "arrowup", dx: 0, dy: -1, name: "up" },
    { key: "arrowdown", dx: 0, dy: 1, name: "down" },
    { key: "arrowleft", dx: -1, dy: 0, name: "left" },
    { key: "arrowright", dx: 1, dy: 0, name: "right" },
  ];
  return dirs.flatMap((d) => [
    {
      id: `entity.nudge.${d.name}`,
      key: d.key,
      target: { kind: "command", commandId: "entity.update" } as BindingTarget,
      perSelected: true,
      args: (e: Entity) => ({ id: e.id, x: e.anchor.x + d.dx * NUDGE_SMALL, y: e.anchor.y + d.dy * NUDGE_SMALL }),
      description: `Nudge selection ${d.name} by ${NUDGE_SMALL} unit`,
    },
    {
      id: `entity.nudge.${d.name}.large`,
      key: d.key,
      shift: true,
      target: { kind: "command", commandId: "entity.update" } as BindingTarget,
      perSelected: true,
      args: (e: Entity) => ({ id: e.id, x: e.anchor.x + d.dx * NUDGE_LARGE, y: e.anchor.y + d.dy * NUDGE_LARGE }),
      description: `Nudge selection ${d.name} by ${NUDGE_LARGE} units`,
    },
  ]);
}

// ------------------------------------------------------------------ matching

export interface KeyEventLike {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

// ------------------------------------------------------------ user bindings

/** A key combination as the user sets it. */
export interface Combo {
  key: string;
  ctrl?: boolean;
  shift?: boolean;
  alt?: boolean;
}

/** Entry id → the user's combo, or null for "no key". */
export type Overrides = Record<string, Combo | null>;

const STORAGE_KEY = "firecanvas-keybindings";
let overrides: Overrides = load();

function load(): Overrides {
  try {
    return JSON.parse(globalThis.localStorage?.getItem(STORAGE_KEY) ?? "{}") as Overrides;
  } catch {
    return {};
  }
}

/** Change (or, with `undefined`, reset) one entry's combo. */
export function setBinding(id: string, combo: Combo | null | undefined): void {
  if (combo === undefined) delete overrides[id];
  else overrides = { ...overrides, [id]: combo };
  try {
    globalThis.localStorage?.setItem(STORAGE_KEY, JSON.stringify(overrides));
  } catch {
    // the binding still applies for this session
  }
}

/** The combo an entry answers to now. */
export function comboOf(entry: KeybindingEntry): Combo | null {
  return entry.id in overrides ? overrides[entry.id] : entry;
}

export function isCustom(id: string): boolean {
  return id in overrides;
}

/** The combo a key press stands for; null for a modifier on its own. */
export function comboFromEvent(ev: KeyEventLike): Combo | null {
  const key = ev.key.toLowerCase();
  if (["control", "shift", "alt", "meta"].includes(key)) return null;
  return {
    key,
    ...(ev.ctrlKey || ev.metaKey ? { ctrl: true } : {}),
    ...(ev.shiftKey ? { shift: true } : {}),
    ...(ev.altKey ? { alt: true } : {}),
  };
}

const sameCombo = (a: Combo, b: Combo) =>
  a.key === b.key && !!a.ctrl === !!b.ctrl && !!a.shift === !!b.shift && !!a.alt === !!b.alt;

/**
 * Other entries already answering to `combo`. Entries that run the same action
 * (delete entities / delete objects) are meant to share a key.
 */
export function conflictsOf(id: string, combo: Combo): KeybindingEntry[] {
  const family = (entryId: string) => entryId.replace(/\.(backspace|y)$/, "").replace(/^(entity|instance)\.delete$/, "delete");
  return KEYBINDINGS.filter((e) => {
    const own = comboOf(e);
    return family(e.id) !== family(id) && own !== null && sameCombo(own, combo);
  });
}

export function formatCombo(combo: Combo | null): string {
  if (!combo) return "—";
  const name = combo.key === "escape" ? "Esc" : combo.key === " " ? "Space" : combo.key.charAt(0).toUpperCase() + combo.key.slice(1);
  return [combo.ctrl && "Ctrl", combo.alt && "Alt", combo.shift && "Shift", name].filter(Boolean).join("+");
}

/** Does the event match the entry's combo? (Ctrl ≈ Cmd for macOS users.) */
export function matchesBinding(ev: KeyEventLike, entry: KeybindingEntry): boolean {
  const combo = comboOf(entry);
  if (!combo) return false;
  const key = ev.key.toLowerCase();
  if (key !== combo.key) return false;
  const ctrl = ev.ctrlKey || ev.metaKey;
  if (!!combo.ctrl !== ctrl) return false;
  if (!!combo.shift !== ev.shiftKey) return false;
  if (!!combo.alt !== ev.altKey) return false;
  return true;
}

/** First matching entry for the event, or null. */
export function matchKeybinding(ev: KeyEventLike): KeybindingEntry | null {
  for (const entry of KEYBINDINGS) {
    if (matchesBinding(ev, entry)) return entry;
  }
  return null;
}

// ------------------------------------------------------------------- context

/** Everything the generic runner needs; provided once by `App`. */
export interface KeybindingContext {
  /** Currently selected entities (for `perSelected` resolution). */
  selection: Entity[];
  /** M16 (§5.4): currently selected instance ids (for `perInstance`). */
  instanceSelection?: number[];
  setTool: (tool: Tool) => void;
  runCommand: (id: string, args?: unknown) => Promise<unknown>;
  /** Refresh the snapshot after mutations. */
  onChanged: () => void;
  openCommandPanel: () => void;
  /** Duplicate the whole selection (entities + instances). */
  duplicate?: () => void;
  /** True when the event focus is inside a text-entry widget. */
  inTextField: boolean;
  /** The active canvas tool (lets Escape entries reason about state). */
  currentTool?: Tool;
  /**
   * M16 edit-context Escape semantics (§5.4): when the Escape entry matches
   * AND the select tool is already active, this runs first — return true if
   * it consumed the key (leaves the edit context); false/undefined falls
   * through to the plain "back to select tool" behavior.
   */
  onEscapeWhenSelect?: () => boolean;
}

/**
 * Generic runner — the ONLY key event handler in the app. Tool targets set
 * the tool; command targets dispatch the registry (per-entity when declared);
 * placeholder commands that are not registered yet fail softly.
 */
export function handleKeybinding(ev: KeyboardEvent, ctx: KeybindingContext): void {
  let entry = matchKeybinding(ev);
  if (!entry) return;
  // Empty entity selection: a perSelected entry would dispatch nothing — fall
  // through to the next binding for the same combo (M16: instance.delete
  // matches Delete/Backspace when only instances are selected).
  if (entry.perSelected && ctx.selection.length === 0) {
    const idx = KEYBINDINGS.indexOf(entry);
    entry = KEYBINDINGS.slice(idx + 1).find((e) => matchesBinding(ev, e)) ?? entry;
  }
  if (ctx.inTextField && !entry.allowInTextField) return;

  ev.preventDefault();

  switch (entry.target.kind) {
    case "tool":
      // M16: Escape with Select already active → leave the edit context
      // (tool/draft cancellation happened on the previous Escape, which
      // landed here with a non-select tool).
      if (
        entry.target.tool === "select" &&
        ctx.currentTool === "select" &&
        ctx.onEscapeWhenSelect?.()
      ) {
        return;
      }
      ctx.setTool(entry.target.tool);
      return;
    case "ui":
      if (entry.target.action === "commandPanel") ctx.openCommandPanel();
      if (entry.target.action === "duplicate") ctx.duplicate?.();
      return;
    case "command": {
      const { commandId } = entry.target;
      const dispatches: Promise<unknown>[] = [];
      // one key press is one undo step, however many commands it takes
      const grouped = entry.perSelected || entry.perInstance;
      if (grouped) dispatches.push(ctx.runCommand("history.begin"));
      if (entry.perSelected) {
        for (const entity of ctx.selection) {
          const args = typeof entry.args === "function" ? entry.args(entity) : entry.args;
          dispatches.push(ctx.runCommand(commandId, args));
        }
      }
      if (entry.perInstance) {
        for (const id of ctx.instanceSelection ?? []) {
          const args = entry.argsForInstance ? entry.argsForInstance(id) : { instanceId: id };
          dispatches.push(ctx.runCommand(commandId, args));
        }
      }
      if (!entry.perSelected && !entry.perInstance) {
        const args = typeof entry.args === "function" ? entry.args(undefined as never) : entry.args;
        dispatches.push(ctx.runCommand(commandId, args));
      }
      // M16 joint delete: the entity-delete entry matched with BOTH halves of
      // the §5.4 selection present — the instance half rides the same user
      // intent (Delete removes whatever is selected, entities + instances).
      if (
        entry.target.commandId === "entity.delete" &&
        (ctx.instanceSelection?.length ?? 0) > 0
      ) {
        for (const id of ctx.instanceSelection!) {
          dispatches.push(ctx.runCommand("instance.delete", { instanceId: id }));
        }
      }
      void Promise.allSettled(dispatches)
        .then(() => (grouped ? ctx.runCommand("history.end") : undefined))
        .then(() => ctx.onChanged());
      return;
    }
  }
}
