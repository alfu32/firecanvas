// Model access (DESIGN.md §5.2, D-018): typed `model` API round-trip against
// a fake backend, host-side re-entrancy guard behavior (same-tick self-echo
// suppression, cascade depth cap 3), and the data-panel template's
// model.query sample running end-to-end.
//
// The "backend" here stands in for the Rust side (src-tauri lane): it answers
// `host_call { capability: "model" }` from an in-memory document in the exact
// wire shapes of PROTOCOL.md §2.7.2 and emits `document_changed` with the
// change origin echoed from `host_call.tick` (§2.11).

import { describe, expect, test } from "bun:test";
import { ScriptHost } from "../src/host.ts";
import type {
  DrawListFrameMsg,
  ErrorMessage,
  HostCallMsg,
  HostCallResultMsg,
  HostMessage,
} from "../src/protocol.ts";
import type { EntityView } from "../src/model.ts";

// ---------------------------------------------------------------------------
// Test scaffolding: message collector + fake model backend
// ---------------------------------------------------------------------------

class Collector {
  messages: HostMessage[] = [];
  private waiters: Array<{ pred: (m: HostMessage[]) => boolean; resolve: () => void }> = [];

  constructor(private host: ScriptHost) {}

  push = (m: HostMessage): void => {
    this.messages.push(m);
    if (m.type === "host_call") this.backend?.onHostCall(m as HostCallMsg);
    this.wake();
  };

  /** When set, model host_calls are answered by the fake backend. */
  backend: FakeModelBackend | null = null;

  private wake(): void {
    const due = this.waiters.filter((w) => w.pred(this.messages));
    this.waiters = this.waiters.filter((w) => !w.pred(this.messages));
    for (const w of due) w.resolve();
  }

  async waitFor(pred: (m: HostMessage[]) => boolean, timeoutMs = 5000): Promise<void> {
    if (pred(this.messages)) return;
    await new Promise<void>((resolve) => {
      const t = setTimeout(resolve, timeoutMs);
      this.waiters.push({
        pred: (ms) => {
          if (pred(ms)) {
            clearTimeout(t);
            return true;
          }
          return false;
        },
        resolve,
      });
    });
    if (!pred(this.messages)) {
      process.stderr.write(`waitFor: condition not met within ${timeoutMs}ms (got ${this.messages.length} messages)\n`);
    }
  }

  frames(scriptId: string): DrawListFrameMsg[] {
    return this.messages.filter((m): m is DrawListFrameMsg => m.type === "draw_list_frame" && m.scriptId === scriptId);
  }

  errors(): ErrorMessage[] {
    return this.messages.filter((m): m is ErrorMessage => m.type === "error");
  }

  modelCalls(): HostCallMsg[] {
    return this.messages.filter((m): m is HostCallMsg => m.type === "host_call" && m.capability === "model");
  }
}

/**
 * In-memory stand-in for the Rust model backend (PROTOCOL.md §2.7.2):
 * implements the six ops against a Map of EntityViews in the exact wire
 * shapes, emits `document_changed` with origin {worker, tick} for mutations
 * (unless `manualEmit`), and replies `host_call_result` with the same id.
 */
class FakeModelBackend {
  entities = new Map<number, EntityView>();
  selection: number[] = [];
  nextId = 1;
  mutations = 0;
  /** Manual mode: mutations do not auto-emit document_changed (the test does). */
  manualEmit = false;

  constructor(private host: ScriptHost, private col: Collector) {
    col.backend = this;
  }

  seed(...views: EntityView[]): void {
    for (const v of views) {
      this.entities.set(v.id, clone(v));
      this.nextId = Math.max(this.nextId, v.id + 1);
    }
  }

  onHostCall(call: HostCallMsg): void {
    if (call.capability !== "model") {
      this.reply(call.id, true, {});
      return;
    }
    const p = (call.params ?? {}) as Record<string, never>;
    let result: unknown = null;
    let changed = false;
    switch (call.method) {
      case "get":
        result = clone(this.entities.get(p.id as number) ?? null);
        break;
      case "query": {
        const { kind, within, contains, limit } = p as unknown as {
          kind?: string;
          within?: { origin: { x: number; y: number }; size: { width: number; height: number } };
          contains?: [number, number];
          limit?: number;
        };
        let list = [...this.entities.values()];
        if (kind !== undefined) list = list.filter((e) => e.kind === kind);
        if (within) {
          list = list.filter(
            (e) =>
              e.anchor.x < within.origin.x + within.size.width &&
              e.anchor.x + e.size.width > within.origin.x &&
              e.anchor.y < within.origin.y + within.size.height &&
              e.anchor.y + e.size.height > within.origin.y,
          );
        }
        if (contains) {
          const [cx, cy] = contains;
          list = list.filter(
            (e) =>
              cx >= e.anchor.x && cx <= e.anchor.x + e.size.width &&
              cy >= e.anchor.y && cy <= e.anchor.y + e.size.height,
          );
        }
        if (typeof limit === "number") list = list.slice(0, limit);
        result = list.map((e) => clone(e));
        break;
      }
      case "selection":
        result = [...this.selection];
        break;
      case "update": {
        const target = this.entities.get(p.id as number);
        if (!target) {
          this.reply(call.id, false, null, `model.update: unknown entity ${p.id}`);
          return;
        }
        const patch = p.patch as Partial<EntityView>;
        Object.assign(target, clone(patch));
        changed = true;
        break;
      }
      case "create": {
        const id = this.nextId++;
        const { kind, anchor, size, style, data } = p as unknown as {
          kind: string;
          anchor: { x: number; y: number };
          size?: { width: number; height: number };
          style?: Partial<EntityView["style"]>;
          data?: unknown;
        };
        this.entities.set(id, {
          id,
          kind: kind as EntityView["kind"],
          anchor: { ...anchor },
          size: size ? { ...size } : { width: 100, height: 100 },
          rotation: 0,
          style: {
            fill: [30, 34, 42, 255], stroke: null, stroke_width: 2, opacity: 1,
            font_family: "Zed Plex Sans", font_size: 16, font_weight: 400, text_color: null,
            ...style,
          },
          data: data ?? null,
        });
        result = id;
        changed = true;
        break;
      }
      case "delete": {
        changed = this.entities.delete(p.id as number);
        break;
      }
      default:
        this.reply(call.id, false, null, `model: unknown op ${call.method}`);
        return;
    }
    this.reply(call.id, true, result);
    if (changed) {
      this.mutations += 1;
      // Change-origin tagging (§2.11): worker = calling scriptId, tick =
      // verbatim echo of host_call.tick. The backend always emits; the HOST
      // owns the suppression/cascade guard.
      if (!this.manualEmit) {
        this.host.handleMessage({
          type: "document_changed",
          origin: { worker: call.scriptId, tick: call.tick },
        } as never);
      }
    }
  }

  private reply(id: string, ok: boolean, result: unknown, error?: string): void {
    this.host.handleMessage({ type: "host_call_result", id, ok, result, error } as never);
  }
}

function makeHost(): { host: ScriptHost; col: Collector } {
  const host = new ScriptHost({ budgetMs: 1000 });
  const col = new Collector(host);
  (host as unknown as { send: (m: HostMessage) => void }).send = col.push;
  return { host, col };
}

const rect = (id: number, x: number, y: number): EntityView => ({
  id,
  kind: "Rect",
  anchor: { x, y },
  size: { width: 100, height: 50 },
  rotation: 0,
  style: {
    fill: [59, 130, 246, 255], stroke: null, stroke_width: 2, opacity: 1,
    font_family: "Zed Plex Sans", font_size: 16, font_weight: 400, text_color: null,
  },
  data: null,
});

const runScript = (over: Record<string, unknown>) =>
  ({
    type: "run_script",
    scriptId: "e1",
    classKey: "cls",
    width: 400,
    height: 300,
    data: {},
    init: {},
    self: { entityId: "e1" },
    ...over,
  }) as never;

const settle = (ms = 120): Promise<void> => new Promise((r) => setTimeout(r, ms));

/** Deep clone (JSON round-trip) — structuredClone is not in the tsc lib set. */
const clone = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

// ---------------------------------------------------------------------------

describe("model API (D-018) — round-trip vs fake backend", () => {
  test("all six ops round-trip with PROTOCOL §2.7.2 wire shapes", async () => {
    const { host, col } = makeHost();
    const backend = new FakeModelBackend(host, col);
    backend.seed(rect(1, 0, 0), rect(2, 150, 0), rect(3, 500, 0)); // #3 outside the panel
    backend.selection = [1, 3];

    const src = `
      import { canvas, model } from "firecanvas";
      export default class M {
        async onCreate(args) {
          // query: kind filter + within (core Rect serde) + limit
          const inPanel = await model.query({
            kind: "Rect",
            within: { origin: { x: 0, y: 0 }, size: { width: 400, height: 300 } },
          });
          const contains = await model.query({ contains: [160, 10] }); // inside #2
          const none = await model.get(999);
          const one = await model.get(2);
          const sel = await model.selection();
          await model.update(2, { anchor: { x: 5, y: 6 }, rotation: 45 });
          const nid = await model.create("Ellipse", { x: 1, y: 2 },
            { width: 30, height: 20 }, { fill: null }, { tag: "made-by-script" });
          await model.delete(3);
          const after = await model.query({});
          this.summary = [
            inPanel.length, contains[0]?.id ?? -1, none === null,
            one?.kind, one?.rotation, sel.join(","), nid, after.length,
          ].join("/");
          return [canvas.text(0, 0, this.summary)];
        }
        onUpdate() { return null; }
      }
    `;
    host.handleMessage(runScript({ classKey: "m", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    const text = col.frames("e1")[0]!.frame![0] as { content: string };
    // inPanel=2 (#1,#2), contains=#2, get(999)=null, kind=Rect, rotation read
    // BEFORE the update (=0), selection=1,3, new id=4, after delete(3) → 3.
    expect(text.content).toBe("2/2/true/Rect/0/1,3/4/3");

    // Wire shapes the backend saw (PROTOCOL.md §2.7.2).
    const calls = col.modelCalls();
    expect(calls.map((c) => c.method)).toEqual(["query", "query", "get", "get", "selection", "update", "create", "delete", "query"]);
    expect(calls.every((c) => c.scriptId === "e1")).toBe(true);
    expect(calls.every((c) => typeof c.tick === "number" && c.tick > 0)).toBe(true);
    const upd = calls.find((c) => c.method === "update")!;
    expect(Object.keys(upd.params)).toEqual(["id", "patch"]);
    // update patch: geometry/style/data only — never kind/id (DESIGN §5.2).
    expect(Object.keys(upd.params.patch as object).sort()).toEqual(["anchor", "rotation"]);
    const crt = calls.find((c) => c.method === "create")!;
    expect(crt.params).toMatchObject({
      kind: "Ellipse",
      anchor: { x: 1, y: 2 },
      size: { width: 30, height: 20 },
      data: { tag: "made-by-script" },
    });
    expect((crt.params.style as { fill: unknown }).fill).toBeNull();
    // EntityView result shape (core serde; rotation_deg → rotation): the
    // patch was applied backend-side on the wire-shape EntityView.
    const fetched = clone(backend.entities.get(2))!;
    expect(fetched.rotation).toBe(45);
    expect(Object.keys(fetched).sort()).toEqual(["anchor", "data", "id", "kind", "rotation", "size", "style"]);
    await host.shutdown();
  });

  test("backend rejection rejects the script promise → error badge path", async () => {
    const { host, col } = makeHost();
    new FakeModelBackend(host, col); // empty document: update(99) → ok:false
    const src = `
      import { model } from "firecanvas";
      export async function onCreate() {
        await model.update(99, { rotation: 1 });
        return null;
      }
    `;
    host.handleMessage(runScript({ classKey: "reject", source: src }));
    await col.waitFor((ms) => col.errors().some((e) => e.kind === "script" && e.message.includes("unknown entity 99")));
    await host.shutdown();
  });
});

describe("model re-entrancy guard (DESIGN §5.2, host-side)", () => {
  test("same-tick self-echo is suppressed; external changes re-dispatch", async () => {
    const { host, col } = makeHost();
    const backend = new FakeModelBackend(host, col);
    backend.seed(rect(1, 0, 0), rect(2, 150, 0));
    const src = `
      import { canvas, model } from "firecanvas";
      export default class Watcher {
        updates = 0;
        async onCreate() {
          // Mutate within THIS tick: the resulting document_changed must NOT
          // re-enter this instance (self-echo suppression).
          await model.update(2, { rotation: 90 });
          return [canvas.text(0, 0, "v0")];
        }
        onUpdate() {
          this.updates++;
          return [canvas.text(0, 0, "u" + this.updates)];
        }
      }
    `;
    host.handleMessage(runScript({ classKey: "watch", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    await settle();
    // The self-caused change did NOT re-dispatch onUpdate.
    expect(col.frames("e1").length).toBe(1);
    expect(backend.mutations).toBe(1);

    // An EXTERNAL change (tick 0, non-script worker token) re-dispatches.
    host.handleMessage({ type: "document_changed", origin: { worker: "external", tick: 0 } } as never);
    await col.waitFor((ms) => col.frames("e1").length === 2);
    expect(col.frames("e1")[1]!.frame![0]).toMatchObject({ content: "u1" });
    await host.shutdown();
  });

  test("cross-worker cascade runs to depth 3, then is capped with an error report", async () => {
    const { host, col } = makeHost();
    const backend = new FakeModelBackend(host, col);
    backend.seed(rect(1, 0, 0));
    backend.manualEmit = true; // the test drives the change chain deterministically

    // Two classes → two workers. onUpdate mutates only when args.data.mutate,
    // so the test controls exactly when each hop mutates.
    const mk = (cls: string, tag: string) => `
      import { canvas, model } from "firecanvas";
      export default class ${cls} {
        n = 0;
        async onCreate() { return [canvas.text(0, 0, "${tag}-v0")]; }
        async onUpdate(args) {
          if (args.data.mutate) {
            this.n++;
            await model.update(1, { rotation: this.n });
          }
          return [canvas.text(0, 0, "${tag}-n" + this.n)];
        }
      }
    `;
    host.handleMessage(runScript({ scriptId: "eA", classKey: "ping", source: mk("Ping", "A"), data: { mutate: true } }));
    host.handleMessage(runScript({ scriptId: "eB", classKey: "pong", source: mk("Pong", "B"), data: { mutate: true } }));
    await col.waitFor((ms) => col.frames("eA").length === 1 && col.frames("eB").length === 1);

    // Hop 0 (depth 0): a plain data refresh makes eA mutate.
    host.handleMessage(runScript({ scriptId: "eA", classKey: "ping", data: { mutate: true } }));
    await col.waitFor((ms) => col.frames("eA").length === 2);
    const tA1 = col.modelCalls().at(-1)!.tick;

    // Also give eB a depth-0 mutating tick (so its data flag is set for the
    // cascade hops below) — the test sends each change event by hand.
    host.handleMessage(runScript({ scriptId: "eB", classKey: "pong", data: { mutate: true } }));
    await col.waitFor((ms) => col.frames("eB").length === 2);
    const tB1 = col.modelCalls().at(-1)!.tick;
    expect(backend.mutations).toBe(2);

    // Hop 1: eA's mutation → eB re-dispatched at cascade depth 1 → mutates.
    host.handleMessage({ type: "document_changed", origin: { worker: "eA", tick: tA1 } } as never);
    await col.waitFor((ms) => col.frames("eB").length === 3);
    const tB2 = col.modelCalls().at(-1)!.tick;

    // Hop 2: eB's mutation → eA re-dispatched at depth 2 → mutates.
    host.handleMessage({ type: "document_changed", origin: { worker: "eB", tick: tB2 } } as never);
    await col.waitFor((ms) => col.frames("eA").length === 3);
    const tA2 = col.modelCalls().at(-1)!.tick;

    // Hop 3: eA's mutation → eB re-dispatched at depth 3 (last allowed) → mutates.
    host.handleMessage({ type: "document_changed", origin: { worker: "eA", tick: tA2 } } as never);
    await col.waitFor((ms) => col.frames("eB").length === 4);
    const tB3 = col.modelCalls().at(-1)!.tick;
    expect(backend.mutations).toBe(5);

    // Hop 4: eB's mutation → eA would be at depth 4 → STOPPED + error badge.
    // (eB itself is self-suppressed: the change is its own current tick.)
    host.handleMessage({ type: "document_changed", origin: { worker: "eB", tick: tB3 } } as never);
    await settle(200);
    const cascade = col.errors().filter((e) => e.message.includes("model cascade depth exceeded"));
    expect(cascade.length).toBe(1);
    expect(cascade[0]!.scriptId).toBe("eA"); // the suppressed re-dispatch's entity
    expect(cascade[0]!.kind).toBe("script");
    // The chain stopped: exactly 5 mutations, no depth-4 dispatch anywhere.
    expect(backend.mutations).toBe(5);
    expect(col.frames("eA").length).toBe(3);
    expect(col.frames("eB").length).toBe(4);
    await host.shutdown();
  });

  test("auto-emitted mutations from one instance cascade into siblings, capped", async () => {
    const { host, col } = makeHost();
    const backend = new FakeModelBackend(host, col);
    backend.seed(rect(1, 0, 0)); // autoEmit (default): backend emits on every mutation

    // Both instances mutate on every onUpdate but only while n < 20 (the cap
    // must stop the ping-pong long before that).
    const mk = (cls: string, tag: string) => `
      import { canvas, model } from "firecanvas";
      export default class ${cls} {
        n = 0;
        async onCreate() { return [canvas.text(0, 0, "${tag}-v0")]; }
        async onUpdate() {
          if (this.n < 20) {
            this.n++;
            await model.update(1, { rotation: this.n });
          }
          return [canvas.text(0, 0, "${tag}-n" + this.n)];
        }
      }
    `;
    host.handleMessage(runScript({ scriptId: "eA", classKey: "autoA", source: mk("AutoA", "A") }));
    host.handleMessage(runScript({ scriptId: "eB", classKey: "autoB", source: mk("AutoB", "B") }));
    await col.waitFor((ms) => col.frames("eA").length === 1 && col.frames("eB").length === 1);

    // One external poke starts the ping-pong; the depth cap must end it.
    host.handleMessage({ type: "document_changed", origin: { worker: "external", tick: 0 } } as never);
    await col.waitFor((ms) => col.errors().some((e) => e.message.includes("model cascade depth exceeded")), 8000);
    // Let any in-flight hops land, then verify the cascade is actually over.
    await settle(400);
    const after = backend.mutations;
    await settle(300);
    expect(backend.mutations).toBe(after); // no further growth — chain stopped
    expect(after).toBeLessThan(40); // bounded far below the scripts' n < 20 * 2
    expect(col.errors().filter((e) => e.message.includes("model cascade depth exceeded")).length).toBeGreaterThanOrEqual(1);
    await host.shutdown();
  }, 15000);
});

describe("data-panel template model.query sample (activated) runs end-to-end", () => {
  test("the sample's model.query round-trips and draws the sibling summary", async () => {
    const { host, col } = makeHost();
    const backend = new FakeModelBackend(host, col);
    backend.seed(rect(1, 10, 10), rect(2, 150, 0));

    // The commented SAMPLE block from templates/data-panel.ts, activated with
    // a small drawing tail (identical logic: model.get → model.query → text).
    const src = `
      import { canvas, model } from "firecanvas";
      async function siblingSummary(args) {
        const me = await model.get(args.self?.entityId ? Number(args.self.entityId) : 1);
        const origin = me?.anchor ?? { x: 0, y: 0 };
        const siblings = await model.query({
          kind: "Rect",
          within: { origin, size: { width: args.width ?? 320, height: args.height ?? 240 } },
          limit: 20,
        });
        return siblings.length === 0
          ? "no siblings"
          : siblings.length + " sibling(s), e.g. #" + siblings[0].id;
      }
      export async function onCreate(args) {
        const summary = await siblingSummary(args);
        return [canvas.text(0, 0, summary)];
      }
    `;
    host.handleMessage(runScript({ scriptId: "e1", classKey: "dp-sample", source: src, self: { entityId: "1" } }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    const frame = col.frames("e1")[0]!;
    // #1 overlaps (it IS at the origin), #2 overlaps (150 < 10+320) → 2 siblings.
    expect(frame.frame![0]).toMatchObject({ content: "2 sibling(s), e.g. #1" });
    const calls = col.modelCalls();
    expect(calls.map((c) => c.method)).toEqual(["get", "query"]);
    expect(calls[1]!.params).toMatchObject({
      kind: "Rect",
      within: { origin: { x: 10, y: 10 }, size: { width: 400, height: 300 } },
      limit: 20,
    });
    await host.shutdown();
  });
});
