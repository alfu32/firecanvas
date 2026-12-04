/**
 * The script engine of an exported web app (D-049): runs the objects of a
 * document in the browser the way the desktop backend and script host do —
 * declarations, properties, hotspots, linked slots, streams, timers, saved
 * results and memory. No DOM here: `services` gives it the outside world.
 */

import { transform } from "sucrase";

import { calendar } from "../../../script-runtime/src/calendar.ts";
import { canvas } from "../../../script-runtime/src/canvas.ts";
import {
  declarationGlobals,
  emptyManifest,
  setSinkProvider,
  type Declaration,
  type Manifest,
} from "../../../script-runtime/src/declare.ts";
import { graph } from "../../../script-runtime/src/graph.ts";
import { json } from "../../../script-runtime/src/jsonpath.ts";
import { normalizeHookResult } from "../../../script-runtime/src/protocol.ts";
import { emit, latest, receive, type Cursor } from "../../../script-runtime/src/stream.ts";
import { columns, filter, join, rows, select } from "../../../script-runtime/src/table.ts";
import { xml } from "../../../script-runtime/src/xml.ts";
import { anchorOffset, propertyOf } from "../canvas/instances";
import { slotsFor } from "../canvas/slots";
import type { DrawCmd, Entity, InstanceNode, Link, PrototypeSummary } from "../types";

/** What the desktop app puts into an exported page. */
export interface AppData {
  /** Tells apart what browsers keep for different exports. */
  id: string;
  name: string;
  entities: Entity[];
  instances: InstanceNode[];
  prototypes: PrototypeSummary[];
  links: Link[];
}

/** The outside world, as the page provides it. */
export interface Services {
  fetch(url: string, init?: Record<string, unknown>): Promise<unknown>;
  ai(request: Record<string, unknown>): Promise<unknown>;
  parseTable(data: unknown, options?: Record<string, unknown>): Promise<unknown>;
  /** Files the visitor chooses, by the paths the objects name. */
  readTable?(path: string, options?: Record<string, unknown>): Promise<unknown>;
  readFile?(path: string, encoding?: string): Promise<string>;
  fileExists?(path: string): Promise<boolean>;
  searchMail?(filter?: Record<string, unknown>): Promise<unknown>;
  sendMail?(request: Record<string, unknown>): Promise<unknown>;
  /** A report of these objects (all but the asker when none), as a file. */
  report?(asker: number, objects: number[], request: Record<string, unknown>): Promise<unknown>;
  /** Kept between visits; `undefined` when nothing was kept. */
  load(key: string): unknown;
  save(key: string, value: unknown): void;
}

/** What the page draws for one object. */
export interface Shown {
  draw: DrawCmd[];
  error: string;
}

type Hook = (args: Record<string, unknown>) => unknown;

interface Script {
  hooks: { onCreate?: Hook; onUpdate?: Hook };
  manifest: Manifest;
}

interface Running {
  node: InstanceNode & {
    memory?: unknown;
    cache?: Record<string, unknown>;
    captured?: { draw?: DrawCmd[]; outputs?: Record<string, unknown> };
  };
  proto: PrototypeSummary;
  /** What others read. */
  outputs: Record<string, unknown>;
  /** What the script writes into; kept between runs. */
  draft: Record<string, unknown>;
  created: boolean;
  busy: boolean;
  again: boolean;
  epoch: string;
  cursors: Map<string, Cursor>;
  timer?: ReturnType<typeof setInterval>;
  /** Results the file kept, and which outputs have since said something. */
  fresh: Set<string>;
  edited: boolean;
  /** Recent link-driven runs, to cut a loop that never settles. */
  runs: number[];
  /** The newest packets of linked streams not yet seen by the script. */
  manifest: Manifest;
}

const MAX_RUNS_PER_SECOND = 60;

/** Whether a value says nothing (as the desktop app judges it). */
export const empty = (v: unknown) =>
  v === null || v === undefined || v === "" || (Array.isArray(v) && !v.length) ||
  (typeof v === "object" && Array.isArray((v as { packets?: unknown[] }).packets) && !(v as { packets: unknown[] }).packets.length);

const unavailable = (what: string) => () => Promise.reject(new Error(`${what} is not available in the web app`));

/** Every placement once: the root ones and those inside definitions. */
export function placements(data: AppData): InstanceNode[] {
  const found = new Map<number, InstanceNode>();
  const walk = (nodes: InstanceNode[] | undefined) => {
    for (const node of nodes ?? []) {
      if (!found.has(node.id)) {
        found.set(node.id, node);
        walk(node.children);
      }
    }
  };
  walk(data.instances);
  for (const p of data.prototypes) walk(p.children);
  return [...found.values()];
}

export class Engine {
  readonly shown = new Map<number, Shown>();
  private readonly running = new Map<number, Running>();
  private readonly scripts = new Map<number, Script | string>();
  private stopped = false;
  /** The declarations being collected, and where their defaults go. */
  private sink: { manifest: Manifest; scope: "instance" | "prototype"; apply?: (d: Declaration) => void } | null = null;

  constructor(
    readonly data: AppData,
    private readonly services: Services,
    private readonly changed: () => void = () => {},
  ) {
    setSinkProvider(() =>
      this.sink ? { manifest: this.sink.manifest, scope: this.sink.scope, onDeclare: this.sink.apply } : null,
    );
    Object.assign(globalThis, declarationGlobals);
    const protos = new Map(data.prototypes.map((p) => [p.id, p]));
    for (const node of placements(data)) {
      const proto = protos.get(node.prototype);
      if (!proto?.source?.trim()) continue;
      // what the visitor changed last time
      const kept = services.load(`edit:${node.id}`) as Pick<InstanceNode, "propertyValues" | "slotValues" | "hotspotValues"> | undefined;
      if (kept) {
        node.propertyValues = { ...node.propertyValues, ...kept.propertyValues };
        node.slotValues = { ...node.slotValues, ...kept.slotValues };
        node.hotspotValues = { ...node.hotspotValues, ...kept.hotspotValues };
      }
      this.running.set(node.id, {
        node,
        proto,
        // the results the file kept
        outputs: { ...(node as Running["node"]).cache },
        draft: {},
        fresh: new Set(),
        edited: !!kept,
        created: false,
        busy: false,
        again: false,
        epoch: Math.random().toString(36).slice(2, 10),
        cursors: new Map(),
        runs: [],
        manifest: emptyManifest(),
      });
    }
  }

  start(): void {
    for (const item of this.running.values()) {
      const saved = item.proto.snapshot ? item.node.captured : undefined;
      if (saved?.draw) {
        // a snapshot object shows its saved result and does not run
        item.outputs = saved.outputs ?? {};
        this.shown.set(item.node.id, { draw: saved.draw, error: "" });
      } else void this.run(item.node.id);
    }
    this.changed();
  }

  stop(): void {
    this.stopped = true;
    for (const item of this.running.values()) clearInterval(item.timer);
  }

  /** Whether an object is running now (the page shows a loader). */
  isBusy(id: number): boolean {
    return this.running.get(id)?.busy ?? false;
  }

  has(id: number): boolean {
    return this.running.has(id);
  }

  node(id: number): InstanceNode | undefined {
    return this.running.get(id)?.node;
  }

  /** The inputs of an object: set by hand, or from the link. */
  inputs(id: number): Record<string, unknown> {
    const item = this.running.get(id);
    if (!item) return {};
    const values: Record<string, unknown> = {};
    const slots = slotsFor(item.proto, item.node, this.data.links);
    for (const slot of slots) {
      if (slot.direction === "input" && slot.default !== null && slot.default !== undefined) values[slot.key] = slot.default;
    }
    Object.assign(values, item.node.slotValues);
    for (const link of this.data.links) {
      if (link.to.instance !== id) continue;
      const value = this.running.get(link.from.instance)?.outputs[link.from.slot];
      // linked and silent is "pending" for a toggle input, as in the app
      const level = slots.some((s) => s.key === link.to.slot && s.direction === "input" && s.level);
      if (level && (value === undefined || value === null)) values[link.to.slot] = "pending";
      else if (value === undefined) delete values[link.to.slot];
      else values[link.to.slot] = value;
    }
    return values;
  }

  outputs(id: number): Record<string, unknown> {
    return this.running.get(id)?.outputs ?? {};
  }

  /** A change made on the page. */
  edit(id: number, part: "propertyValues" | "slotValues" | "hotspotValues", key: string, value: unknown): void {
    const item = this.running.get(id);
    if (!item) return;
    item.edited = true;
    Object.assign(item.node, { [part]: { ...item.node[part], [key]: value } });
    const kept = (this.services.load(`edit:${id}`) ?? {}) as Record<string, Record<string, unknown>>;
    kept[part] = { ...kept[part], [key]: value };
    this.services.save(`edit:${id}`, kept);
    if (item.proto.snapshot && item.node.captured) return;
    void this.run(id);
  }

  private script(proto: PrototypeSummary): Script {
    const loaded = this.scripts.get(proto.id);
    if (typeof loaded === "string") throw new Error(loaded);
    if (loaded) return loaded;
    try {
      // TypeScript and module syntax to plain functions
      const code = transform(proto.source, { transforms: ["typescript", "imports"], production: true }).code;
      const module = { exports: {} as Record<string, unknown> };
      const library: Record<string, unknown> = {
        canvas,
        graph,
        calendar,
        xml,
        fetch: (url: string, init?: Record<string, unknown>) => this.services.fetch(url, init),
        ...declarationGlobals,
      };
      const require = (name: string) => {
        if (name === "firecanvas") return library;
        throw new Error(`the module '${name}' is not available in the web app`);
      };
      const manifest = emptyManifest();
      this.sink = { manifest, scope: "prototype" };
      try {
        new Function("exports", "module", "require", "fetch", "xml", code)(module.exports, module, require, library.fetch, xml);
      } finally {
        this.sink = null;
      }
      const exported = module.exports as Script["hooks"] & { default?: new () => Script["hooks"] };
      let hooks: Script["hooks"] = exported;
      if (typeof exported.default === "function") {
        const instance = new exported.default();
        hooks = {
          onCreate: instance.onCreate?.bind(instance),
          onUpdate: instance.onUpdate?.bind(instance),
        };
      }
      const script = { hooks, manifest };
      this.scripts.set(proto.id, script);
      return script;
    } catch (e) {
      const message = (e as Error).message;
      this.scripts.set(proto.id, message);
      throw e;
    }
  }

  private args(item: Running): Record<string, unknown> {
    const { node, proto } = item;
    const properties: Record<string, unknown> = {};
    for (const p of proto.properties ?? []) {
      properties[p.key] = p.scope === "Prototype" ? p.default : propertyOf(proto, node, p.key);
    }
    const hotspots: Record<string, unknown> = {};
    for (const def of proto.hotspots ?? []) {
      const [ox, oy] = anchorOffset(def, proto, node);
      const at = (p: [number, number]): [number, number] => [p[0] + ox, p[1] + oy];
      const stored = node.hotspotValues?.[def.key];
      hotspots[def.key] = { reference: at(def.reference), current: at(stored ?? def.reference), operation: def.operation ?? "move" };
    }
    const raw = this.inputs(node.id);
    const key = `memory:${node.id}`;
    return {
      id: String(node.id),
      canvas,
      graph,
      calendar,
      xml,
      json,
      properties,
      hotspots,
      inputs: Object.fromEntries(Object.entries(raw).map(([k, v]) => [k, latest(v)])),
      outputs: item.draft,
      emit: (slot: string, value: unknown) => {
        item.draft[slot] = emit(item.draft[slot], item.epoch, value);
      },
      receive: (slot: string) => {
        let cursor = item.cursors.get(slot);
        if (!cursor) item.cursors.set(slot, (cursor = {}));
        return receive(cursor, raw[slot]);
      },
      refresh: () => void this.run(node.id),
      width: Number(properties.width) || 0,
      height: Number(properties.height) || 0,
      prototype: { id: String(proto.id), name: proto.name },
      http: { fetch: (url: string, init?: Record<string, unknown>) => this.services.fetch(url, init) },
      ai: { complete: (request: Record<string, unknown>) => this.services.ai(request) },
      table: {
        rows, columns, select, filter, join,
        parse: (data: unknown, options?: Record<string, unknown>) => this.services.parseTable(data, options),
        read: async (path: string, options?: Record<string, unknown>) =>
          (this.services.readTable ?? unavailable("reading files"))(path, options),
        upsert: async () => unavailable("writing files")(),
      },
      report: {
        make: async (request: Record<string, unknown> = {}) => {
          if (!this.services.report) throw new Error("reports are not available here");
          const objects = new Set<number>();
          const open = [node.id];
          while (open.length) {
            const target = open.pop();
            for (const link of this.data.links) {
              const from = link.from.instance;
              if (link.to.instance !== target || from === node.id || objects.has(from)) continue;
              objects.add(from);
              if (request.upstream) open.push(from);
            }
          }
          return this.services.report(node.id, [...objects], request);
        },
      },
      memory: {
        load: async () => {
          const kept = this.services.load(key);
          return kept !== undefined ? kept : (node.memory ?? null);
        },
        save: async (value: unknown) => this.services.save(key, value),
      },
      fs: {
        readFile: async (path: string, encoding?: string) => (this.services.readFile ?? unavailable("reading files"))(path, encoding),
        writeFile: unavailable("writing files"),
        list: unavailable("listing folders"),
        exists: async (path: string) => (this.services.fileExists ?? unavailable("reading files"))(path),
      },
      db: { query: unavailable("a database"), exec: unavailable("a database") },
      mail: {
        search: async (filter?: Record<string, unknown>) => (this.services.searchMail ?? unavailable("mail"))(filter),
        send: async (request: Record<string, unknown>) => (this.services.sendMail ?? unavailable("mail"))(request),
      },
      model: {},
    };
  }

  /** Run one object; changes while it runs lead to one more run. */
  async run(id: number): Promise<void> {
    const item = this.running.get(id);
    if (!item || this.stopped) return;
    if (item.busy) {
      item.again = true;
      return;
    }
    item.busy = true;
    this.changed();
    const before = JSON.stringify(item.outputs);
    try {
      const script = this.script(item.proto);
      const args = this.args(item);
      const hook = item.created ? script.hooks.onUpdate : (script.hooks.onCreate ?? script.hooks.onUpdate);
      const manifest = item.manifest;
      // a declaration fills in its default where the script will read it
      const apply = (d: Declaration) => {
        const into = (field: string, value: unknown) => {
          const map = args[field] as Record<string, unknown>;
          if (map[d.key] === undefined) map[d.key] = value;
        };
        if (d.type === "property") into("properties", d.default);
        else if (d.type === "hotspot") into("hotspots", { reference: d.position, current: d.position, operation: d.operation });
        else into(d.direction === "input" ? "inputs" : "outputs", d.default);
      };
      for (const d of [...script.manifest.declarations, ...manifest.declarations]) apply(d);
      let promise: unknown;
      if (!item.created) {
        const fresh = emptyManifest();
        item.manifest = fresh;
        this.sink = { manifest: fresh, scope: "instance", apply };
      }
      try {
        // declarations come before the first await
        promise = hook?.(args);
      } finally {
        this.sink = null;
      }
      const result = normalizeHookResult(await promise);
      if (!item.created) {
        item.created = true;
        const every = script.manifest.refreshMs ?? item.manifest.refreshMs;
        if (every) item.timer = setInterval(() => !item.busy && void this.run(id), Math.max(50, every));
      }
      // nothing yet from an object that cannot work keeps its saved result
      const next: Record<string, unknown> = { ...item.outputs, ...item.draft };
      for (const [slot, saved] of Object.entries(item.node.cache ?? {})) {
        if (!empty(item.draft[slot])) item.fresh.add(slot);
        else if (!item.fresh.has(slot) && !item.edited) next[slot] = saved;
      }
      item.outputs = next;
      const draw = result.draw ?? this.shown.get(id)?.draw ?? [];
      this.shown.set(id, { draw, error: "" });
    } catch (e) {
      this.shown.set(id, { draw: this.shown.get(id)?.draw ?? [], error: String((e as Error).message ?? e) });
    } finally {
      item.busy = false;
    }
    if (JSON.stringify(item.outputs) !== before) this.propagate(id);
    this.changed();
    if (item.again) {
      item.again = false;
      // not in the same turn: the page stays responsive
      setTimeout(() => void this.run(id), 0);
    }
  }

  private propagate(from: number): void {
    const targets = new Set(this.data.links.filter((l) => l.from.instance === from).map((l) => l.to.instance));
    for (const id of targets) {
      const item = this.running.get(id);
      if (!item || (item.proto.snapshot && item.node.captured)) continue;
      const now = Date.now();
      item.runs = item.runs.filter((t) => now - t < 1000);
      if (item.runs.length >= MAX_RUNS_PER_SECOND) continue;
      item.runs.push(now);
      setTimeout(() => void this.run(id), 0);
    }
  }
}
