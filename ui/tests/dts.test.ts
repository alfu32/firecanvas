// `firecanvas.d.ts` is what the editor completes from: every injected name
// must be declared there, and scripts written against it must type-check.

import { describe, expect, test } from "bun:test";
import ts from "typescript";

import { canvas } from "../../script-runtime/src/canvas";
import { ai, mail, db, fs, http, xml } from "../../script-runtime/src/bridge";
import { declarationGlobals } from "../../script-runtime/src/declare";
import { graph } from "../../script-runtime/src/graph";
import { model } from "../../script-runtime/src/model";
import { scriptTypes } from "../src/uirender/scriptTypes";

const root = new URL("../../script-runtime/", import.meta.url).pathname;

function diagnose(source: string, lib = ""): string[] {
  // the editor adds an object's interface as a second, global declaration file
  const files: Record<string, string> = { "/sample.ts": source, "/object.d.ts": lib };
  const options: ts.CompilerOptions = {
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.ESNext,
    lib: ["lib.es2022.d.ts"],
    strict: false,
    noEmit: true,
    types: [],
  };
  const host = ts.createCompilerHost(options);
  const read = host.getSourceFile.bind(host);
  host.getSourceFile = (name, version, ...rest) =>
    name in files ? ts.createSourceFile(name, files[name], version) : read(name, version, ...rest);
  const exists = host.fileExists.bind(host);
  host.fileExists = (name) => name in files || exists(name);
  const program = ts.createProgram([`${root}firecanvas.d.ts`, ...Object.keys(files)], options, host);
  return ts
    .getPreEmitDiagnostics(program)
    .map((d) => `${d.file?.fileName.split("/").pop()}: ${ts.flattenDiagnosticMessageText(d.messageText, "\n")}`);
}

describe("firecanvas.d.ts", () => {
  test("declares every injected global and member", () => {
    const members = { ai, mail, canvas, graph, db, fs, http, xml, model };
    const uses = [
      ...Object.keys(declarationGlobals).map((name) => `void ${name};`),
      ...Object.entries(members).flatMap(([api, value]) => Object.keys(value).map((key) => `void args.${api}.${key};`)),
      "void [fetch, refresh, xml, setTimeout, setInterval, clearTimeout, clearInterval];",
    ];
    expect(diagnose(`export function onCreate(args: HookArgs) {\n${uses.join("\n")}\n}`)).toEqual([]);
  });

  test("declares every field of the hook argument", async () => {
    const worker = await Bun.file(`${root}src/worker.ts`).text();
    const body = worker.slice(worker.indexOf("function makeArgs("), worker.indexOf("async function dispatchHook"));
    const fields = [...body.matchAll(/^ {4}([a-z]+)(?::|,)/gm)].map((m) => m[1]);
    expect(fields.length).toBeGreaterThan(18);
    expect(diagnose(`export const use = (args: HookArgs) => [${fields.map((f) => `args.${f}`)}, args.changed, args.ui];`)).toEqual([]);
  });

  test("an object's declared names are typed", () => {
    const declared = scriptTypes({
      properties: [
        { key: "width", label: "Width */ x", kind: "number", default: 1, scope: "Instance" },
        { key: "mode", label: "Mode", kind: "enum", default: "a", scope: "Instance", options: ["a", "b"] },
      ],
      hotspots: [{ key: "tail", label: "Tail", reference: [0, 0], mode: "Instance" }],
      slots: [{ key: "total", label: "Total", direction: "output", scope: "Instance", default: null }],
    });
    const use = (body: string) => diagnose(`export const f = (args: HookArgs) => { ${body} };`, declared);
    expect(use("const n: number = args.properties.width; args.outputs.total = n; args.hotspots.tail.current; args.properties.other;")).toEqual([]);
    expect(use('args.properties.mode === "c";').join()).toContain("no overlap");
  });

  test("a typical object script type-checks, and mistakes are reported", () => {
    const good = `
      import { canvas, type DrawCmd } from "firecanvas";
      $REFRESH(1000);
      export async function onCreate(args: HookArgs): Promise<DrawCmd[]> {
        $NUMBER("n", "N", 1);
        $HOTSPOT([0, 0], "h", "H", $HOTSPOT_SHAPE_DIAMOND, "#ff0000", { anchor: [1, 0] });
        const rows = (await args.db.query("c", "select 1")).rows;
        const root = xml.parse(await (await fetch("http://x")).text());
        args.outputs.total = rows.length + root.children.length;
        return [canvas.text(0, 0, args.properties.n, { size: 12 }), ...args.graph.bar(rows, { xKey: "a", yKeys: "b" })];
      }`;
    expect(diagnose(good)).toEqual([]);
    expect(diagnose(`export const f = (args: HookArgs) => args.canvas.rectangle(0);`).join()).toContain("rectangle");
  });
});
