// The engine of exported web apps (D-049) and the page it goes into.

import { describe, expect, test } from "bun:test";

import type { PrototypeSummary } from "../src/types";
import { Engine, type AppData, type Services } from "../src/webapp/engine";
import { appData, buildPage } from "../src/webapp/page";
import { claudeText, csvRows, looksLikeHtml, shapeTable, webFetch, NO_CREDENTIALS } from "../src/webapp/services";

const proto = (id: number, source: string, extra: Partial<PrototypeSummary> = {}): PrototypeSummary => ({
  id, name: `p${id}`, source, drawing: [], properties: [], hotspots: [], slots: [], ...extra,
});
const slot = (key: string, direction: string) => ({ key, label: key, direction, scope: "Instance", default: null });

const source = proto(1, `import { canvas } from "firecanvas";
export function onCreate(args: HookArgs) {
  $NUMBER("size", "Size", 3);
  $OUTPUT("value", "Value");
  args.outputs.value = args.properties.size * 2;
  return [canvas.text(0, 0, "n " + args.properties.size)];
}
export function onUpdate(args: HookArgs) {
  args.outputs.value = args.properties.size * 2;
  return [canvas.text(0, 0, "n " + args.properties.size)];
}`, { slots: [slot("value", "output")], properties: [{ key: "size", label: "Size", kind: "number", default: 3, scope: "Instance" }] });

const sink = proto(2, `import { canvas } from "firecanvas";
async function draw(args) {
  const seen = (await args.memory.load()) ?? 0;
  if (args.inputs.in !== undefined) await args.memory.save(seen + 1);
  return [canvas.text(0, 0, "got " + args.inputs.in)];
}
export const onCreate = draw;
export const onUpdate = draw;`, { slots: [slot("in", "input")] });

const data = (): AppData => ({
  id: "t", name: "t", entities: [], prototypes: [source, sink],
  instances: [{ id: 10, prototype: 1 }, { id: 11, prototype: 2 }],
  links: [{ id: 1, from: { instance: 10, slot: "value" }, to: { instance: 11, slot: "in" } }],
});

function fake(): Services & { kept: Map<string, unknown> } {
  const kept = new Map<string, unknown>();
  const no = () => Promise.reject(new Error("not here"));
  return { kept, fetch: no, ai: no, parseTable: no, load: (k) => kept.get(k), save: (k, v) => void kept.set(k, v) };
}

const until = async (what: () => boolean) => {
  for (let i = 0; i < 200 && !what(); i++) await new Promise((r) => setTimeout(r, 5));
  expect(what()).toBe(true);
};
const text = (engine: Engine, id: number) => (engine.shown.get(id)?.draw[0] as { content?: string } | undefined)?.content;

describe("web app engine", () => {
  test("objects have the json helpers", async () => {
    const mapper = proto(3, `export function onCreate(args: HookArgs) {
  $OUTPUT("csv", "CSV");
  const m = args.json.map({ list: [{ a: { b: 1 } }, {}] }, "list", "B = a.b");
  args.outputs.csv = args.json.csv(m.rows, ["B"]);
  args.outputs.made = args.json.wrap('{"d":"{{input}}"}', args.json.compose("x.y = a", { a: 4 }).value).value;
  return [];
}`, { slots: [slot("csv", "output")] });
    const engine = new Engine({ ...data(), prototypes: [mapper], instances: [{ id: 20, prototype: 3 }], links: [] }, fake());
    engine.start();
    await until(() => engine.outputs(20).csv !== undefined);
    expect(engine.outputs(20).csv).toBe('B\n1\n""\n');
    expect(engine.outputs(20).made).toEqual({ d: { x: { y: 4 } } });
  });

  test("runs objects, follows links and keeps edits", async () => {
    const services = fake();
    const engine = new Engine(data(), services);
    engine.start();
    await until(() => text(engine, 11) === "got 6");
    engine.edit(10, "propertyValues", "size", 5);
    await until(() => text(engine, 11) === "got 10");
    expect(services.kept.get("memory:11")).toBeGreaterThan(0);
    engine.stop();
    const again = new Engine(data(), services);
    again.start();
    await until(() => text(again, 10) === "n 5");
    again.stop();
  });

  test("keeps saved results until there is something new", async () => {
    const d = data();
    d.prototypes[0] = proto(1, `export function onCreate(args) { args.outputs.value = null; return []; }
      export const onUpdate = onCreate;`, { slots: [slot("value", "output")] });
    d.instances[0] = { id: 10, prototype: 1, cache: { value: 42 } } as never;
    const engine = new Engine(d, fake());
    engine.start();
    await until(() => text(engine, 11) === "got 42");
    expect(engine.outputs(10).value).toBe(42);
    engine.edit(10, "propertyValues", "x", 1);
    await until(() => engine.outputs(10).value === null);
    engine.stop();
  });

  test("a report object gets a file of what is linked into it", async () => {
    const d = data();
    d.prototypes = [source, proto(2, `export async function onCreate(args) { return []; }
      export async function onUpdate(args) { return []; }`, { slots: [slot("in", "input")] }),
      proto(3, `export async function onCreate(args) { args.outputs.file = await args.report.make({ upstream: true }); return []; }`, { slots: [slot("in", "input"), slot("file", "output")] })];
    d.instances.push({ id: 12, prototype: 3 });
    d.links.push({ id: 2, from: { instance: 11, slot: "in" }, to: { instance: 12, slot: "in" } });
    const asked: unknown[] = [];
    const engine = new Engine(d, { ...fake(), report: async (asker, objects) => (asked.push([asker, objects.sort()]), { name: "r.pdf" }) });
    engine.start();
    await until(() => engine.outputs(12).file !== undefined);
    expect(asked[0]).toEqual([12, [10, 11]]);
    engine.stop();
  });

  test("shows saved snapshots and reports mistakes", async () => {
    const d = data();
    d.prototypes = [proto(1, "this is not code {"), { ...sink, snapshot: true }];
    d.instances[1] = { id: 11, prototype: 2, captured: { at: 1, draw: [{ type: "text", x: 0, y: 0, content: "saved" }], outputs: {} } } as never;
    const engine = new Engine(d, fake());
    engine.start();
    await until(() => !!engine.shown.get(10)?.error);
    expect(text(engine, 11)).toBe("saved");
    engine.stop();
  });
});

describe("web app services", () => {
  test("a key goes only to its host, and only when allowed", async () => {
    const credentials = () => ({ ...NO_CREDENTIALS, keys: { maps: { host: "maps.example", header: "x-key", key: "k" } } });
    const never = () => false;
    await expect(webFetch("https://other.example/", { apiKey: "maps" }, credentials, () => true)).rejects.toThrow("is for maps.example");
    await expect(webFetch("http://maps.example:443/", { apiKey: "maps" }, credentials, () => true)).rejects.toThrow("only sent over https");
    await expect(webFetch("https://maps.example/", { apiKey: "maps" }, credentials, never)).rejects.toThrow("permission required");
  });

  test("tells HTML tables from text", () => {
    for (const html of ["<table><tr></tr></table>", " <!DOCTYPE html><html>", "<div><table>"]) expect(looksLikeHtml(html)).toBe(true);
    for (const text of ["a,<table>", "<note>", "a;b"]) expect(looksLikeHtml(text)).toBe(false);
  });

  test("reads CSV and cited answers", () => {
    const table = shapeTable(csvRows('code;name\n007;"a;b"\n\n'), true, "csv");
    expect(table.rows).toEqual([{ code: "007", name: "a;b" }]);
    const page = { url: "https://e.example", title: "E" };
    expect(claudeText([{ type: "text", text: "look " }, { type: "web_search_tool_result" }, { type: "text", text: "yes", citations: [page, page] }])).toBe("yes\n\nSources:\n- E: https://e.example");
  });

  test("the page holds the data without connections or a way out of its scripts", () => {
    const snapshot = { document: { entities: [], instances: [], links: [], connections: [{ name: "secret-db" }], databases: [{ name: "kept-data", image: "U1FMaXRl" }] } } as never;
    const page = buildPage(appData(snapshot, [proto(1, "</script><script>alert(1)")], "<name>"), "run('</script>')");
    expect(page.startsWith("<!doctype html>")).toBe(true);
    expect(page).not.toContain("secret-db");
    expect(page).not.toContain("kept-data");
    expect(page).not.toContain("U1FMaXRl");
    expect(page.split("</script>")).toHaveLength(3);
    expect(page).toContain("<title>&#60;name&#62;</title>");
  });
});
