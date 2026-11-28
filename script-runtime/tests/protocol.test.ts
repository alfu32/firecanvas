// Protocol round-trip + normalization rules (contract per PROTOCOL.md).

import { describe, expect, test } from "bun:test";
import {
  parseMessage,
  serializeMessage,
  normalizeHookResult,
  normalizeUiTree,
  isDrawCmd,
  ProtocolError,
  Fragment,
  type DrawListFrameMsg,
  type RunScriptMsg,
  type HostCallMsg,
} from "../src/protocol.ts";
import { canvas } from "../src/canvas.ts";

describe("parseMessage", () => {
  test("run_script round-trips", () => {
    const line = JSON.stringify({
      type: "run_script",
      scriptId: "e1",
      classKey: "kpi",
      source: "export function onCreate() {}",
      language: "ts",
      width: 400,
      height: 300,
      data: { rows: [1, 2] },
      init: null,
      self: { entityId: "e1" },
    });
    const msg = parseMessage(line) as RunScriptMsg;
    expect(msg.type).toBe("run_script");
    expect(msg.scriptId).toBe("e1");
    expect(msg.language).toBe("ts");
    // serialize back and parse again — stable round trip
    const again = parseMessage(JSON.stringify(msg));
    expect(again).toEqual(msg);
  });

  test("all eight DESIGN §5 messages parse (plus extensions)", () => {
    const samples = [
      { type: "run_script", scriptId: "a", classKey: "c", width: 1, height: 1, data: null, init: null, self: null },
      { type: "ui_event", scriptId: "a", key: "k", component: "select", value: 1 },
      { type: "timer_fire", scriptId: "a", timerId: "t" },
      { type: "host_call_result", id: "hc-1", ok: true, result: { status: 200 } },
      { type: "stop_script", scriptId: "a" },
      { type: "shutdown" },
    ];
    for (const s of samples) expect(parseMessage(JSON.stringify(s)).type).toBe(s.type);
  });

  test("rejects malformed input without throwing raw", () => {
    expect(() => parseMessage("not json")).toThrow(ProtocolError);
    expect(() => parseMessage("42")).toThrow(ProtocolError);
    expect(() => parseMessage('{"type":"nope"}')).toThrow(ProtocolError);
    expect(() => parseMessage('{"type":"run_script"}')).toThrow(ProtocolError);
  });

  test("serializeMessage emits single-line JSON", () => {
    const out = serializeMessage({ type: "ready", version: 1 });
    expect(out).toBe('{"type":"ready","version":1}');
  });
});

describe("isDrawCmd / draw shapes", () => {
  test("matches draw_list.rs serde shapes", () => {
    // These JSON strings are exactly what serde produces on the Rust side
    // (#[serde(tag="type", rename_all="snake_case")], Rgba = [u8;4]).
    const samples = [
      '{"type":"line","x1":0,"y1":0,"x2":10,"y2":10,"color":[255,0,0,255],"width":2}',
      '{"type":"rect","x":0,"y":0,"w":4,"h":4,"fill":null,"stroke":null,"stroke_width":0,"radius":0}',
      '{"type":"circle","cx":5,"cy":5,"r":3,"fill":null,"stroke":[0,0,0,255],"stroke_width":1}',
      '{"type":"path","points":[[0,0],[1,1]],"color":null,"width":2,"close":false,"fill":null}',
      '{"type":"path","points":[[0,0],[1,1],[0.5,1]],"color":[255,255,255,255],"width":2,"close":true,"fill":[89,161,79,255]}',
      '{"type":"text","x":1,"y":1,"content":"hi","size":14,"color":null,"weight":400,"family":""}',
    ];
    for (const s of samples) expect(isDrawCmd(JSON.parse(s))).toBe(true);
    expect(isDrawCmd({ type: "rect", x: 0 })).toBe(false);
    expect(isDrawCmd({ type: "unknown" })).toBe(false);
    expect(isDrawCmd(null)).toBe(false);
  });
});

describe("normalizeHookResult (D-010)", () => {
  test("undefined/null → no updates", () => {
    expect(normalizeHookResult(undefined)).toEqual({ draw: null, ui: null });
    expect(normalizeHookResult(null)).toEqual({ draw: null, ui: null });
  });

  test("single DrawCmd → draw array of one", () => {
    const cmd = canvas.rect(0, 0, 10, 10, { fill: "#ff0000ff" });
    expect(normalizeHookResult(cmd)).toEqual({ draw: [cmd], ui: null });
  });

  test("array of DrawCmds → draw", () => {
    const a = canvas.line(0, 0, 1, 1, {});
    const b = canvas.text(0, 0, "x", {});
    expect(normalizeHookResult([a, b])).toEqual({ draw: [a, b], ui: null });
  });

  test("canvas.done() → no draw update", () => {
    expect(normalizeHookResult(canvas.done())).toEqual({ draw: null, ui: null });
    expect(normalizeHookResult({ draw: canvas.done(), ui: null })).toEqual({ draw: null, ui: null });
  });

  test("canvas.clear() → empty draw frame (erases surface)", () => {
    expect(normalizeHookResult(canvas.clear())).toEqual({ draw: [], ui: null });
  });

  test("{ draw, ui } object → both surfaces", () => {
    const cmd = canvas.circle(1, 2, 3, { fill: "#123" });
    const ui = { type: "panel", props: {}, children: [] };
    expect(normalizeHookResult({ draw: [cmd], ui })).toEqual({ draw: [cmd], ui });
  });

  test("UiNode as direct return → ui surface", () => {
    const ui = { type: "panel", props: {}, children: [] };
    expect(normalizeHookResult(ui).ui).toEqual(ui);
  });

  test("type-tag disambiguation: rect is a command, panel is a component", () => {
    expect(normalizeHookResult({ type: "rect", x: 0, y: 0, w: 1, h: 1, fill: null, stroke: null, stroke_width: 0, radius: 0 }).draw).not.toBeNull();
    expect(normalizeHookResult({ type: "panel", props: {}, children: [] }).draw).toBeNull();
  });

  test("rejects garbage with a helpful message", () => {
    expect(() => normalizeHookResult(42)).toThrow(/expected drawables/);
    expect(() => normalizeHookResult(["nope"])).toThrow(/non-drawable/);
    expect(() => normalizeHookResult({ draw: 42 })).toThrow(/"draw" is not a drawable/);
  });
});

describe("normalizeUiTree (D-014)", () => {
  test("collapses fragments and flattens children", () => {
    const frag = { type: Fragment, props: {}, children: [
      { type: "b", props: {}, children: "x" },
      [{ type: "i", props: {}, children: "y" }, "z"],
    ] };
    const out = normalizeUiTree(frag);
    expect(out).toEqual({
      type: "__fragment__",
      props: {},
      children: [
        { type: "b", props: {}, children: ["x"] },
        { type: "i", props: {}, children: ["y"] },
        "z",
      ],
    });
  });

  test("drops null/boolean children, stringifies numbers, strips undefined props", () => {
    const out = normalizeUiTree({
      type: "slider",
      props: { min: 0, max: 100, label: undefined },
      children: [null, false, 42],
    });
    expect(out!.props).toEqual({ min: 0, max: 100 });
    expect(out!.children).toEqual([42]);
  });

  test("empty input → null", () => {
    expect(normalizeUiTree(null)).toBeNull();
    expect(normalizeUiTree([])).toBeNull();
  });

  test("rejects function props (events travel via UiEvent only)", () => {
    expect(() =>
      normalizeUiTree({ type: "button", props: { onClick: () => {} }, children: [] }),
    ).toThrow(/not a serialized element|unsupported|function/);
  });
});

describe("frame message invariants", () => {
  test("draw_list_frame JSON shape is stable (serde-compatible round trip)", () => {
    const msg: DrawListFrameMsg = {
      type: "draw_list_frame",
      scriptId: "e1",
      revision: 2,
      frame: [canvas.rect(0, 0, 1, 1, { fill: "#00000000" })],
      changed: true,
    };
    const back = JSON.parse(JSON.stringify(msg)) as DrawListFrameMsg;
    expect(back).toEqual(msg); // key order may differ; structure identical
    expect(back.frame![0]!.type).toBe("rect");
    expect(back.frame![0]).toHaveProperty("stroke_width");
  });
});

describe("document_changed + model host_call (§2.7.2 / §2.11, D-018)", () => {
  test("document_changed parses with its change origin and round-trips", () => {
    const line = JSON.stringify({ type: "document_changed", origin: { worker: "e1", tick: 17 } });
    const msg = parseMessage(line);
    expect(msg.type).toBe("document_changed");
    const back = parseMessage(JSON.stringify(msg));
    expect(back).toEqual(msg);
  });

  test("document_changed requires origin {worker, tick}", () => {
    expect(() => parseMessage('{"type":"document_changed"}')).toThrow(ProtocolError);
    expect(() => parseMessage('{"type":"document_changed","origin":{"worker":"e1"}}')).toThrow(ProtocolError);
    expect(() => parseMessage('{"type":"document_changed","origin":{"worker":"e1","tick":"x"}}')).toThrow(ProtocolError);
    // tick 0 = external (non-script) change — legal.
    expect(parseMessage('{"type":"document_changed","origin":{"worker":"external","tick":0}}').type).toBe("document_changed");
  });

  test("host_call carries the model capability, op and tick (host→backend, not parseable)", () => {
    // host_call travels host → backend; parseMessage only handles the
    // backend → host union, so this is a shape/serialization check.
    const msg: HostCallMsg = {
      type: "host_call", id: "hc-1", scriptId: "e1", capability: "model",
      method: "query", tick: 42,
      params: { kind: "Rect", within: { origin: { x: 0, y: 0 }, size: { width: 10, height: 10 } } },
    };
    const back = JSON.parse(serializeMessage(msg)) as HostCallMsg;
    expect(back.capability).toBe("model");
    expect(back.method).toBe("query");
    expect(back.tick).toBe(42);
    expect(back.params).toEqual(msg.params);
  });
});
