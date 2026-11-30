/**
 * Prototype registry API (M14.4–14.8, DESIGN §5.3 / D-019).
 *
 * Every call goes through the registry (`runCommand`) with the §5.3 command
 * ids — buttons never talk to bespoke backend commands (§8.1). Arg shapes
 * below match the landed proto-core registry schemas (integration-verified
 * against `src-tauri/src/registry.rs`):
 *
 * - **Graceful unavailability**: when a command is not registered
 *   ("unknown command" / "has no handler" / explicit NotYetAvailable), the
 *   wrappers throw [`PrototypeBackendUnavailable`]; the UI renders an
 *   explanatory empty state instead of breaking (TASKS 14.4/14.5 note).
 * - **Arg-shape tolerance**: wrappers send the documented camelCase shape
 *   first (`instanceId`, `prototypeId`, …) and retry once with snake_case
 *   keys if the backend rejects the shape — harmless belt-and-braces.
 */

import { useCallback, useEffect, useState } from "react";

import { runCommand } from "@/ipc";
import type { HotspotDef, PrototypeSummary, PrototypeProperty, InstanceNode, SlotDef, SlotRef } from "@/types";

/** Thrown when the proto-core backend commands are not available (yet). */
export class PrototypeBackendUnavailable extends Error {
  constructor(public readonly commandId: string, cause: unknown) {
    super(
      `backend command '${commandId}' is not available yet (proto-core lane pending): ${String(cause)}`,
    );
    this.name = "PrototypeBackendUnavailable";
  }
}

/** Heuristic: backend rejections that mean "not implemented / not registered". */
function isUnavailable(err: unknown): boolean {
  const msg = typeof err === "string" ? err : err instanceof Error ? err.message : String(err);
  return (
    /unknown command/i.test(msg) ||
    /no handler/i.test(msg) ||
    /not\s*yet\s*available/i.test(msg) ||
    /NotImplemented/i.test(msg) ||
    /not registered/i.test(msg)
  );
}

/** camelCase → snake_case (fallback arg shape for the proto-core lane). */
function snakeKeys(args: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(args)) {
    out[k.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`)] = v;
  }
  return out;
}

/** Dispatch `id` with `args`; on rejection retry once with snake_case keys. */
async function runTolerant(id: string, args: Record<string, unknown>): Promise<unknown> {
  try {
    return await runCommand(id, args);
  } catch (err) {
    if (isUnavailable(err)) throw new PrototypeBackendUnavailable(id, err);
    // shape mismatch? retry snake_case before giving up
    try {
      return await runCommand(id, snakeKeys(args));
    } catch (err2) {
      if (isUnavailable(err2)) throw new PrototypeBackendUnavailable(id, err2);
      throw err2;
    }
  }
}

// --------------------------------------------------------------- read side

/** Defensive field readers — proto-core owns the exact serde shape. */
function num(v: unknown): number | null {
  if (typeof v === "number" && Number.isFinite(v)) return v;
  if (typeof v === "string" && /^\d+$/.test(v)) return Number(v);
  return null;
}

function items(payload: unknown): unknown[] {
  if (Array.isArray(payload)) return payload;
  if (payload && typeof payload === "object") {
    const rec = payload as Record<string, unknown>;
    if (Array.isArray(rec.prototypes)) return rec.prototypes;
    if (Array.isArray(rec.items)) return rec.items;
  }
  return [];
}

/**
 * Wire → UI property. Core serializes the value type as a nested tagged object
 * (`kind: {kind: "enum", options}`) and the scope in lowercase.
 */
export function normalizeProperty(raw: unknown): PrototypeProperty {
  const p = raw as Record<string, unknown>;
  const kind = p.kind as { kind?: string; options?: string[] } | string | undefined;
  const nested = typeof kind === "object" && kind !== null ? kind : null;
  return {
    ...(p as unknown as PrototypeProperty),
    kind: nested?.kind ?? (typeof kind === "string" ? kind : "text"),
    options: nested?.options ?? (p.options as string[] | undefined),
    scope: String(p.scope).toLowerCase() === "prototype" ? "Prototype" : "Instance",
  };
}

/** UI → wire property (inverse of [`normalizeProperty`]). */
export function wireProperty(p: PrototypeProperty): Record<string, unknown> {
  const { options, kind, scope, ...rest } = p;
  return {
    ...rest,
    kind: kind === "enum" ? { kind, options: options ?? [] } : { kind },
    scope: scope.toLowerCase(),
  };
}

/** Wire scope tags are lowercase; the UI uses the capitalized names. */
function scopeName(v: unknown): "Instance" | "Prototype" {
  return String(v).toLowerCase() === "prototype" ? "Prototype" : "Instance";
}

/** Normalize one `prototype.list` entry into [`PrototypeSummary`]. */
function normalizeProto(raw: unknown): PrototypeSummary | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const id = num(r.id);
  if (id == null) return null;
  return {
    id,
    name: typeof r.name === "string" ? r.name : `Prototype ${id}`,
    source: typeof r.source === "string" ? r.source : "",
    drawing: Array.isArray(r.drawing) ? (r.drawing as PrototypeSummary["drawing"]) : [],
    properties: Array.isArray(r.properties) ? r.properties.map(normalizeProperty) : [],
    hotspots: Array.isArray(r.hotspots)
      ? (r.hotspots as HotspotDef[]).map((h) => ({ ...h, mode: scopeName(h.mode) }))
      : [],
    slots: Array.isArray(r.slots)
      ? (r.slots as SlotDef[]).map((s) => ({ ...s, scope: scopeName(s.scope) }))
      : [],
    construction: (r.construction as PrototypeSummary["construction"]) ?? null,
    volatile: r.volatile === true,
    snapshot: r.snapshot === true,
    // M16 (§5.4): recursive placement count + definition children — read
    // defensively; absent until the m16-backend lane lands.
    occurrences: num(r.occurrences) ?? undefined,
    children: Array.isArray(r.children) ? (r.children as PrototypeSummary["children"]) : undefined,
    external: typeof r.external === "boolean" ? r.external : undefined,
  };
}

/**
 * List all prototypes via the `prototype.list` registry command. Also
 * accepts a registry already embedded in the snapshot (`document.prototypes`,
 * once proto-core serializes it) via [`prototypesFromSnapshot`].
 */
export async function listPrototypes(): Promise<PrototypeSummary[]> {
  return normalizePrototypes(await runTolerant("prototype.list", {}));
}

/** The `prototype.list` answer in the shape the canvas reads. */
export function normalizePrototypes(payload: unknown): PrototypeSummary[] {
  return items(payload)
    .map(normalizeProto)
    .filter((p): p is PrototypeSummary => p != null);
}

/** Prototype registry from the snapshot, when the backend embeds it. */
export function prototypesFromSnapshot(
  document: { prototypes?: PrototypeSummary[] } | null | undefined,
): PrototypeSummary[] {
  return (document?.prototypes ?? []).map(normalizeProto).filter((p): p is PrototypeSummary => p != null);
}

// ------------------------------------------------------------ write side

/**
 * Instantiate a prototype at world position (x, y). Returns the new
 * instance entity id (`{ id }` payload, read defensively).
 *
 * M16 (§5.4) pins the arg shape as `{ prototypeId, x, y }`; the M14 backend
 * (integration-verified) expects `{ id, x, y }`. Try the pinned shape first,
 * fall back to the M14 shape on any rejection so both backend generations
 * work.
 */
export async function instantiatePrototype(
  prototypeId: number,
  x: number,
  y: number,
): Promise<number | null> {
  let out: unknown;
  try {
    out = await runTolerant("prototype.instantiate", { prototypeId, x, y });
  } catch (err) {
    if (err instanceof PrototypeBackendUnavailable) throw err;
    out = await runTolerant("prototype.instantiate", { id: prototypeId, x, y });
  }
  if (out && typeof out === "object") {
    const rec = out as Record<string, unknown>;
    return num(rec.id) ?? num(rec.entityId) ?? num(rec.entity_id) ?? num(rec.instanceId) ?? num(rec.instance_id);
  }
  return null;
}

/**
 * Update a prototype's editable parts (name / source / drawing / hotspots) —
 * the prototype editor's save path (14.5) and the inline rename (14.4).
 * Backend arg shape: `{ id, patch }` (flat form also accepted).
 */
export async function updatePrototype(
  prototypeId: number,
  patch: Partial<Pick<PrototypeSummary, "name" | "source" | "drawing" | "hotspots" | "properties" | "slots">>,
): Promise<void> {
  await runTolerant("prototype.update", {
    id: prototypeId,
    patch: {
      ...patch,
      ...(patch.properties ? { properties: patch.properties.map(wireProperty) } : {}),
      ...(patch.hotspots
        ? { hotspots: patch.hotspots.map((h) => ({ ...h, mode: String(h.mode).toLowerCase() })) }
        : {}),
      ...(patch.slots
        ? { slots: patch.slots.map((s) => ({ ...s, scope: String(s.scope).toLowerCase() })) }
        : {}),
    },
  });
}

export async function deletePrototype(prototypeId: number): Promise<void> {
  // Backend arg shape: `EntityIdArgs { id }`.
  await runTolerant("prototype.delete", { id: prototypeId });
}

// ------------------------------------------------------- slots, links, clicks

/** One atomic placement update (used while dragging and constructing). */
export interface InstanceConfig {
  instanceId: number;
  origin?: [number, number];
  axisU?: [number, number];
  axisV?: [number, number];
  properties?: Record<string, unknown>;
  /** Object-local points. */
  hotspots?: Record<string, [number, number]>;
}

export async function configureInstance(config: InstanceConfig): Promise<void> {
  await runCommand("instance.configure", config);
}

export async function createLink(from: SlotRef, to: SlotRef): Promise<void> {
  await runCommand("link.create", { from, to });
}

export async function deleteLink(linkId: number): Promise<void> {
  await runCommand("link.delete", { linkId });
}

export async function setSlotValue(instanceId: number, key: string, value: unknown): Promise<void> {
  await runCommand("prototype.slot.set", { instanceId, key, value });
}

// ------------------------------------------------------- edit context (M16)

/**
 * M16 (§5.4): enter in-place definition editing for a prototype. Backend
 * command lands with the m16-backend lane — callers must catch
 * [`PrototypeBackendUnavailable`] and keep the UI usable (16.5 wires the
 * double-click entry).
 */
export async function enterEditContext(prototypeId: number): Promise<void> {
  await runTolerant("prototype.edit.enter", { id: prototypeId, prototypeId });
}

/**
 * M16 (§5.4): leave in-place definition editing (`prototype.edit.exit`, no
 * args). Until the backend command lands this throws
 * [`PrototypeBackendUnavailable`]; the chrome clears its LOCAL state anyway
 * so the UI never gets stuck.
 */
export async function exitEditContext(): Promise<void> {
  await runTolerant("prototype.edit.exit", {});
}

/**
 * M16 (§5.4): full instance tree (root placements + per-prototype children)
 * for the canvas overlay / instance inspector. Defensive payload reads; the
 * m16-backend lane owns the exact shape.
 */
export interface InstanceTree {
  roots: InstanceNode[];
  /** Per-prototype definition children, keyed by prototype id. */
  byPrototype: Record<string, InstanceNode[]>;
  /** `Document.edit_context` (prototype id or null). */
  editContext: number | null;
}

export async function fetchInstanceTree(): Promise<InstanceTree> {
  const payload = await runTolerant("prototype.tree", {});
  const rec = (payload && typeof payload === "object" ? payload : {}) as Record<string, unknown>;
  const asNodes = (v: unknown): InstanceNode[] => (Array.isArray(v) ? (v as InstanceNode[]) : []);
  const byProto: Record<string, InstanceNode[]> = {};
  if (rec.byPrototype && typeof rec.byPrototype === "object") {
    for (const [k, v] of Object.entries(rec.byPrototype as Record<string, unknown>)) {
      byProto[k] = asNodes(v);
    }
  } else if (rec.children && typeof rec.children === "object") {
    for (const [k, v] of Object.entries(rec.children as Record<string, unknown>)) {
      byProto[k] = asNodes(v);
    }
  }
  const editRaw = rec.editContext ?? rec.edit_context;
  return {
    roots: asNodes(rec.roots ?? rec.instances ?? rec.tree),
    byPrototype: byProto,
    editContext: num(editRaw),
  };
}

/**
 * "Prototype from selection" (14.8, D-019): selected entities become the new
 * prototype's base drawing, replaced by a single instance.
 */
export async function createFromSelection(name?: string): Promise<number | null> {
  const out = await runTolerant(
    "prototype.create_from_selection",
    name ? { name } : {},
  );
  if (out && typeof out === "object") {
    const rec = out as Record<string, unknown>;
    return num(rec.id) ?? num(rec.prototypeId) ?? num(rec.prototype_id);
  }
  return null;
}

// ------------------------------------------------------- instances (M16 §5.4)

/**
 * M16 (§5.4): move/transform a placement — `instance.transform
 * {instanceId, origin?, axisU?, axisV?}` (pinned §5.4 shape; snake_case keys
 * retried by `runTolerant`).
 */
export async function instanceTransform(patch: {
  instanceId: number;
  origin?: [number, number];
  axisU?: [number, number];
  axisV?: [number, number];
}): Promise<void> {
  await runTolerant("instance.transform", patch as unknown as Record<string, unknown>);
}

/** M16 (§5.4): delete a placement (recursive — nested placements live in definitions). */
export async function instanceDelete(instanceId: number): Promise<void> {
  await runTolerant("instance.delete", { instanceId });
}

/**
 * M16 (§5.4): add a nested placement. With `parentInstanceId` the child is
 * owned by that instance; without one the EDIT CONTEXT's prototype owns it
 * (`{prototypeId, x, y}` — §5.4 "prototypeId (edit context)").
 */
export async function instanceAddChild(args: {
  parentInstanceId?: number;
  /** The prototype being placed. */
  prototypeId: number;
  x: number;
  y: number;
}): Promise<number | null> {
  const pinned = args.parentInstanceId != null
    ? { parentInstanceId: args.parentInstanceId, prototypeId: args.prototypeId, x: args.x, y: args.y }
    : { prototypeId: args.prototypeId, x: args.x, y: args.y };
  const out = await runTolerant("instance.add_child", pinned as unknown as Record<string, unknown>);
  if (out && typeof out === "object") {
    const rec = out as Record<string, unknown>;
    return num(rec.id) ?? num(rec.instanceId) ?? num(rec.instance_id);
  }
  return num(out as unknown);
}

/**
 * M16 (§5.4): explode a placement — its resolved content becomes ordinary
 * entities in the parent context (script drawables baked/dropped backend-side).
 */
export async function explodeInstance(instanceId: number): Promise<void> {
  await runTolerant("prototype.explode", { instanceId });
}

/**
 * M16 (§5.4): commit an instance-mode hotspot current — pinned shape
 * `{instanceId, key, current: [x, y]}`; falls back to the flat
 * `{instanceId, key, x, y}` on rejection (both backend generations).
 */
export async function setInstanceHotspot(
  instanceId: number,
  key: string,
  x: number,
  y: number,
): Promise<void> {
  try {
    await runTolerant("prototype.hotspot.set", { instanceId, key, current: [x, y] });
  } catch (err) {
    if (err instanceof PrototypeBackendUnavailable) throw err;
    await runTolerant("prototype.hotspot.set", { instanceId, key, x, y });
  }
}

/**
 * M16 (§5.4): instance-addressed property set — `prototype.property.set
 * {instanceId, key, value}` (Instance scope); Prototype scope keeps the
 * shared-default shape.
 */
export async function setInstanceProperty(
  instanceId: number,
  key: string,
  value: unknown,
): Promise<void> {
  await runTolerant("prototype.property.set", { instanceId, key, value });
}

/**
 * Scoped property set (14.6, §5.3):
 * - Instance scope → writes that instance's `property_values` (entity id).
 * - Prototype scope → writes the shared default (propagates to all
 *   instances, each gets `onUpdate`).
 */
export async function setProperty(
  scope: "Instance" | "Prototype",
  targetId: number,
  key: string,
  value: unknown,
): Promise<void> {
  // Backend arg shape: `PropertySetArgs { instanceId?, prototypeId?, key, value }`.
  const args =
    scope === "Instance"
      ? { instanceId: targetId, key, value }
      : { prototypeId: targetId, key, value };
  await runTolerant("prototype.property.set", args);
}

/**
 * Hotspot current-point set (14.7): persists the dragged instance-mode
 * point and fires the instance's `onUpdate` (`args.changed.hotspot = key`).
 * Backend arg shape: `HotspotSetArgs { instanceId?, prototypeId?, key, x, y }`.
 */
export async function setHotspot(
  entityId: number,
  key: string,
  x: number,
  y: number,
): Promise<void> {
  await runTolerant("prototype.hotspot.set", { instanceId: entityId, key, x, y });
}

// ------------------------------------------------------------------ hook

export interface PrototypesState {
  prototypes: PrototypeSummary[];
  /** True once `prototype.list` answered "not available" (proto-core lane). */
  unavailable: boolean;
  /** Last non-unavailability error (surfaced in the browser panel). */
  error: string | null;
  refresh: () => void;
}

/**
 * Load + re-load the prototype registry. Re-runs whenever `onChangeKey`
 * changes (callers pass the document snapshot identity so external
 * mutations re-sync the list). Snapshot-embedded registries
 * (`document.prototypes`) short-circuit the command round-trip.
 */
export function usePrototypes(onChangeKey: unknown): PrototypesState {
  const [state, setState] = useState<Omit<PrototypesState, "refresh">>({
    prototypes: [],
    unavailable: false,
    error: null,
  });
  const [tick, setTick] = useState(0);

  useEffect(() => {
    let alive = true;
    setState((s) => ({ ...s, error: null }));
    listPrototypes()
      .then((prototypes) => {
        if (alive) setState({ prototypes, unavailable: false, error: null });
      })
      .catch((err) => {
        if (!alive) return;
        if (err instanceof PrototypeBackendUnavailable) {
          setState({ prototypes: [], unavailable: true, error: null });
        } else {
          setState({ prototypes: [], unavailable: false, error: String(err) });
        }
      });
    return () => {
      alive = false;
    };
  }, [onChangeKey, tick]);

  const refresh = useCallback(() => setTick((t) => t + 1), []);
  return { ...state, refresh };
}
