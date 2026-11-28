// Object prototypes & hotspots — script-side integration (DESIGN.md §5.3,
// D-019, TASKS 14.3): hook-args passthrough (args.prototype / args.properties /
// args.hotspots), instance-over-default + hotspot-mode resolution fixtures
// (backend-resolved, host passes through verbatim), changed.property /
// changed.hotspot onUpdate re-dispatches, the model.set_hotspot wire op
// (stubbed op — backend implementation pending, TASKS 14.2), and
// parseMessage validation for the §2.12 run_script extensions.
//
// The "backend" here stands in for the Rust side: it RESOLVES per-instance
// state exactly as PROTOCOL.md §2.12 specifies (instance property_values over
// prototype defaults; hotspot current = instance point for mode: Instance,
// = reference for mode: Prototype) and re-dispatches run_script with `changed`
// on property/hotspot updates.

import { describe, expect, test } from "bun:test";
import { ScriptHost } from "../src/host.ts";
import { parseMessage } from "../src/protocol.ts";
import type {
  DrawListFrameMsg,
  HostCallMsg,
  HostCallResultMsg,
  HostMessage,
  RunScriptMsg,
} from "../src/protocol.ts";

// ---------------------------------------------------------------------------
// Test scaffolding (same shape as model.test.ts: collector + fake backend)
// ---------------------------------------------------------------------------

class Collector {
  messages: HostMessage[] = [];
  private waiters: Array<{ pred: (m: HostMessage[]) => boolean; resolve: () => void }> = [];

  constructor(private host: ScriptHost) {}

  push = (m: HostMessage): void => {
    this.messages.push(m);
    if (m.type === "host_call") this.onHostCall?.(m as HostCallMsg);
    this.wake();
  };

  /** Fake backend hook: answer model host_calls. */
  onHostCall: ((call: HostCallMsg) => void) | null = null;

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

  modelCalls(): HostCallMsg[] {
    return this.messages.filter((m): m is HostCallMsg => m.type === "host_call" && m.capability === "model");
  }
}

function makeHost(): { host: ScriptHost; col: Collector } {
  const host = new ScriptHost({ budgetMs: 1000 });
  const col = new Collector(host);
  (host as unknown as { send: (m: HostMessage) => void }).send = col.push;
  return { host, col };
}

const settle = (ms = 120): Promise<void> => new Promise((r) => setTimeout(r, ms));

function runScript(over: Partial<RunScriptMsg> & { scriptId?: string; classKey?: string }): RunScriptMsg {
  return {
    type: "run_script",
    scriptId: "e1",
    classKey: "cls",
    width: 400,
    height: 300,
    data: {},
    init: {},
    self: { entityId: "e1" },
    ...over,
  } as RunScriptMsg;
}

// ---------------------------------------------------------------------------
// §2.12 resolution fixtures — what the Rust backend computes per instance.
// ---------------------------------------------------------------------------

/** Declared prototype properties (core `PrototypeProperty`). */
const DECLARED: Array<{ key: string; default: unknown; scope: "Instance" | "Prototype" }> = [
  { key: "label", default: "Dimension", scope: "Instance" },
  { key: "precision", default: 2, scope: "Instance" },
  { key: "unit", default: "mm", scope: "Prototype" },
];

/** Resolution rule (DESIGN §5.3): instance property_values over defaults —
 *  Instance-scope values come from the entity, Prototype-scope values are the
 *  (propagated) prototype default. */
function resolveProperties(instanceValues: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const p of DECLARED) {
    out[p.key] = p.scope === "Instance" && p.key in instanceValues ? instanceValues[p.key] : p.default;
  }
  return out;
}

/** Declared hotspots (core `HotspotDef`). */
const HOTSPOT_DEFS: Array<{ key: string; reference: [number, number]; mode: "Instance" | "Prototype" }> = [
  { key: "handle", reference: [10, 5], mode: "Instance" },
  { key: "anchorPt", reference: [0, 0], mode: "Prototype" },
];

/** Resolution rule (§2.12): mode Instance → current = instance's memorized
 *  point, defaulting to the reference before the first drag; mode Prototype →
 *  current is shared and always equals the reference. */
function resolveHotspots(hotspotCurrent: Record<string, [number, number]>): Record<string, { reference: [number, number]; current: [number, number] }> {
  const out: Record<string, { reference: [number, number]; current: [number, number] }> = {};
  for (const def of HOTSPOT_DEFS) {
    const current = def.mode === "Instance" ? (hotspotCurrent[def.key] ?? def.reference) : def.reference;
    out[def.key] = { reference: def.reference, current };
  }
  return out;
}

// ---------------------------------------------------------------------------

describe("prototype hook args (DESIGN §5.3 / §2.12) — passthrough", () => {
  test("onCreate receives prototype identity + resolved properties + resolved hotspots", async () => {
    const { host, col } = makeHost();
    // Instance over default: the user overrode `label` on the instance and
    // dragged `handle` once; `precision` and the Prototype-scope `unit` keep
    // their defaults; `anchorPt` (mode Prototype) shares the reference point.
    const properties = resolveProperties({ label: "Width A→B" });
    const hotspots = resolveHotspots({ handle: [42, 7] });

    const src = `
      import { canvas } from "firecanvas";
      export default class P {
        onCreate(args) {
          return [canvas.text(0, 0, JSON.stringify({
            prototype: args.prototype,
            properties: args.properties,
            hotspots: args.hotspots,
          }))];
        }
        onUpdate() { return null; }
      }
    `;
    host.handleMessage(
      runScript({
        classKey: "proto-args",
        source: src,
        prototype: { id: "proto-1", name: "Dimension" },
        properties,
        hotspots,
      }),
    );
    await col.waitFor((ms) => col.frames("e1").length === 1);
    const snap = JSON.parse((col.frames("e1")[0]!.frame![0] as { content: string }).content);

    expect(snap.prototype).toEqual({ id: "proto-1", name: "Dimension" });
    // Instance over default resolution (fixture): instance `label` wins,
    // instance-dragged `handle.current` wins, defaults/Prototype-scope pass
    // through, Prototype-mode current === reference.
    expect(snap.properties).toEqual({ label: "Width A→B", precision: 2, unit: "mm" });
    expect(snap.hotspots).toEqual({
      handle: { reference: [10, 5], current: [42, 7] },
      anchorPt: { reference: [0, 0], current: [0, 0] },
    });
    await host.shutdown();
  });

  test("non-prototype instance: the three args are null (backward compatible)", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate(args) {
        return [canvas.text(0, 0, JSON.stringify({
          prototype: args.prototype, properties: args.properties, hotspots: args.hotspots,
        }))];
      }
      export function onUpdate() { return null; }
    `;
    host.handleMessage(runScript({ classKey: "plain", source: src })); // no prototype fields
    await col.waitFor((ms) => col.frames("e1").length === 1);
    expect(JSON.parse((col.frames("e1")[0]!.frame![0] as { content: string }).content)).toEqual({
      prototype: null,
      properties: null,
      hotspots: null,
    });
    await host.shutdown();
  });
});

describe("changed.property / changed.hotspot onUpdate re-dispatches (§2.12)", () => {
  test("property set → onUpdate sees changed {property: key} + updated properties", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate() { return [canvas.text(0, 0, "v0")]; }
      export function onUpdate(args) {
        return [canvas.text(0, 0, JSON.stringify({ changed: args.changed ?? null, label: args.properties?.label }))];
      }
    `;
    host.handleMessage(runScript({ classKey: "prop", source: src, properties: resolveProperties({}) }));
    await col.waitFor((ms) => col.frames("e1").length === 1);

    // Backend re-dispatch for an instance-scope property set (trigger table,
    // §2.12): updated properties + changed { property: key }.
    host.handleMessage(
      runScript({
        classKey: "prop",
        properties: resolveProperties({ label: "Renamed" }),
        changed: { property: "label" },
      }),
    );
    await col.waitFor((ms) => col.frames("e1").length === 2);
    const payload = JSON.parse((col.frames("e1")[1]!.frame![0] as { content: string }).content);
    expect(payload.changed).toEqual({ property: "label" });
    expect(payload.label).toBe("Renamed");
    await host.shutdown();
  });

  test("hotspot move → onUpdate sees changed {hotspot: key} + updated hotspots", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate() { return [canvas.text(0, 0, "v0")]; }
      export function onUpdate(args) {
        return [canvas.text(0, 0, JSON.stringify({ changed: args.changed ?? null, hotspots: args.hotspots }))];
      }
    `;
    host.handleMessage(runScript({ classKey: "hot", source: src, hotspots: resolveHotspots({}) }));
    await col.waitFor((ms) => col.frames("e1").length === 1);

    // Instance-mode hotspot move: the backend persisted hotspot_current and
    // re-dispatches with changed { hotspot: key } (trigger table, §2.12).
    host.handleMessage(
      runScript({
        classKey: "hot",
        hotspots: resolveHotspots({ handle: [99, 3] }),
        changed: { hotspot: "handle" },
      }),
    );
    await col.waitFor((ms) => col.frames("e1").length === 2);
    const payload = JSON.parse((col.frames("e1")[1]!.frame![0] as { content: string }).content);
    expect(payload.changed).toEqual({ hotspot: "handle" });
    expect(payload.hotspots.handle).toEqual({ reference: [10, 5], current: [99, 3] });
    await host.shutdown();
  });

  test("plain data refresh carries NO changed (distinguishes data from property/hotspot updates)", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate() { return [canvas.text(0, 0, "v0")]; }
      export function onUpdate(args) {
        return [canvas.text(0, 0, JSON.stringify(args.changed ?? null))];
      }
    `;
    host.handleMessage(runScript({ classKey: "plainupd", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    host.handleMessage(runScript({ classKey: "plainupd", data: { n: 1 } })); // plain refresh, no changed
    await col.waitFor((ms) => col.frames("e1").length === 2);
    expect(JSON.parse((col.frames("e1")[1]!.frame![0] as { content: string }).content)).toBeNull();
    await host.shutdown();
  });
});

describe("model.set_hotspot (DESIGN §5.3 — STUBBED op, backend pending TASKS 14.2)", () => {
  test("wire shape: host_call { model, set_hotspot, params { id, key, current } }; resolves on ok", async () => {
    const { host, col } = makeHost();
    col.onHostCall = (call) => {
      host.handleMessage({ type: "host_call_result", id: call.id, ok: true, result: null } as never);
    };
    const src = `
      import { canvas, model } from "firecanvas";
      export async function onCreate() {
        await model.set_hotspot(42, "handle", [20, 30]);
        return [canvas.text(0, 0, "moved")];
      }
      export function onUpdate() { return null; }
    `;
    host.handleMessage(runScript({ classKey: "sethot", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    const call = col.modelCalls().find((c) => c.method === "set_hotspot");
    expect(call).toBeDefined();
    expect(call!.capability).toBe("model");
    expect(call!.params).toEqual({ id: 42, key: "handle", current: [20, 30] });
    // The promise resolved (frame says "moved").
    expect((col.frames("e1")[0]!.frame![0] as { content: string }).content).toBe("moved");
    await host.shutdown();
  });

  test("backend rejection (op not yet implemented) rejects the script promise → error path", async () => {
    const { host, col } = makeHost();
    // Fake the CURRENT backend reality: unknown model op → ok:false.
    col.onHostCall = (call) => {
      host.handleMessage({
        type: "host_call_result",
        id: call.id,
        ok: false,
        error: `model: unknown op ${call.method}`,
      } as never);
    };
    const src = `
      import { canvas, model } from "firecanvas";
      export async function onCreate() {
        try {
          await model.set_hotspot(42, "handle", [20, 30]);
          return [canvas.text(0, 0, "unexpected-ok")];
        } catch (e) {
          return [canvas.text(0, 0, "rejected:" + e.message)];
        }
      }
      export function onUpdate() { return null; }
    `;
    host.handleMessage(runScript({ classKey: "sethot2", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    expect((col.frames("e1")[0]!.frame![0] as { content: string }).content).toBe(
      "rejected:model: unknown op set_hotspot",
    );
    await host.shutdown();
  });

  test("script-side validation: empty key / non-finite point reject locally (no round-trip)", async () => {
    const { host, col } = makeHost();
    col.onHostCall = (call) => {
      col.messages.push({ type: "host_call_result", id: call.id, ok: true, result: null } as never);
    };
    const src = `
      import { canvas, model } from "firecanvas";
      export async function onCreate() {
        const errs = [];
        for (const attempt of [
          () => model.set_hotspot(1, "", [0, 0]),
          () => model.set_hotspot(1, "k", [NaN, 0]),
          () => model.set_hotspot(1, "k", [0, Infinity]),
        ]) {
          try { await attempt(); errs.push("no-throw"); }
          catch (e) { errs.push(e.constructor.name); }
        }
        return [canvas.text(0, 0, errs.join(","))];
      }
      export function onUpdate() { return null; }
    `;
    host.handleMessage(runScript({ classKey: "sethot3", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    // All three rejected before any host_call went out.
    expect(col.modelCalls().filter((c) => c.method === "set_hotspot").length).toBe(0);
    expect((col.frames("e1")[0]!.frame![0] as { content: string }).content).toBe("TypeError,TypeError,TypeError");
    await host.shutdown();
  });
});

describe("parseMessage validation for the §2.12 run_script extensions", () => {
  const base = {
    type: "run_script",
    scriptId: "e1",
    classKey: "k",
    width: 100,
    height: 100,
    data: {},
    init: {},
    self: {},
  };

  test("full valid payload parses with all four extension fields", () => {
    const msg = parseMessage(
      JSON.stringify({
        ...base,
        prototype: { id: "proto-1", name: "Dimension" },
        properties: { label: "x" },
        hotspots: { handle: { reference: [1, 2], current: [3, 4] } },
        changed: { hotspot: "handle" },
      }),
    ) as RunScriptMsg;
    expect(msg.prototype).toEqual({ id: "proto-1", name: "Dimension" });
    expect(msg.properties).toEqual({ label: "x" });
    expect(msg.hotspots!.handle!.current).toEqual([3, 4]);
    expect(msg.changed).toEqual({ hotspot: "handle" });
  });

  test("absent / null extension fields parse (backward compatible)", () => {
    const absent = parseMessage(JSON.stringify(base)) as RunScriptMsg;
    expect(absent.prototype).toBeUndefined();
    const nulled = parseMessage(JSON.stringify({ ...base, prototype: null, properties: null, hotspots: null, changed: null })) as RunScriptMsg;
    expect(nulled.prototype).toBeNull();
    expect(nulled.changed).toBeNull();
  });

  test("malformed extension fields throw ProtocolError", () => {
    const cases: Array<[string, unknown]> = [
      ["prototype", { id: 7, name: "Dimension" }],          // id not a string
      ["prototype", "proto-1"],                              // not an object
      ["properties", ["label"]],                             // array, not object
      ["hotspots", { handle: { reference: [1, 2] } }],       // missing current
      ["hotspots", { handle: { reference: [1, 2], current: [1] } }], // short tuple
      ["hotspots", { handle: { reference: [1, 2], current: ["a", 4] } }], // non-number
      ["changed", { property: "k", hotspot: "h" }],          // two keys
      ["changed", { property: 3 }],                          // not a string
      ["changed", { unrelated: "k" }],                       // unknown discriminator
    ];
    for (const [field, value] of cases) {
      expect(() => parseMessage(JSON.stringify({ ...base, [field]: value }))).toThrow(/run_script:/);
    }
  });
});

// Keep the import used (RunScriptMsg shapes the runScript helper's type).
void (null as unknown as HostCallResultMsg | null);
