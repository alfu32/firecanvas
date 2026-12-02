// Declarations, periodic refresh, timers and slots (D-028, PROTOCOL §2.13),
// verified through a real host with real Bun Workers.

import { boot, run } from "./declare.harness.ts";
import { describe, expect, test } from "bun:test";
import { xml } from "../src/xml.ts";

describe("object declarations", () => {
  test("top level is prototype scope, onCreate is instance scope, defaults reach the first draw", async () => {
    const { host, col } = boot();
    run(host, "d1", `
      $TEXT("title", "Title", "Revenue");
      $CONSTRUCTION("box", "radius");
      export function onCreate({ properties, hotspots }) {
        $NUMBER("value", "Value", 7);
        $HOTSPOT([10, 20], "radius", "Radius", $HOTSPOT_SHAPE_DIAMOND, "#112233");
        return canvas.text(0, 0, properties.title + " " + properties.value + " " + hotspots.radius.current.join(","));
      }
      import { canvas } from "firecanvas";
    `);
    const frame = await col.draw("d1");
    expect((frame[0] as { content: string }).content).toBe("Revenue 7 10,20");
    const decl = col.last("declarations", "d1");
    expect(decl.construction).toEqual({ base: "box", steps: ["radius"] });
    expect(decl.declarations).toMatchObject([
      { type: "property", key: "title", scope: "prototype", kind: "text" },
      { type: "property", key: "value", scope: "instance", kind: "number", default: 7 },
      { type: "hotspot", key: "radius", scope: "instance", shape: "diamond", color: [17, 34, 51, 255] },
    ]);
    await host.shutdown();
  });

  test("values from the backend win over declared defaults", async () => {
    const { host, col } = boot();
    run(host, "d2", `
      import { canvas } from "firecanvas";
      $NUMBER("n", "N", 1);
      export const onCreate = ({ properties }) => canvas.text(0, 0, String(properties.n));
    `, { properties: { n: 42 } });
    expect(((await col.draw("d2"))[0] as { content: string }).content).toBe("42");
    await host.shutdown();
  });

  test("declaring inside onUpdate and duplicate ids are errors", async () => {
    const { host, col } = boot();
    run(host, "d3", `$TEXT("a"); export function onCreate() { $TEXT("a"); }`);
    expect((await col.error("d3")).message).toContain("duplicate id 'a'");
    run(host, "d4", `export function onCreate() {} export function onUpdate() { $NUMBER("n"); }`);
    await Bun.sleep(150);
    run(host, "d4", `export function onCreate() {} export function onUpdate() { $NUMBER("n"); }`);
    expect((await col.error("d4")).message).toContain("only allowed at the top level");
    await host.shutdown();
  });

  test("$REFRESH redraws on its own and stops with the instance", async () => {
    const { host, col } = boot();
    run(host, "clock", `
      import { canvas } from "firecanvas";
      $REFRESH(60);
      let n = 0;
      export const onCreate = () => canvas.text(0, 0, String(n++));
      export const onUpdate = onCreate;
    `);
    await col.until(() => col.frames("clock").length >= 4);
    host.handleMessage({ type: "stop_script", scriptId: "clock" });
    const after = col.frames("clock").length;
    await Bun.sleep(200);
    expect(col.frames("clock").length).toBe(after);
    await host.shutdown();
  });

  test("setInterval + refresh() attributes to the instance that started it, and is cleared on stop", async () => {
    const { host, col } = boot();
    const source = `
      import { canvas } from "firecanvas";
      export class Ticker {
        n = 0;
        onCreate() { setInterval(() => refresh(), 60); return canvas.text(0, 0, "0"); }
        onUpdate() { return canvas.text(0, 0, String(++this.n)); }
      }
    `;
    run(host, "a", source);
    run(host, "b", source);
    await col.until(() => col.frames("a").length >= 3 && col.frames("b").length >= 3);
    host.handleMessage({ type: "stop_script", scriptId: "a" });
    const [a, b] = [col.frames("a").length, col.frames("b").length];
    await col.until(() => col.frames("b").length >= b + 3);
    expect(col.frames("a").length).toBe(a);
    await host.shutdown();
  });

  test("inputs are read from the backend and changed outputs are reported once", async () => {
    const { host, col } = boot();
    const source = `
      $INPUT("x", "X", 2);
      $OUTPUT("double", "Double", 0);
      export const onCreate = ({ inputs, outputs }) => { outputs.double = inputs.x * 2; };
      export const onUpdate = onCreate;
    `;
    run(host, "s", source);
    await col.until(() => col.messages("outputs", "s").length === 1);
    expect(col.last("outputs", "s").values).toEqual({ double: 4 });
    run(host, "s", source, { inputs: { x: 2 } });
    await Bun.sleep(150);
    expect(col.messages("outputs", "s").length).toBe(1);
    run(host, "s", source, { inputs: { x: 5 } });
    await col.until(() => col.messages("outputs", "s").length === 2);
    expect(col.last("outputs", "s").values).toEqual({ double: 10 });
    await host.shutdown();
  });

  test("a host call longer than the tick budget does not kill the script", async () => {
    const { host, col } = boot({ budgetMs: 100, answer: { delayMs: 300, result: { status: 200, body: '{"v":3}' } } });
    run(host, "net", `
      import { canvas } from "firecanvas";
      export async function onCreate() {
        const data = await (await fetch("https://example.invalid/data")).json();
        return canvas.text(0, 0, String(data.v));
      }
    `);
    expect(((await col.draw("net"))[0] as { content: string }).content).toBe("3");
    expect(col.messages("error", "net")).toHaveLength(0);
    await host.shutdown();
  });
});

describe("$REFERENCE", () => {
  test("declares text that says what it names; an unknown target is an error", async () => {
    const { host, col } = boot();
    run(host, "1", `export function onCreate() { $REFERENCE("key", "apikey", "API key"); return []; }`);
    await col.until(() => col.messages("declarations", "1").length > 0);
    expect(col.last("declarations", "1").declarations[0]).toMatchObject({ key: "key", kind: "text", reference: "apikey", default: "" });
    run(host, "2", `export function onCreate() { $REFERENCE("key", "password"); return []; }`);
    expect((await col.error("2")).message).toContain("the target is one of");
    host.shutdown?.();
  });
});

describe("$PATH", () => {
  test("declares a path with its extensions; an unknown target is an error", async () => {
    const { host, col } = boot();
    run(host, "p1", `export function onCreate() { $PATH("file", "file", "File", [".csv", "*.tsv"]); return []; }`);
    await col.until(() => col.messages("declarations", "p1").length > 0);
    expect(col.last("declarations", "p1").declarations[0]).toMatchObject({ kind: "text", reference: "file", extensions: ["csv", "tsv"] });
    run(host, "p2", `export function onCreate() { $PATH("x", "url"); return []; }`);
    expect((await col.error("p2")).message).toContain("the target is one of");
    await host.shutdown();
  });
});

describe("document_changed", () => {
  test("instances named in skip are not run again", async () => {
    const { host, col } = boot();
    const source = `
      import { canvas } from "firecanvas";
      export class C { n = 0; onCreate() { return canvas.text(0, 0, "0"); } onUpdate() { return canvas.text(0, 0, String(++this.n)); } }
    `;
    run(host, "a", source);
    run(host, "b", source);
    await col.until(() => col.frames("a").length === 1 && col.frames("b").length === 1);
    host.handleMessage({ type: "document_changed", origin: { worker: "external", tick: 0 }, skip: ["a"] });
    await col.until(() => col.frames("b").length === 2);
    await Bun.sleep(100);
    expect(col.frames("a").length).toBe(1);
    await host.shutdown();
  });
});

describe("xml.parse", () => {
  test("elements, attributes, entities and CDATA", () => {
    const root = xml.parse(`<?xml version="1.0"?><!-- c --><r a="1 &amp; 2"><i>x</i><i><![CDATA[<y>]]></i><e/></r>`);
    expect(root.attributes.a).toBe("1 & 2");
    expect(xml.findAll(root, "i").map((i) => i.text)).toEqual(["x", "<y>"]);
    expect(root.children).toHaveLength(3);
  });

  test("malformed documents throw", () => {
    expect(() => xml.parse("<a><b></a>")).toThrow("does not close");
    expect(() => xml.parse("<a>")).toThrow("is not closed");
    expect(() => xml.parse("plain")).toThrow();
  });
});

