//! Host entry — the Bun sidecar process (D-005).
//!
//! One host process per open document. Reads JSON lines from stdin (backend →
//! host), dispatches to per-script-class Bun Workers, writes replies to stdout
//! (host → backend). The exact contract is `PROTOCOL.md` / `protocol.ts`.
//!
//! Responsibilities:
//!  - worker lifecycle: one Worker per script class (deduplicated by class
//!    key); source changes replace the worker;
//!  - hook dispatch + **per-tick interrupt budget**: a watchdog terminates a
//!    worker whose dispatched hook does not complete within the budget —
//!    `worker.terminate()` is host-side, so even a synchronous `while(true)`
//!    in user code is killed (the v1 interrupt-handler idea, D-005);
//!  - D-010 change detection: returned draw/UI frames are structurally diffed
//!    (diff.ts); identical frames are never emitted;
//!  - capability bridging: worker `host_call`s are forwarded to the backend
//!    and results routed back;
//!  - model re-entrancy guard (DESIGN.md §5.2, D-018): `document_changed`
//!    events re-dispatch `onUpdate` unless they are same-tick self-echoes;
//!    cross-worker cascades are capped at depth 3 (suppressed + reported);
//!  - failure isolation: script errors and worker crashes become `error`
//!    messages (per-entity badges); the host process survives.

import { diffFrame } from "./diff.ts";
import type { Manifest } from "./declare.ts";
import { pathToFileURL } from "node:url";
import { dirname } from "node:path";
import {
  parseMessage,
  serializeMessage,
  normalizeHookResult,
  type BackendMessage,
  type DrawCmd,
  type ErrorMessage,
  type HostMessage,
  type UiNode,
  type UiPlacement,
} from "./protocol.ts";
import type { UiEventMsg, RunScriptMsg, DocumentChangedMsg } from "./protocol.ts";
import type {
  ChangedTrigger,
  HotspotsMap,
  PropertiesMap,
  PrototypeInfo,
} from "./protocol.ts";

const DEFAULT_BUDGET_MS = 1000;

/**
 * Cascade depth cap (DESIGN.md §5.2, binding): cross-worker cascades driven
 * by `model.*` mutations are allowed, but a chain of onUpdate → model
 * mutation → onUpdate … stops at depth 3 — the host reports the suppressed
 * re-dispatch to the entity error badge instead of dispatching it (prevents
 * script ping-pong).
 */
const MAX_CASCADE_DEPTH = 3;

/** Per-instance (per-entity) state tracked by the host. */
interface ScriptInstance {
  scriptId: string;
  classKey: string;
  /** Latest hook payload, reused for refresh/timer dispatches. */
  width: number;
  height: number;
  data: unknown;
  init: unknown;
  self: unknown;
  /** Latest UI state reported by the backend (args.ui for onUiChanged). */
  ui: unknown;
  /** Prototype identity (`args.prototype`, DESIGN §5.3; null = non-prototype). */
  prototype: PrototypeInfo | null;
  /** Resolved property values (`args.properties`, §2.12). */
  properties: PropertiesMap | null;
  /** Resolved hotspot positions (`args.hotspots`, §2.12). */
  hotspots: HotspotsMap | null;
  /** Input / output slot values (§2.13). */
  inputs: Record<string, unknown> | null;
  outputs: Record<string, unknown> | null;
  /** Serialized last-sent outputs and manifest (change detection). */
  sentOutputs: string;
  sentManifest: string;
  /** `$REFRESH` interval driving periodic `onUpdate`, if declared. */
  refreshTimer: ReturnType<typeof setInterval> | null;
  refreshMs: number | null;
  /** Dispatches not yet answered (a slow tick is not piled upon). */
  running: number;
  snapshot?: boolean;
  /** The one update waiting for the current run to finish (#109). */
  queued?: { extra: Record<string, unknown>; depth: number };
  /** Last emitted frames (prev side of the diff); undefined = none yet. */
  prevDraw?: DrawCmd[] | null;
  prevUi?: UiNode | null;
  drawRevision: number;
  uiRevision: number;
  placement: UiPlacement;
  failed: boolean;
  /** onUiInit fires once, after the first successful onCreate (panel mount). */
  uiInitSent: boolean;
  /**
   * Tick (dispatch seq) currently or most recently dispatched for this
   * instance — echoed on outgoing `host_call`s so the backend can tag
   * `document_changed` origins (DESIGN.md §5.2 re-entrancy guard).
   */
  currentTick: number;
}

interface WorkerHandle {
  worker: Worker;
  classKey: string;
  sourceHash: string | null;
  placement: UiPlacement;
  /** seq → dispatch in flight with its watchdog timer. */
  pending: Map<number, PendingTick>;
  /** Host calls awaiting the backend; the watchdog is suspended meanwhile. */
  waiting: number;
  /** true once the worker's module finished loading (hook queue flushes then). */
  ready: boolean;
  /** Hook messages queued before the worker finished loading its module. */
  queue: Record<string, unknown>[];
  loadError: string | null;
  terminating: boolean;
}

/** `at line:column` of a worker's error report, if it located one. */
function where(data: Record<string, unknown>): string | undefined {
  const at = data.location as { line: number; column: number } | undefined;
  return at ? `at ${at.line}:${at.column}` : undefined;
}

interface PendingTick {
  timer: ReturnType<typeof setTimeout> | null;
  instanceId: string;
  hook: string;
}

export interface HostOptions {
  /** Outbound sink (defaults to stdout lines when run as a process). */
  send?: (msg: HostMessage) => void;
  /** Per-tick interrupt budget in ms (env: FC_BUDGET_MS). */
  budgetMs?: number;
  /** Worker bootstrap module (overridable for tests). */
  workerUrl?: string | URL;
  /** Directory for hot-loaded script modules (default: ../.work). */
  workDir?: string;
  /** Called after a `shutdown` message finished cleanup (process entry exits). */
  onShutdown?: () => void;
}

let seqCounter = 0;
let callCounter = 0;

export class ScriptHost {
  private send: (msg: HostMessage) => void;
  private readonly budgetMs: number;
  private readonly workerUrl: string | URL;
  private readonly workDir: string;
  private readonly workers = new Map<string, WorkerHandle>();
  private readonly instances = new Map<string, ScriptInstance>();
  /** Scripts whose last run failed. */
  private readonly failed = new Set<string>();
  private readonly callWaiters = new Map<string, (reply: { ok: boolean; result?: unknown; error?: string }) => void>();
  /**
   * Dispatch seq → cascade depth of that dispatch (DESIGN.md §5.2): when a
   * `document_changed` names an origin tick, the re-dispatches it triggers
   * run at `tickDepth(origin.tick) + 1`. Entries are bounded (see
   * `rememberTickDepth`); external changes have no entry (depth 0).
   */
  private readonly tickDepth = new Map<number, number>();
  private readonly lastSource = new Map<string, string>();
  private readonly onShutdown?: () => void;
  private stopped = false;

  constructor(opts: HostOptions = {}) {
    this.send = opts.send ?? defaultSend;
    this.onShutdown = opts.onShutdown;
    this.budgetMs = opts.budgetMs ?? numEnv("FC_BUDGET_MS") ?? DEFAULT_BUDGET_MS;
    // Compiled sidecar (bun build --compile): `import.meta.url` points into
    // Bun's virtual FS ($bunfs) and Workers cannot be spawned from there —
    // resolve the worker bootstrap + hot-load dir relative to the executable
    // instead. The build script ships src/ + node_modules/ next to the binary.
    const isCompiled = import.meta.url.includes("/$bunfs/");
    const exeDir = `${pathToFileURL(dirname(process.execPath)).href}/`;
    this.workerUrl =
      opts.workerUrl ?? (isCompiled ? new URL("src/worker.ts", exeDir) : new URL("./worker.ts", import.meta.url));
    // Canonical path — a literal "/src/../.work" breaks Bun's dynamic import()
    // in workers under concurrency (resolver bug, verified on Bun 1.4.5);
    // new URL() normalizes the ".." away.
    this.workDir =
      opts.workDir ??
      (isCompiled
        ? decodeURIComponent(new URL(".work", exeDir).pathname).replace(/\/$/, "")
        : new URL("../.work", import.meta.url).pathname.replace(/\/$/, ""));
  }

  // -- inbound (backend → host) --------------------------------------------

  /** Handle one parsed backend message. Never throws to the caller. */
  handleMessage(msg: BackendMessage): void {
    try {
      switch (msg.type) {
        case "run_script":
          this.onRunScript(msg);
          break;
        case "ui_event":
          this.onUiEvent(msg);
          break;
        case "timer_fire":
          this.onTimerFire(msg.scriptId, msg.timerId);
          break;
        case "host_call_result": {
          const waiter = this.callWaiters.get(msg.id);
          if (waiter) {
            this.callWaiters.delete(msg.id);
            waiter({ ok: msg.ok, result: msg.result, error: msg.error });
          }
          break;
        }
        case "stop_script":
          this.onStopScript(msg.scriptId);
          break;
        case "document_changed":
          this.onDocumentChanged(msg);
          break;
        case "shutdown":
          void this.shutdown().then(() => this.onShutdown?.());
          break;
      }
    } catch (e) {
      this.error({ kind: "host", message: `host internal error: ${(e as Error).message}` });
    }
  }

  /** Convenience: parse + handle one raw JSON line. */
  handleLine(line: string): void {
    let msg: BackendMessage;
    try {
      msg = parseMessage(line);
    } catch (e) {
      this.error({ kind: "protocol", message: (e as Error).message });
      return;
    }
    this.handleMessage(msg);
  }

  // -- run_script ------------------------------------------------------------

  private onRunScript(msg: RunScriptMsg): void {
    if (msg.source !== undefined) {
      // Remember the class source so a crashed worker can be respawned by a
      // source-less re-dispatch (crash recovery, TASKS 6.9).
      this.lastSource.set(msg.classKey, msg.source);
    }
    const sourceHash = msg.source !== undefined ? String(Bun.hash(msg.source)) : null;
    if (this.instances.get(msg.scriptId)?.classKey !== msg.classKey && this.instances.has(msg.scriptId)) {
      // Re-addressed to a different class: treat as instance replacement.
      this.dropInstance(this.instances.get(msg.scriptId)!, "replaced");
    }

    const handle = this.ensureWorker(msg.classKey, msg.source ?? undefined, sourceHash);
    if (handle === null) return; // load error already reported

    // Re-read: ensureWorker may have replaced the worker (source change or
    // crash recovery), which drops this class's instances — those instances
    // then remount with a fresh onCreate below.
    let inst = this.instances.get(msg.scriptId);

    if (!inst) {
      inst = {
        scriptId: msg.scriptId,
        classKey: msg.classKey,
        width: msg.width,
        height: msg.height,
        data: msg.data,
        init: msg.init,
        self: msg.self,
        ui: null,
        prototype: msg.prototype ?? null,
        properties: msg.properties ?? null,
        hotspots: msg.hotspots ?? null,
        inputs: msg.inputs ?? null,
        outputs: msg.outputs ?? null,
        sentOutputs: "{}",
        sentManifest: "",
        refreshTimer: null,
        refreshMs: null,
        running: 0,
        drawRevision: 0,
        uiRevision: 0,
        placement: handle.placement,
        failed: false,
        uiInitSent: false,
        currentTick: 0,
      };
      this.instances.set(msg.scriptId, inst);
      // First placement → onCreate (never carries a change trigger).
      this.dispatch(handle, inst, "onCreate");
    } else {
      // Repeat run_script for a known instance = data/geometry refresh, or a
      // property/hotspot update (§2.12): when the backend sets `changed`, it
      // is forwarded so onUpdate can react selectively (args.changed).
      inst.width = msg.width;
      inst.height = msg.height;
      inst.data = msg.data;
      inst.init = msg.init;
      inst.self = msg.self;
      inst.prototype = msg.prototype ?? inst.prototype;
      inst.properties = msg.properties ?? inst.properties;
      inst.hotspots = msg.hotspots ?? inst.hotspots;
      inst.inputs = msg.inputs ?? inst.inputs;
      inst.outputs = msg.outputs ?? inst.outputs;
      if (inst.failed) inst.failed = false;
      const extra: Record<string, unknown> = {};
      if (msg.changed !== undefined && msg.changed !== null) extra.changed = msg.changed;
      this.dispatch(handle, inst, "onUpdate", extra);
    }
  }

  // -- ui_event / timer_fire / stop ------------------------------------------

  private onUiEvent(msg: UiEventMsg): void {
    const inst = this.instances.get(msg.scriptId);
    if (!inst) {
      this.error({ scriptId: msg.scriptId, kind: "script", message: `ui_event for unknown script ${msg.scriptId}` });
      return;
    }
    inst.ui = msg.ui ?? null;
    const handle = this.workers.get(inst.classKey);
    if (!handle) return;
    this.dispatch(handle, inst, "onUiChanged", { changed: { key: msg.key, value: msg.value } });
  }

  private onTimerFire(scriptId: string, _timerId: string): void {
    const inst = this.instances.get(scriptId);
    const handle = inst && this.workers.get(inst.classKey);
    if (!inst || !handle) return;
    // Script-driven timers are native; host-driven ticks prefer onTimer
    // (PROTOCOL.md §6), falling back to the regular update hook.
    const hook = this.workerHasHook(handle, "onTimer") ? "onTimer" : "onUpdate";
    this.dispatch(handle, inst, hook);
  }

  /**
   * `document_changed` (DESIGN.md §5.2 re-entrancy guard, host-side): the
   * backend tags every document mutation with its change origin and the host
   * re-dispatches `onUpdate` to live instances, EXCEPT:
   *
   *  1. **Same-tick self-suppression** — the instance whose own `model.*`
   *     mutation (during its current tick) produced the change gets no echo;
   *  2. **Cascade depth cap** — a re-dispatch runs at
   *     `depth(origin.tick) + 1`; past {@link MAX_CASCADE_DEPTH} (3) the
   *     host stops the cascade and reports it to the entity error badge.
   *
   * External (non-script) changes carry no known origin tick → depth 0, so
   * every live instance is re-dispatched at cascade depth 1.
   */
  private onDocumentChanged(msg: DocumentChangedMsg): void {
    const { worker, tick } = msg.origin;
    const originDepth = this.tickDepth.get(tick) ?? 0;
    for (const inst of [...this.instances.values()]) {
      // already re-run by the backend for this very change
      if (msg.skip?.includes(inst.scriptId)) continue;
      // (1) same-tick self-echo: this instance caused the change itself.
      if (worker === inst.scriptId && tick === inst.currentTick) continue;
      // (2) cascade depth: stop the chain, report to the entity badge.
      const depth = originDepth + 1;
      if (depth > MAX_CASCADE_DEPTH) {
        this.error({
          scriptId: inst.scriptId,
          kind: "script",
          message:
            `model cascade depth exceeded (${MAX_CASCADE_DEPTH}) — onUpdate re-dispatch ` +
            `suppressed (script ping-pong guard, DESIGN.md §5.2)`,
        });
        continue;
      }
      const handle = this.workers.get(inst.classKey);
      if (handle) this.dispatch(handle, inst, "onUpdate", {}, depth);
    }
  }

  private workerHasHook(handle: WorkerHandle, _hook: string): boolean {
    // The worker resolves onTimer → onUpdate fallback itself; presence is
    // decided there (loaded class introspection). Host always delegates.
    return true;
  }

  private onStopScript(scriptId: string): void {
    const inst = this.instances.get(scriptId);
    if (!inst) return;
    const handle = this.workers.get(inst.classKey);
    if (handle?.ready) {
      this.workerSend(handle, { kind: "stop_instance", instanceId: scriptId });
    }
    this.forgetInstance(scriptId);
    // Terminate-on-empty (D-017b): a class with no placed instances holds no
    // state worth keeping — the worker is terminated and re-booted from the
    // source cache on re-placement.
    this.terminateIfEmpty(inst.classKey);
  }

  // -- workers ----------------------------------------------------------------

  private ensureWorker(classKey: string, source: string | undefined, sourceHash: string | null): WorkerHandle | null {
    const existing = this.workers.get(classKey);
    if (existing) {
      if (existing.loadError) {
        this.removeWorker(classKey);
      } else if (sourceHash !== null && existing.sourceHash !== sourceHash) {
        // Source changed: replace the worker wholesale (removeWorker drops the
        // class's instances; they remount with onCreate after the respawn).
        this.removeWorker(classKey);
      } else {
        return existing;
      }
    }
    // Crash recovery: fall back to the class's last known source.
    return this.spawnWorker(classKey, source ?? this.lastSource.get(classKey), sourceHash);
  }

  private spawnWorker(classKey: string, source: string | undefined, sourceHash: string | null): WorkerHandle | null {
    if (this.stopped) return null;
    if (source === undefined) {
      this.error({
        kind: "script",
        message: `run_script for class ${classKey} has no source and no live worker`,
      });
      return null;
    }
    const worker = new Worker(this.workerUrl, { name: classKey });
    const handle: WorkerHandle = {
      worker,
      classKey,
      sourceHash,
      placement: "inspector",
      pending: new Map(),
      waiting: 0,
      ready: false,
      queue: [],
      loadError: null,
      terminating: false,
    };
    this.workers.set(classKey, handle);

    worker.addEventListener("message", (ev: MessageEvent) => {
      this.onWorkerMessage(handle, ev.data as Record<string, unknown>);
    });
    worker.addEventListener("error", (ev: ErrorEvent) => {
      if (handle.terminating) return;
      this.error({
        kind: "worker_crash",
        message: `worker ${classKey} crashed: ${ev.message}`,
      });
      handle.loadError = ev.message;
      this.removeWorker(classKey);
    });
    worker.addEventListener("exit", () => {
      if (!this.stopped && !handle.terminating && this.workers.get(classKey) === handle) {
        this.error({ kind: "worker_crash", message: `worker ${classKey} exited unexpectedly` });
        this.removeWorker(classKey);
      }
    });

    // Post init directly (NOT via workerSend): the hook queue only flushes on
    // "loaded", which is produced by processing init — sending init through
    // the queue would deadlock the worker.
    handle.worker.postMessage({ kind: "init", classKey, source, workDir: this.workDir });
    return handle;
  }

  private onWorkerMessage(handle: WorkerHandle, data: Record<string, unknown>): void {
    switch (data.kind) {
      case "ready":
        // Worker boot only; hooks stay queued until the module is `loaded`.
        break;
      case "loaded": {
        handle.ready = true;
        handle.placement = ((data.placement as UiPlacement) ?? "inspector") as UiPlacement;
        for (const [, inst] of this.instances) {
          if (inst.classKey === handle.classKey) inst.placement = handle.placement;
        }
        const queue = handle.queue;
        handle.queue = [];
        for (const m of queue) handle.worker.postMessage(m);
        break;
      }
      case "load_error":
        handle.loadError = String(data.error ?? "unknown load error");
        {
          const message = `failed to load script class ${handle.classKey}: ${handle.loadError}`;
          const affected = [...this.instances.values()].filter((i) => i.classKey === handle.classKey);
          if (affected.length === 0) this.error({ kind: "script", message });
          for (const i of affected) {
            this.failed.add(i.scriptId);
            this.error({ scriptId: i.scriptId, kind: "script", message, detail: where(data) });
          }
        }
        this.removeWorker(handle.classKey);
        break;
      case "hook_result":
        this.finishTick(handle, Number(data.seq));
        if (data.ok === true) {
          const id = String((data as { instanceId?: string }).instanceId ?? "");
          this.applyInterface(
            id,
            (data.manifest ?? null) as Manifest | null,
            (data.outputs ?? null) as Record<string, unknown> | null,
          );
          this.applyHookResult(handle, {
            instanceId: String((data as { instanceId?: string }).instanceId ?? ""),
            hook: (data.hook as string) ?? "onUpdate",
            draw: (data.draw ?? null) as DrawCmd[] | null,
            ui: (data.ui ?? null) as UiNode | null,
          });
        } else {
          const scriptId = this.instances.get(String(data.instanceId))?.scriptId;
          if (scriptId !== undefined) this.failed.add(scriptId);
          this.error({
            scriptId,
            kind: "script",
            message: String(data.error ?? "script hook failed"),
            detail: where(data),
          });
        }
        this.runQueued(handle, String((data as { instanceId?: string }).instanceId ?? ""));
        break;
      case "refresh": {
        const inst = this.instances.get(String(data.instanceId));
        if (inst) {
          const h = this.workers.get(inst.classKey);
          if (h) this.dispatch(h, inst, "onUpdate");
        }
        break;
      }
      case "host_call": {
        const id = String(data.id);
        this.suspendWatchdogs(handle);
        this.callWaiters.set(id, (reply) => {
          this.resumeWatchdogs(handle);
          handle.worker.postMessage({
            kind: "host_call_result",
            id,
            ok: reply.ok,
            result: reply.result,
            error: reply.error,
          });
        });
        // Tick attribution (DESIGN.md §5.2): the dispatch seq of the hook
        // whose run made this call, echoed back on document_changed so the
        // host can suppress same-tick self-echoes. 0 = outside a dispatch.
        const originInst = data.instanceId != null ? this.instances.get(String(data.instanceId)) : undefined;
        this.send({
          type: "host_call",
          id,
          // Instance attribution is best-effort (the worker tags host calls
          // made during one of its hook dispatches; classKey otherwise).
          scriptId: (data.instanceId as string | null) ?? handle.classKey,
          capability: data.capability as "http" | "db" | "fs" | "model",
          method: String(data.method),
          params: (data.params ?? {}) as Record<string, unknown>,
          tick: originInst?.currentTick ?? 0,
        });
        break;
      }
    }
  }

  // -- declarations, outputs, periodic refresh (§2.13) --------------------------

  private applyInterface(
    instanceId: string,
    manifest: Manifest | null,
    outputs: Record<string, unknown> | null,
  ): void {
    const inst = this.instances.get(instanceId);
    if (!inst) return;
    if (manifest) {
      const wire = JSON.stringify(manifest);
      // A script that declares nothing stays silent unless it used to declare.
      const empty =
        manifest.declarations.length === 0 && !manifest.refreshMs && !manifest.construction && !manifest.snapshot;
      inst.snapshot = !!manifest.snapshot;
      if (wire !== inst.sentManifest && !(empty && inst.sentManifest === "")) {
        inst.sentManifest = wire;
        this.send({ type: "declarations", scriptId: instanceId, ...manifest });
      }
      this.setRefresh(inst, inst.snapshot ? null : manifest.refreshMs);
    }
    if (outputs) {
      const wire = JSON.stringify(outputs);
      if (wire !== inst.sentOutputs) {
        inst.sentOutputs = wire;
        inst.outputs = JSON.parse(wire) as Record<string, unknown>;
        this.send({ type: "outputs", scriptId: instanceId, values: inst.outputs });
      }
    }
  }

  private setRefresh(inst: ScriptInstance, ms: number | null): void {
    if (inst.refreshMs === ms) return;
    if (inst.refreshTimer !== null) clearInterval(inst.refreshTimer);
    inst.refreshMs = ms;
    inst.refreshTimer =
      ms === null
        ? null
        : setInterval(() => {
            const handle = this.workers.get(inst.classKey);
            if (handle && inst.running === 0 && !this.stopped) this.dispatch(handle, inst, "onUpdate");
          }, ms);
  }

  /** Remove an instance and everything scheduled for it. */
  private forgetInstance(id: string): void {
    const inst = this.instances.get(id);
    if (inst) this.setRefresh(inst, null);
    this.instances.delete(id);
  }

  // -- D-010 diff + emission ---------------------------------------------------

  private applyHookResult(
    handle: WorkerHandle,
    result: { instanceId: string; hook: string; draw: DrawCmd[] | null; ui: UiNode | null },
  ): void {
    const inst = this.instances.get(result.instanceId);
    if (!inst) return; // instance was stopped while the hook ran
    const out: HostMessage[] = [];
    // after a failure the next result is sent even if unchanged: it is what
    // tells the backend the error is over
    const recovered = this.failed.delete(inst.scriptId);
    const draw = result.draw ?? (recovered ? (inst.prevDraw ?? null) : null);
    if (draw !== null) {
      const verdict = diffFrame<DrawCmd[]>(inst.prevDraw ?? undefined, draw);
      inst.prevDraw = verdict.next;
      if (verdict.emit || recovered) {
        inst.drawRevision += 1;
        out.push({
          type: "draw_list_frame",
          scriptId: inst.scriptId,
          revision: inst.drawRevision,
          frame: verdict.next,
          changed: verdict.changed,
          ...(recovered ? { recovered } : {}),
        });
      }
    }
    if (result.ui !== null) {
      const verdict = diffFrame(inst.prevUi, result.ui);
      inst.prevUi = verdict.next;
      if (verdict.emit) {
        inst.uiRevision += 1;
        out.push({
          type: "ui_frame",
          scriptId: inst.scriptId,
          revision: inst.uiRevision,
          ui: verdict.next,
          placement: inst.placement,
          changed: verdict.changed,
        });
      }
    }
    for (const m of out) this.send(m);

    // Component-UI mount (DESIGN.md §5.1): onUiInit fires exactly once, after
    // the first successful onCreate — the panel mounts with the entity. The
    // backend mounts the panel when the first ui_frame for the script arrives.
    if (result.hook === "onCreate" && !inst.uiInitSent) {
      inst.uiInitSent = true;
      this.dispatch(handle, inst, "onUiInit");
    }
  }

  // -- dispatch + watchdog -------------------------------------------------------

  private dispatch(
    handle: WorkerHandle,
    inst: ScriptInstance,
    hook: "onCreate" | "onUpdate" | "onUiInit" | "onUiChanged" | "onTimer",
    extra: Record<string, unknown> = {},
    /** Cascade depth of this dispatch (0 = not caused by a document change). */
    depth = 0,
  ): void {
    if (this.stopped) return;
    // One run at a time per object, so that a slow answer cannot arrive after
    // a newer one. Updates arriving meanwhile become a single further run,
    // which reads the latest values.
    // a snapshot has had its one run
    if (hook === "onUpdate" && inst.snapshot) return;
    if (hook === "onUpdate" && inst.running > 0) {
      inst.queued = { extra, depth: Math.max(depth, inst.queued?.depth ?? 0) };
      return;
    }
    const seq = ++seqCounter;
    // Re-entrancy bookkeeping (DESIGN.md §5.2): remember this tick's depth
    // for document_changed origin resolution, and stamp the instance so its
    // own model.* calls carry the tick (self-echo suppression).
    this.rememberTickDepth(seq, depth);
    inst.currentTick = seq;
    const message = {
      kind: "hook",
      seq,
      instanceId: inst.scriptId,
      hook,
      width: inst.width,
      height: inst.height,
      data: inst.data,
      init: inst.init,
      self: inst.self,
      // Prototype/hotspot hook args (DESIGN §5.3, §2.12) — latest state.
      prototype: inst.prototype,
      properties: inst.properties,
      hotspots: inst.hotspots,
      inputs: inst.inputs,
      outputs: inst.outputs,
      ...extra,
    };
    inst.running += 1;
    const tick: PendingTick = { timer: null, instanceId: inst.scriptId, hook };
    handle.pending.set(seq, tick);
    if (handle.waiting === 0) this.arm(handle, tick);
    this.workerSend(handle, message);
  }

  /** Runaway-loop kill: terminate() works even mid-synchronous-loop. */
  private arm(handle: WorkerHandle, tick: PendingTick): void {
    tick.timer = setTimeout(() => {
      this.error({
        scriptId: tick.instanceId,
        kind: "timeout",
        message: `script ${tick.instanceId} exceeded the ${this.budgetMs}ms per-tick budget in ${tick.hook}; worker terminated`,
      });
      this.removeWorker(handle.classKey);
    }, this.budgetMs);
  }

  /** Waiting for the backend (a slow query, a request) is not the script's fault. */
  private suspendWatchdogs(handle: WorkerHandle): void {
    handle.waiting += 1;
    for (const tick of handle.pending.values()) {
      if (tick.timer !== null) clearTimeout(tick.timer);
      tick.timer = null;
    }
  }

  private resumeWatchdogs(handle: WorkerHandle): void {
    handle.waiting = Math.max(0, handle.waiting - 1);
    if (handle.waiting > 0 || handle.terminating) return;
    for (const tick of handle.pending.values()) this.arm(handle, tick);
  }

  private runQueued(handle: WorkerHandle, id: string): void {
    const inst = this.instances.get(id);
    if (!inst?.queued || inst.running > 0 || this.workers.get(inst.classKey) !== handle) return;
    const { extra, depth } = inst.queued;
    inst.queued = undefined;
    this.dispatch(handle, inst, "onUpdate", extra, depth);
  }

  private finishTick(handle: WorkerHandle, seq: number): void {
    const tick = handle.pending.get(seq);
    if (!tick) return;
    if (tick.timer !== null) clearTimeout(tick.timer);
    handle.pending.delete(seq);
    const inst = this.instances.get(tick.instanceId);
    if (inst && inst.running > 0) inst.running -= 1;
  }

  /**
   * Record a dispatch tick's cascade depth for later `document_changed`
   * origin resolution. Entries are kept after the dispatch completes (the
   * change event may arrive while the origin hook is still awaiting a host
   * call — or after it returned); the map is pruned by insertion order to
   * stay bounded.
   */
  private rememberTickDepth(seq: number, depth: number): void {
    if (this.tickDepth.size >= 4096) {
      let drop = this.tickDepth.size - 2048;
      for (const key of this.tickDepth.keys()) {
        if (drop-- <= 0) break;
        this.tickDepth.delete(key);
      }
    }
    this.tickDepth.set(seq, depth);
  }

  private workerSend(handle: WorkerHandle, msg: Record<string, unknown>): void {
    if (handle.ready) handle.worker.postMessage(msg);
    else handle.queue.push(msg);
  }

  private removeWorker(classKey: string): void {
    const handle = this.workers.get(classKey);
    if (!handle) return;
    this.workers.delete(classKey);
    handle.terminating = true;
    for (const t of handle.pending.values()) if (t.timer !== null) clearTimeout(t.timer);
    handle.pending.clear();
    handle.worker.terminate();
    // Instances lived in the terminated worker — they are gone. The backend
    // re-places them (run_script), which now remounts with onCreate; until
    // then they surface as failed via the accompanying error message.
    for (const [id, inst] of this.instances) {
      if (inst.classKey === classKey) this.forgetInstance(id);
    }
  }

  private dropInstance(inst: ScriptInstance, _reason: string): void {
    const handle = this.workers.get(inst.classKey);
    if (handle?.ready) this.workerSend(handle, { kind: "stop_instance", instanceId: inst.scriptId });
    this.forgetInstance(inst.scriptId);
    // Terminate-on-empty (D-017b) — same policy as stop_script. When this is
    // a re-address to a different class the old worker is simply discarded;
    // the new class's worker is ensured right after.
    this.terminateIfEmpty(inst.classKey);
  }

  /** D-017b: terminate a class worker once its last instance is gone. */
  private terminateIfEmpty(classKey: string): void {
    for (const inst of this.instances.values()) {
      if (inst.classKey === classKey) return; // siblings remain
    }
    this.removeWorker(classKey);
  }

  // -- errors / shutdown -----------------------------------------------------------

  private error(e: Omit<ErrorMessage, "type">): void {
    const msg: ErrorMessage = { type: "error", ...e };
    this.send(msg);
  }

  /** Terminate all workers and flush; used by the `shutdown` message and tests. */
  async shutdown(): Promise<void> {
    this.stopped = true;
    for (const [key] of this.workers) {
      this.removeWorker(key);
    }
    for (const w of this.callWaiters.values()) w({ ok: false, error: "host shutdown" });
    this.callWaiters.clear();
    for (const id of [...this.instances.keys()]) this.forgetInstance(id);
  }

  /** Test/inspection helper. */
  instanceCount(): number {
    return this.instances.size;
  }
}

// ---------------------------------------------------------------------------
// Process entry (only when run as the sidecar binary, not when imported)
// ---------------------------------------------------------------------------

function defaultSend(msg: HostMessage): void {
  process.stdout.write(`${serializeMessage(msg)}\n`);
}

function numEnv(name: string): number | undefined {
  const v = process.env[name];
  if (v === undefined || v === "") return undefined;
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? n : undefined;
}

const isMain = (() => {
  try {
    return import.meta.main === true;
  } catch {
    return false;
  }
})();

if (isMain) {
  const host = new ScriptHost({ onShutdown: () => process.exit(0) });
  // Boot greeting: lets the backend verify the sidecar came up.
  host["send"]({ type: "ready", version: 1 });

  const decoder = new TextDecoder();
  let buffer = "";
  void (async () => {
    for await (const chunk of Bun.stdin.stream()) {
      buffer += decoder.decode(chunk as Uint8Array, { stream: true });
      let nl: number;
      while ((nl = buffer.indexOf("\n")) >= 0) {
        const line = buffer.slice(0, nl).trim();
        buffer = buffer.slice(nl + 1);
        if (line !== "") host.handleLine(line);
      }
    }
    // the pipe closed: the app is gone (killed, or crashed) and no
    // `shutdown` message will come, so leave instead of living on (#148)
    await host.shutdown();
    process.exit(0);
  })();

  process.on("SIGTERM", () => {
    void host.shutdown().then(() => process.exit(0));
  });
  process.on("SIGINT", () => {
    void host.shutdown().then(() => process.exit(0));
  });
}

export { normalizeHookResult };
