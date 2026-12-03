//! Worker entry — one Bun Worker per script class (D-005).
//!
//! Lifecycle per class:
//!   1. parent sends `{kind:"init", classKey, source, workDir}`;
//!   2. worker writes the source to a unique file under `workDir` and imports
//!      it as a module (fresh filename per version — query-param imports
//!      bypass tsconfig discovery and break JSX, verified on Bun 1.4.5);
//!   3. module hooks are extracted (class-style or top-level-function style,
//!      v1 parity);
//!   4. the parent dispatches hooks per instance; the worker replies with a
//!      normalized `{draw, ui}` result which the host diffs (D-010).
//!
//! Body/prototype semantics (v1 parity): the module body runs once per class
//! — helpers and `this`-less state there are class-prototype state shared by
//! every instance in the worker; class-style scripts get one instance object
//! per `scriptId`, so instance state lives on `this`.
//!
//! Timers are native (`setTimeout`/`setInterval` — script authors schedule
//! their own refreshes, D-006); a timer callback calls `refresh()` to ask the
//! host for an `onUpdate` pass. Timers belong to the instance that started
//! them and are cleared when it stops. `$REFRESH(ms)` is the declarative form.
//!
//! Scripts declare their interface with the `$…` globals (declare.ts, D-028). `FC_BUDGET_MS` on the parent side bounds each
//! dispatched hook (watchdog → `worker.terminate()`, so even a synchronous
//! `while(true)` is killed — it cannot block the host).

import { emit, latest, receive, type Cursor } from "./stream.ts";
import { Fragment } from "./protocol.ts";
import { AsyncLocalStorage } from "node:async_hooks";
import { initBridge, resolveHostCall, http, db, ai, mail, memory, report, fs, xml } from "./bridge.ts";
import { table } from "./table.ts";
import { json } from "./jsonpath.ts";
import { calendar } from "./calendar.ts";
import {
  declarationGlobals,
  emptyManifest,
  setSinkProvider,
  type Declaration,
  type DeclarationSink,
  type Manifest,
} from "./declare.ts";
import { model } from "./model.ts";
import {
  normalizeHookResult,
  type ChangedTrigger,
  type HotspotsMap,
  type PropertiesMap,
  type PrototypeInfo,
  type UiNode,
  type UiPlacement,
} from "./protocol.ts";
import { canvas } from "./canvas.ts";
import { graph } from "./graph.ts";

// ---------------------------------------------------------------------------
// Internal worker ↔ parent protocol (structured clone, not stdio)
// ---------------------------------------------------------------------------

interface WorkerInbound {
  kind: "init";
  classKey: string;
  source: string;
  workDir: string;
}
interface HookInbound {
  kind: "hook";
  seq: number;
  instanceId: string;
  hook: "onCreate" | "onUpdate" | "onUiInit" | "onUiChanged" | "onTimer";
  width: number;
  height: number;
  data: unknown;
  init: unknown;
  self: unknown;
  /** Prototype identity (`args.prototype`, DESIGN §5.4 / §2.12). */
  prototype?: PrototypeInfo | null;
  /** Resolved property values (`args.properties`, §2.12). */
  properties?: PropertiesMap | null;
  /** Resolved hotspot positions (`args.hotspots`, §2.12). */
  hotspots?: HotspotsMap | null;
  /** Resolved input slot values (`args.inputs`, §2.13). */
  inputs?: Record<string, unknown> | null;
  /** Last known output slot values (`args.outputs`, §2.13). */
  outputs?: Record<string, unknown> | null;
  ui?: unknown;
  /** Re-dispatch trigger (§2.12): `{ key, value }` (onUiChanged) or
   *  `{ property | hotspot: key }` (property/hotspot-driven onUpdate). */
  changed?: { key: string; value: unknown } | ChangedTrigger;
}
interface HostCallResultInbound {
  kind: "host_call_result";
  id: string;
  ok: boolean;
  result?: unknown;
  error?: string;
}
interface StopInstanceInbound {
  kind: "stop_instance";
  instanceId: string;
}
type Inbound = WorkerInbound | HookInbound | HostCallResultInbound | StopInstanceInbound;

// ---------------------------------------------------------------------------
// Module / hook extraction
// ---------------------------------------------------------------------------

const HOOK_NAMES = ["onCreate", "onUpdate", "onUiInit", "onUiChanged", "onTimer"] as const;
type HookName = (typeof HOOK_NAMES)[number];

interface LoadedClass {
  /** Constructor for class-style scripts (null for function-style). */
  ctor: (new () => Record<string, unknown>) | null;
  /** Function-style hooks (module top level), v1 parity. */
  fns: Partial<Record<HookName, (args: Record<string, unknown>) => unknown>>;
  placement: UiPlacement;
}

let loaded: LoadedClass | null = null;

/** Detect a class export whose prototype (or statics) define hooks. */
function extractClass(mod: Record<string, unknown>): LoadedClass | null {
  const candidates: Array<new () => unknown> = [];
  if (typeof mod.default === "function") candidates.push(mod.default as never);
  if (typeof mod.Component === "function") candidates.push(mod.Component as never);
  // Any other exported class with hooks (last one wins, like v1's single class).
  for (const value of Object.values(mod)) {
    if (typeof value === "function") candidates.push(value as never);
  }
  for (let i = candidates.length - 1; i >= 0; i--) {
    const ctor = candidates[i] as unknown as {
      prototype?: Record<string, unknown>;
    } & Record<string, unknown>;
    const proto = ctor.prototype ?? {};
    const hasHooks = HOOK_NAMES.some(
      (h) => typeof proto[h] === "function" || typeof ctor[h] === "function",
    );
    if (hasHooks) {
      return {
        ctor: candidates[i] as never,
        fns: {},
        placement: placementOf(mod, ctor),
      };
    }
  }
  return null;
}

function placementOf(mod: Record<string, unknown>, ctor?: unknown): UiPlacement {
  const fromMod = (mod as { uiPlacement?: unknown }).uiPlacement;
  const fromCtor = (ctor as { uiPlacement?: unknown } | undefined)?.uiPlacement;
  const v = fromCtor ?? fromMod;
  return v === "overlay" || v === "modal" ? v : "inspector";
}

/** Extract the class or top-level hooks from an evaluated script module. */
function extractLoaded(mod: Record<string, unknown>): LoadedClass {
  const cls = extractClass(mod);
  if (cls) return cls;
  // Function-style (v1 parity): top-level hook functions.
  const fns: LoadedClass["fns"] = {};
  for (const h of HOOK_NAMES) {
    if (typeof mod[h] === "function") fns[h] = mod[h] as never;
  }
  if (Object.keys(fns).length === 0) {
    throw new Error(
      "script defines no hooks — expected a class with onCreate/onUpdate methods or top-level onCreate/onUpdate functions",
    );
  }
  return { ctor: null, fns, placement: placementOf(mod) };
}

/** The file the loaded script was imported from. */
let scriptFile = "";

/** Where in the script an error arose, when Bun says. */
export function locate(error: unknown, file: string): { line: number; column: number } | undefined {
  const e = error as { errors?: unknown[]; position?: { line?: number; column?: number }; stack?: string };
  // a syntax error carries its position
  const position = e?.position ?? (e?.errors?.[0] as typeof e | undefined)?.position;
  let line = position?.line;
  let column = position?.column;
  if (!line && file) {
    const name = file.slice(file.lastIndexOf("/") + 1);
    const at = new RegExp(`${name.replace(/[.]/g, "\\.")}:(\\d+):(\\d+)`).exec(e?.stack ?? "");
    if (at) [line, column] = [Number(at[1]), Number(at[2])];
  }
  if (!line) return undefined;
  // the pragma shares the first line
  if (line === 1 && column) column = Math.max(1, column - "/** @jsxImportSource firecanvas */ ".length);
  return { line, column: column || 1 };
}

/** Import a source string as a fresh module; returns the extracted class. */
async function loadSource(classKey: string, source: string, workDir: string): Promise<LoadedClass> {
  const hash = String(Bun.hash(source));
  const safeKey = classKey.replace(/[^A-Za-z0-9_-]/g, "_") || "script";
  // JSX (D-011): the pragma selects our runtime wherever the file lives (Bun
  // looks tsconfig up from the process entry point, which a compiled sidecar
  // cannot rely on). Importing the source itself, with the pragma on its first
  // line, keeps the line numbers of errors those of the script.
  // Bun quirk (1.4.5): importing a file written microseconds earlier can hit
  // "Cannot find module" — a resolver-vs-fresh-write race under parallel
  // workers. Retry only that failure mode, rewriting the file per attempt;
  // anything else (syntax errors, missing imports) fails immediately.
  let lastError: unknown;
  for (let attempt = 0; attempt < 5; attempt++) {
    const file = `${workDir}/${safeKey}-${hash}${attempt > 0 ? `-${attempt}` : ""}.tsx`;
    try {
      scriptFile = file;
      await Bun.write(file, `/** @jsxImportSource firecanvas */ ${source}`);
      // Note: unique file per source version; never a query-param import
      // (that bypasses module resolution caching semantics).
      classManifest = emptyManifest();
      loading = { scope: "prototype", manifest: classManifest };
      try {
        const mod = (await import(file)) as Record<string, unknown>;
        return extractLoaded(mod);
      } finally {
        loading = null;
      }
    } catch (e) {
      lastError = e;
      const msg = e instanceof Error ? e.message : String(e);
      if (!msg.includes("Cannot find module")) throw e;
      await new Promise((r) => setTimeout(r, 25 * (attempt + 1)));
    }
  }
  throw lastError;
}

// ---------------------------------------------------------------------------
// Instances + hook dispatch
// ---------------------------------------------------------------------------

interface Instance {
  id: string;
  target: Record<string, unknown>;
  /** Declarations made inside this instance's `onCreate`. */
  manifest: Manifest;
  outputs: Record<string, unknown>;
  timers: Set<unknown>;
  /** This run of the instance as a stream emitter, and what it has received. */
  epoch: string;
  cursors: Map<string, Cursor>;
}

const instances = new Map<string, Instance>();

/** Who is running: follows `await`s and timer callbacks. */
const context = new AsyncLocalStorage<{ instanceId: string; sink: DeclarationSink | null }>();
/** Prototype-scope declarations of the loaded module. */
let classManifest: Manifest = emptyManifest();
/** Sink while the module body is being evaluated. */
let loading: DeclarationSink | null = null;

setSinkProvider(() => context.getStore()?.sink ?? loading);
// scripts may name Fragment without importing it
Object.assign(globalThis, declarationGlobals, { Fragment });

/** The full interface of one instance: shared + its own declarations. */
function manifestOf(inst: Instance): Manifest {
  return {
    declarations: [...classManifest.declarations, ...inst.manifest.declarations],
    refreshMs: inst.manifest.refreshMs ?? classManifest.refreshMs,
    construction: classManifest.construction,
    ...(classManifest.snapshot ? { snapshot: true } : {}),
    ...(classManifest.volatile ? { volatile: true } : {}),
  };
}

/** Make a declared default visible in the hook args that lack a value. */
function applyDefault(args: Record<string, unknown>, decl: Declaration): void {
  const into = (field: string, value: unknown) => {
    const map = args[field] as Record<string, unknown>;
    if (map[decl.key] === undefined) map[decl.key] = value;
  };
  if (decl.type === "property") into("properties", decl.default);
  else if (decl.type === "hotspot") {
    const size = (args.properties ?? {}) as Record<string, unknown>;
    const at: [number, number] = [
      decl.position[0] + decl.anchor[0] * (Number(size.width) || 0),
      decl.position[1] + decl.anchor[1] * (Number(size.height) || 0),
    ];
    into("hotspots", { reference: at, current: at, operation: decl.operation });
  } else into(decl.direction === "input" ? "inputs" : "outputs", decl.default);
}

/** Drop every timer an instance started. */
function clearTimers(inst: Instance): void {
  for (const t of inst.timers) {
    clearTimeout(t as ReturnType<typeof setTimeout>);
    clearInterval(t as ReturnType<typeof setInterval>);
  }
  inst.timers.clear();
}

function targetOf(inst: Instance, hook: HookName): ((args: Record<string, unknown>) => unknown) | null {
  if (loaded!.ctor) {
    const fn = inst.target[hook];
    if (typeof fn === "function") return (fn as (a: Record<string, unknown>) => unknown).bind(inst.target);
    const ctor = loaded!.ctor as unknown as Record<string, unknown>;
    const statik = ctor[hook];
    if (typeof statik === "function") {
      return (statik as (a: Record<string, unknown>) => unknown).bind(loaded!.ctor);
    }
    return null; // hook not implemented — a legal no-op
  }
  const fn = loaded!.fns[hook];
  return fn ?? null;
}

function makeArgs(hook: HookInbound, inst: Instance): Record<string, unknown> {
  const args: Record<string, unknown> = {
    // Draw surface builders — RETURN values, D-010.
    canvas,
    graph,
    // Capability bridges (Rust-side in production).
    http,
    db,
    ai,
    mail,
    fs,
    table,
    json,
    calendar,
    memory,
    report,
    xml,
    // Document model access (DESIGN.md §5.2, D-018) — async, host-bridged.
    model,
    // Self-scheduled refresh (D-006): callable from timers/handlers.
    refresh: () => {
      self.postMessage({ kind: "refresh", instanceId: hook.instanceId });
    },
    // Hook payload (v1 parity).
    width: hook.width,
    height: hook.height,
    data: hook.data,
    init: hook.init,
    self: hook.self,
    // Dispatch identity (M16/D-025, §2.12): the InstanceId (string) for a
    // prototype instance dispatch, the entity id for plain scripted entities.
    id: hook.instanceId,
    // Object prototypes & hotspots (DESIGN.md §5.4, D-019/D-025, §2.12):
    // identity, resolved properties (instance values over prototype
    // defaults) and resolved hotspot positions (reference + current +
    // operation, instance-resolved). All three are null for plain
    // (non-prototype) instances.
    prototype: hook.prototype ?? null,
    // Always objects: `onCreate` declarations fill them in while the hook
    // runs, so a destructured reference must already be the live map (§2.13).
    properties: { ...(hook.properties ?? {}) },
    hotspots: { ...(hook.hotspots ?? {}) },
    // a linked stream reads as its newest packet; `receive` yields them all
    inputs: Object.fromEntries(Object.entries(hook.inputs ?? {}).map(([k, v]) => [k, latest(v)])),
    outputs: Object.assign(inst.outputs, hook.outputs ?? {}),
    // Streams (D-036): send a packet; take the packets not yet received.
    emit: (key: string, value: unknown) => {
      inst.outputs[key] = emit(inst.outputs[key], inst.epoch, value);
    },
    receive: (key: string) => {
      let cursor = inst.cursors.get(key);
      if (!cursor) inst.cursors.set(key, (cursor = {}));
      return receive(cursor, (hook.inputs ?? {})[key]);
    },
  };
  for (const decl of manifestOf(inst).declarations) applyDefault(args, decl);
  return args;
}

async function dispatchHook(hook: HookInbound): Promise<void> {
  const inst = instances.get(hook.instanceId);
  if (!inst) {
    self.postMessage({ kind: "hook_result", seq: hook.seq, ok: false, error: `unknown instance ${hook.instanceId}` });
    return;
  }
  currentInstanceId = hook.instanceId;
  const creating = hook.hook === "onCreate";
  if (creating) inst.manifest = emptyManifest();
  /** Interface + outputs, reported with every successful result. */
  const report = () => ({
    ...(creating ? { manifest: manifestOf(inst) } : {}),
    outputs: inst.outputs,
  });
  try {
    const fn = targetOf(inst, hook.hook);
    if (!fn) {
      // Hook not implemented: a legal no-op (e.g. onTimer absent).
      self.postMessage({ kind: "hook_result", seq: hook.seq, instanceId: hook.instanceId, hook: hook.hook, ok: true, draw: null, ui: null, ...report() });
      return;
    }
    const args = makeArgs(hook, inst);
    if (hook.hook === "onUiChanged") {
      args.ui = hook.ui ?? null;
    }
    if (hook.changed !== undefined && hook.changed !== null) {
      // args.changed (DESIGN §5.1 + §5.3): onUiChanged gets { key, value };
      // property/hotspot re-dispatches (§2.12) get { property | hotspot: key }
      // on whichever hook the backend targeted (onUpdate in practice).
      args.changed = hook.changed;
    }
    const sink: DeclarationSink | null = creating
      ? {
          scope: "instance",
          manifest: inst.manifest,
          shared: classManifest,
          onDeclare: (decl) => applyDefault(args, decl),
        }
      : null;
    const raw = await context.run({ instanceId: hook.instanceId, sink }, async () => fn(args));
    const { draw, ui } = normalizeHookResult(raw);
    self.postMessage({ kind: "hook_result", seq: hook.seq, instanceId: hook.instanceId, hook: hook.hook, ok: true, draw, ui, ...report() });
  } catch (e) {
    self.postMessage({
      kind: "hook_result",
      seq: hook.seq,
      instanceId: hook.instanceId,
      hook: hook.hook,
      ok: false,
      error: e instanceof Error ? `${e.message}\n${e.stack ?? ""}`.slice(0, 2000) : String(e),
      location: locate(e, scriptFile),
    });
  }
}

// ---------------------------------------------------------------------------
// Message pump
// ---------------------------------------------------------------------------

export function handleWorkerMessage(msg: Inbound): void {
  switch (msg.kind) {
    case "init":
      loadSource(msg.classKey, msg.source, msg.workDir)
        .then((cls) => {
          loaded = cls;
          self.postMessage({ kind: "loaded", placement: cls.placement });
        })
        .catch((e) => {
          const first = (e as { errors?: { message?: string }[] })?.errors?.[0]?.message;
          const error = first ?? String(e instanceof Error ? e.message : e);
          self.postMessage({ kind: "load_error", error, location: locate(e, scriptFile) });
        });
      break;
    case "hook": {
      // Lazily materialize the instance on first dispatch (body semantics:
      // the class is instantiated per entity; constructors take no args —
      // configuration arrives via hook args).
      if (!instances.has(msg.instanceId) && loaded) {
        instances.set(msg.instanceId, {
          id: msg.instanceId,
          target: loaded.ctor ? new (loaded.ctor as new () => Record<string, unknown>)() : {},
          manifest: emptyManifest(),
          outputs: {},
          timers: new Set(),
          epoch: Math.random().toString(36).slice(2, 10),
          cursors: new Map(),
        });
      }
      void dispatchHook(msg);
      break;
    }
    case "host_call_result":
      resolveHostCall(msg.id, msg.ok, msg.result, msg.error);
      break;
    case "stop_instance": {
      const inst = instances.get(msg.instanceId);
      if (inst) clearTimers(inst);
      instances.delete(msg.instanceId);
      break;
    }
  }
}

/** Record each timer against the instance that created it. */
function trackTimers(): void {
  const g = globalThis as unknown as Record<string, (...a: unknown[]) => unknown>;
  for (const name of ["setTimeout", "setInterval"] as const) {
    const native = g[name]!.bind(globalThis);
    g[name] = (...a: unknown[]) => {
      const handle = native(...a);
      const owner = context.getStore()?.instanceId;
      if (owner) instances.get(owner)?.timers.add(handle);
      return handle;
    };
  }
}

// Best-effort attribution of host calls to the instance currently dispatching
// (timer callbacks outside a hook dispatch keep the last value).
let currentInstanceId: string | null = null;

if (typeof self !== "undefined" && typeof (self as { onmessage?: unknown }).onmessage !== "function") {
  // Bare `refresh()` global for script authors (D-006): a timer callback or
  // handler calls refresh() to request an onUpdate pass; the host re-dispatches
  // with the latest args. Same as args.refresh, callable without the hook args.
  (globalThis as { refresh?: () => void }).refresh = () => {
    self.postMessage({ kind: "refresh", instanceId: context.getStore()?.instanceId ?? currentInstanceId });
  };
  trackTimers();
  // Network access goes through the backend (capability-gated, D-029).
  (globalThis as { fetch?: unknown }).fetch = http.fetch;
  (globalThis as { xml?: unknown }).xml = xml;
  initBridge((m) => {
    if (m && typeof m === "object" && (m as { kind?: string }).kind === "host_call") {
      self.postMessage({ ...(m as Record<string, unknown>), instanceId: currentInstanceId });
    } else {
      self.postMessage(m);
    }
  });
  self.onmessage = (ev: MessageEvent<Inbound>) => handleWorkerMessage(ev.data);
  self.postMessage({ kind: "ready" });
}

// Exports for direct (in-process) test driving.
export { http, db, fs, xml, model };
export type { UiNode, UiPlacement };
