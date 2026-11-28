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
import type { HotspotDef, PrototypeSummary, PrototypeProperty } from "@/types";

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
    properties: Array.isArray(r.properties) ? (r.properties as PrototypeProperty[]) : [],
    hotspots: Array.isArray(r.hotspots) ? (r.hotspots as HotspotDef[]) : [],
  };
}

/**
 * List all prototypes via the `prototype.list` registry command. Also
 * accepts a registry already embedded in the snapshot (`document.prototypes`,
 * once proto-core serializes it) via [`prototypesFromSnapshot`].
 */
export async function listPrototypes(): Promise<PrototypeSummary[]> {
  const payload = await runTolerant("prototype.list", {});
  return items(payload)
    .map(normalizeProto)
    .filter((p): p is PrototypeSummary => p != null);
}

/** Prototype registry from the snapshot, when the backend embeds it. */
export function prototypesFromSnapshot(
  document: { prototypes?: PrototypeSummary[] } | null | undefined,
): PrototypeSummary[] {
  return (document?.prototypes ?? []).filter((p) => p && typeof p.id === "number");
}

// ------------------------------------------------------------ write side

/**
 * Instantiate a prototype at world position (x, y). Returns the new
 * instance entity id (`{ id }` payload, read defensively).
 */
export async function instantiatePrototype(
  prototypeId: number,
  x: number,
  y: number,
): Promise<number | null> {
  // Backend arg shape: `PrototypeInstantiateArgs { id, x, y }`.
  const out = await runTolerant("prototype.instantiate", { id: prototypeId, x, y });
  if (out && typeof out === "object") {
    const rec = out as Record<string, unknown>;
    return num(rec.id) ?? num(rec.entityId) ?? num(rec.entity_id);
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
  patch: Partial<Pick<PrototypeSummary, "name" | "source" | "drawing" | "hotspots" | "properties">>,
): Promise<void> {
  await runTolerant("prototype.update", { id: prototypeId, patch });
}

export async function deletePrototype(prototypeId: number): Promise<void> {
  // Backend arg shape: `EntityIdArgs { id }`.
  await runTolerant("prototype.delete", { id: prototypeId });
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
