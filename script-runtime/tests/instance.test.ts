// M16 instance-tree script side (DESIGN.md §5.4, D-025, TASKS 16.3): the v3
// hook-args reality as PROTOCOL.md §2.12 rev 3 documents it —
//  - instance-id dispatch: `scriptId` is the InstanceId (string) for a
//    prototype instance, echoed back on frames and surfaced as `args.id`;
//  - `args.hotspots[key].operation` — the hotspot's declared operator
//    (move | scale | rotate | stretch) travels the wire and reaches hooks;
//  - the unchanged PLAIN-entity path: no prototype fields, `args.id` is the
//    entity id, hotspots without `operation` still validate (v2 compat).
//
// The "backend" here stands in for the Rust side: it resolves per-placement
// state (including `operation` from the prototype's HotspotDef) and
// re-dispatches run_script with `changed` over the tree (lane 16.2).

import { describe, expect, test } from "bun:test";
import { ScriptHost } from "../src/host.ts";
import { isHotspotOperation, isHotspotPosition, parseMessage } from "../src/protocol.ts";
import type {
  DrawListFrameMsg,
  HostCallMsg,
  HostMessage,
  HotspotOperation,
  HotspotPosition,
  RunScriptMsg,
  UiFrameMsg,
} from "../src/protocol.ts";

// ---------------------------------------------------------------------------
// Test scaffolding (same shape as prototype.test.ts: collector + fake backend)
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

  uiFrames(scriptId: string): UiFrameMsg[] {
    return this.messages.filter((m): m is UiFrameMsg => m.type === "ui_frame" && m.scriptId === scriptId);
  }
}

function makeHost(): { host: ScriptHost; col: Collector } {
  const host = new ScriptHost({ budgetMs: 1000 });
  const col = new Collector(host);
  (host as unknown as { send: (m: HostMessage) => void }).send = col.push;
  return { host, col };
}

function runScript(over: Partial<RunScriptMsg> & { scriptId?: string; classKey?: string }): RunScriptMsg {
  return {
    type: "run_script",
    scriptId: "e1",
    classKey: "cls",
    width: 400,
    height: 300,
    data: {},
    init: {},
    self: {},
    ...over,
  } as RunScriptMsg;
}

/** v3 resolved hotspot for a placement: reference/current + declared operator. */
function resolvedHotspot(
  reference: [number, number],
  current: [number, number],
  operation: HotspotOperation,
): HotspotPosition {
  return { reference, current, operation };
}

// ---------------------------------------------------------------------------
// Wire level — parseMessage validation of the v3 hotspot shape
// ---------------------------------------------------------------------------

describe("parseMessage: hotspots operation field (M16 §2.12)", () => {
  const base = {
    type: "run_script",
    scriptId: "inst-7",
    classKey: "k",
    width: 100,
    height: 100,
    data: {},
    init: {},
    self: {},
  };

  test("each of the four operations parses", () => {
    for (const operation of ["move", "scale", "rotate", "stretch"]) {
      const msg = parseMessage(
        JSON.stringify({
          ...base,
          prototype: { id: "proto-1", name: "Bar" },
          hotspots: { "width-handle": { reference: [10, 5], current: [30, 5], operation } },
        }),
      ) as RunScriptMsg;
      expect(msg.hotspots!["width-handle"]!.operation).toBe(operation);
    }
  });

  test("absent operation still parses (v2-era payload = move, backward compatible)", () => {
    const msg = parseMessage(
      JSON.stringify({ ...base, hotspots: { h: { reference: [1, 2], current: [3, 4] } } }),
    ) as RunScriptMsg;
    expect(msg.hotspots!.h).toEqual({ reference: [1, 2], current: [3, 4] });
    expect(msg.hotspots!.h!.operation).toBeUndefined();
  });

  test("unknown / malformed operation throws ProtocolError", () => {
    for (const operation of ["shear", 3, ["move"]]) {
      expect(() =>
        parseMessage(
          JSON.stringify({
            ...base,
            hotspots: { h: { reference: [1, 2], current: [3, 4], operation } },
          }),
        ),
      ).toThrow(/run_script:/);
    }
  });

  test("null operation parses (treated like absent — v2-era payload tolerance)", () => {
    const msg = parseMessage(
      JSON.stringify({
        ...base,
        hotspots: { h: { reference: [1, 2], current: [3, 4], operation: null } },
      }),
    ) as RunScriptMsg;
    expect(msg.hotspots!.h!.operation).toBeNull();
  });

  test("isHotspotOperation guard accepts exactly the core set", () => {
    expect(isHotspotOperation("move")).toBe(true);
    expect(isHotspotOperation("scale")).toBe(true);
    expect(isHotspotOperation("rotate")).toBe(true);
    expect(isHotspotOperation("stretch")).toBe(true);
    expect(isHotspotOperation("Move")).toBe(false);
    expect(isHotspotOperation("")).toBe(false);
    expect(isHotspotOperation(undefined)).toBe(false);
  });

  test("isHotspotPosition accepts {reference,current} + valid operation, rejects bad operation", () => {
    expect(isHotspotPosition({ reference: [0, 0], current: [1, 1] })).toBe(true);
    expect(isHotspotPosition({ reference: [0, 0], current: [1, 1], operation: "scale" })).toBe(true);
    expect(isHotspotPosition({ reference: [0, 0], current: [1, 1], operation: "explode" })).toBe(false);
    expect(isHotspotPosition({ reference: [0, 0], current: [1, 1], operation: 5 })).toBe(false);
  });
});

// ---------------------------------------------------------------------------
// Instance-id dispatch — scriptId = InstanceId, args.id mirrors it
// ---------------------------------------------------------------------------

describe("instance-id dispatch (M16 §2.12): scriptId = InstanceId, args.id", () => {
  test("prototype instance: hooks see args.id = the InstanceId string; frames echo it", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export default class C {
        onCreate(args) {
          return [canvas.text(0, 0, JSON.stringify({
            id: args.id,
            self: args.self,
            prototype: args.prototype,
            hotspotOp: args.hotspots?.["width-handle"]?.operation ?? null,
            hotspot: args.hotspots?.["width-handle"] ?? null,
          }))];
        }
        onUpdate() { return null; }
      }
    `;
    // The v3 backend dispatches with the InstanceId as scriptId.
    host.handleMessage(
      runScript({
        scriptId: "inst-77",
        classKey: "bar-proto",
        source: src,
        self: { entityId: "inst-77" },
        prototype: { id: "proto-9", name: "Resizable bar" },
        hotspots: { "width-handle": resolvedHotspot([10, 5], [30, 5], "scale") },
      }),
    );
    await col.waitFor((ms) => col.frames("inst-77").length === 1);
    const frame = col.frames("inst-77")[0]!;
    expect(frame.scriptId).toBe("inst-77"); // echoed verbatim on the outbound frame
    const snap = JSON.parse((frame.frame![0] as { content: string }).content);
    expect(snap.id).toBe("inst-77"); // args.id = the InstanceId (string)
    expect(snap.prototype).toEqual({ id: "proto-9", name: "Resizable bar" });
    expect(snap.hotspotOp).toBe("scale");
    expect(snap.hotspot).toEqual({ reference: [10, 5], current: [30, 5], operation: "scale" });
    await host.shutdown();
  });

  test("instance-id re-dispatch (hotspot move over the tree) keeps addressing the instance", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate() { return [canvas.text(0, 0, "v0")]; }
      export function onUpdate(args) {
        return [canvas.text(0, 0, JSON.stringify({
          id: args.id,
          changed: args.changed ?? null,
          hotspot: args.hotspots?.["width-handle"] ?? null,
        }))];
      }
    `;
    host.handleMessage(
      runScript({
        scriptId: "inst-77",
        classKey: "bar-disp",
        source: src,
        prototype: { id: "proto-9", name: "Resizable bar" },
        hotspots: { "width-handle": resolvedHotspot([10, 5], [10, 5], "scale") },
      }),
    );
    await col.waitFor((ms) => col.frames("inst-77").length === 1);

    // Placement-level hotspot move: re-dispatch to the SAME instance id with
    // updated resolved state + the changed trigger (trigger table, §2.12).
    host.handleMessage(
      runScript({
        scriptId: "inst-77",
        classKey: "bar-disp",
        hotspots: { "width-handle": resolvedHotspot([10, 5], [55, 5], "scale") },
        changed: { hotspot: "width-handle" },
      }),
    );
    await col.waitFor((ms) => col.frames("inst-77").length === 2);
    const payload = JSON.parse((col.frames("inst-77")[1]!.frame![0] as { content: string }).content);
    expect(payload.id).toBe("inst-77");
    expect(payload.changed).toEqual({ hotspot: "width-handle" });
    expect(payload.hotspot).toEqual({ reference: [10, 5], current: [55, 5], operation: "scale" });
    await host.shutdown();
  });

  test("component UI panel mounts for the instance id (ui_frame keyed by the InstanceId)", async () => {
    const { host, col } = makeHost();
    const src = `
      export function onCreate() { return null; }
      export function onUpdate() { return null; }
      export function onUiInit(args) {
        return { type: "panel", props: { title: "Instance", key: "root" }, children: [] };
      }
      export function onUiChanged() { return null; }
    `;
    host.handleMessage(
      runScript({
        scriptId: "inst-5",
        classKey: "ui-proto",
        source: src,
        prototype: { id: "proto-3", name: "Framed" },
      }),
    );
    await col.waitFor((ms) => col.uiFrames("inst-5").length === 1);
    expect(col.uiFrames("inst-5")[0]!.scriptId).toBe("inst-5");
    expect(col.uiFrames("inst-5")[0]!.ui!.type).toBe("panel");
    await host.shutdown();
  });
});

// ---------------------------------------------------------------------------
// Unchanged plain-entity path — no prototype fields, args.id = entity id
// ---------------------------------------------------------------------------

describe("plain (non-prototype) scripted entity path is unchanged (v2 parity)", () => {
  test("args.id is the entity id; prototype stays null, value maps are empty", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate(args) {
        return [canvas.text(0, 0, JSON.stringify({
          id: args.id,
          self: args.self,
          prototype: args.prototype,
          properties: args.properties,
          hotspots: args.hotspots,
        }))];
      }
      export function onUpdate() { return null; }
    `;
    // Plain dispatch: scriptId = entity id, no prototype fields at all.
    host.handleMessage(runScript({ scriptId: "entity-42", classKey: "plain", source: src, self: { entityId: "entity-42" } }));
    await col.waitFor((ms) => col.frames("entity-42").length === 1);
    const snap = JSON.parse((col.frames("entity-42")[0]!.frame![0] as { content: string }).content);
    expect(snap.id).toBe("entity-42");
    expect(snap.self).toEqual({ entityId: "entity-42" });
    expect(snap.prototype).toBeNull();
    expect(snap.properties).toEqual({});
    expect(snap.hotspots).toEqual({});
    await host.shutdown();
  });

  test("plain entity hotspots WITHOUT operation still validate end-to-end (v2 payload)", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate(args) {
        return [canvas.text(0, 0, JSON.stringify({ prototype: args.prototype, hotspot: args.hotspots?.h ?? null }))];
      }
      export function onUpdate() { return null; }
    `;
    // A v2-style backend (no operation field) must keep parsing/forwarding.
    host.handleMessage(
      runScript({
        scriptId: "entity-7",
        classKey: "legacy",
        source: src,
        prototype: { id: "proto-2", name: "Legacy" },
        hotspots: { h: { reference: [1, 2], current: [3, 4] } },
      }),
    );
    await col.waitFor((ms) => col.frames("entity-7").length === 1);
    const snap = JSON.parse((col.frames("entity-7")[0]!.frame![0] as { content: string }).content);
    expect(snap.prototype).toEqual({ id: "proto-2", name: "Legacy" });
    expect(snap.hotspot).toEqual({ reference: [1, 2], current: [3, 4] });
    await host.shutdown();
  });
});

// ---------------------------------------------------------------------------
// model.set_hotspot with the M16 instance id
// ---------------------------------------------------------------------------

describe("model.set_hotspot: id addresses an instance (M16 §2.12)", () => {
  test("string InstanceId passes through the wire op verbatim", async () => {
    const { host, col } = makeHost();
    col.onHostCall = (call) => {
      host.handleMessage({ type: "host_call_result", id: call.id, ok: true, result: null } as never);
    };
    const src = `
      import { canvas, model } from "firecanvas";
      export async function onCreate(args) {
        await model.set_hotspot(args.id, "width-handle", [42, 8]);
        return [canvas.text(0, 0, "moved")];
      }
      export function onUpdate() { return null; }
    `;
    host.handleMessage(
      runScript({
        scriptId: "inst-9",
        classKey: "sethot-inst",
        source: src,
        prototype: { id: "proto-9", name: "Resizable bar" },
      }),
    );
    await col.waitFor((ms) => col.frames("inst-9").length === 1);
    const call = col.messages.find((m): m is HostCallMsg => m.type === "host_call" && m.method === "set_hotspot");
    expect(call).toBeDefined();
    expect(call!.capability).toBe("model");
    // The InstanceId string travels verbatim as the op's id param.
    expect(call!.params).toEqual({ id: "inst-9", key: "width-handle", current: [42, 8] });
    expect((col.frames("inst-9")[0]!.frame![0] as { content: string }).content).toBe("moved");
    await host.shutdown();
  });

  test("numeric entity id still accepted (plain entities keep the old shape)", async () => {
    const { host, col } = makeHost();
    col.onHostCall = (call) => {
      host.handleMessage({ type: "host_call_result", id: call.id, ok: true, result: null } as never);
    };
    const src = `
      import { canvas, model } from "firecanvas";
      export async function onCreate() {
        await model.set_hotspot(42, "h", [1, 2]);
        return [canvas.text(0, 0, "ok")];
      }
      export function onUpdate() { return null; }
    `;
    host.handleMessage(runScript({ classKey: "sethot-num", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    const call = col.messages.find((m): m is HostCallMsg => m.type === "host_call" && m.method === "set_hotspot");
    expect(call!.params).toEqual({ id: 42, key: "h", current: [1, 2] });
    await host.shutdown();
  });
});
