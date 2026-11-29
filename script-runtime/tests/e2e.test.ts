// End-to-end: sample scripts through the real host + real per-class workers.
// Covers TASKS 6.1–6.6 behaviors: run_script lifecycle, drawable-returning
// hooks (D-010), diff/repaint skip, JSX UI frames (D-014), timers + refresh
// (D-006), per-tick budget (runaway kill), host_call bridging, shutdown.

import { describe, expect, test } from "bun:test";
import { ScriptHost } from "../src/host.ts";
import type { DrawListFrameMsg, ErrorMessage, HostCallMsg, HostMessage, UiFrameMsg } from "../src/protocol.ts";
import { readFile } from "node:fs/promises";

class Collector {
  messages: HostMessage[] = [];
  private waiters: Array<{ pred: (m: HostMessage[]) => boolean; resolve: () => void }> = [];

  constructor(private host: ScriptHost) {}

  push = (m: HostMessage): void => {
    this.messages.push(m);
    // Bridge host_calls straight back for tests that stub the Rust side,
    // with a capability-appropriate canned result.
    if (m.type === "host_call") {
      const call = m as HostCallMsg;
      const result =
        call.capability === "db"
          ? { columns: ["a"], rows: [{ a: 1 }] }
          : call.capability === "fs"
            ? true
            : call.capability === "model"
              ? [] // model.query default; ops tests live in model.test.ts
              : { status: 200, statusText: "OK", headers: {}, body: "{}" };
      this.host.handleMessage({ type: "host_call_result", id: call.id, ok: true, result } as never);
    }
    this.wake();
  };

  private wake(): void {
    const due = this.waiters.filter((w) => w.pred(this.messages));
    this.waiters = this.waiters.filter((w) => !w.pred(this.messages));
    for (const w of due) w.resolve();
  }

  async waitFor(pred: (m: HostMessage[]) => boolean, timeoutMs = 5000): Promise<void> {
    if (pred(this.messages)) return;
    // Resolve (not reject) on timeout: a rejection after bun has moved past a
    // timed-out test lands as "Unhandled error between tests". Letting the
    // test continue makes the following expect() report the actual state.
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
}

function makeHost(opts: { budgetMs?: number } = {}): { host: ScriptHost; col: Collector } {
  const host = new ScriptHost({ budgetMs: opts.budgetMs ?? 1000 });
  const col = new Collector(host);
  // Re-route the host's send into the collector (host sends via this.send).
  (host as unknown as { send: (m: HostMessage) => void }).send = col.push;
  return { host, col };
}

const runScript = (over: Partial<Parameters<ScriptHost["handleMessage"]>[0]>) =>
  ({
    type: "run_script",
    scriptId: "e1",
    classKey: "cls",
    width: 400,
    height: 300,
    data: {},
    init: {},
    self: {},
    ...over,
  }) as never;

const CLASS_SCRIPT = `
import { canvas } from "firecanvas";
export default class Counter {
  created = 0;
  onCreate(args) {
    this.created++;
    return [canvas.rect(0, 0, args.width, args.height, { fill: "#1e222aff", radius: 8 }),
            canvas.text(10, 20, "created=" + this.created, { size: 14 })];
  }
  onUpdate(args) {
    return [canvas.text(10, 20, "data=" + JSON.stringify(args.data))];
  }
}
`;

describe("e2e: host + workers", () => {
  test("class script: onCreate returns drawables → first DrawListFrame", async () => {
    const { host, col } = makeHost();
    host.handleMessage(runScript({ classKey: "counter", source: CLASS_SCRIPT }));
    await col.waitFor((ms) => ms.some((m) => m.type === "draw_list_frame"));
    const frame = col.frames("e1")[0]!;
    expect(frame.revision).toBe(1);
    expect(frame.changed).toBe(false); // first frame
    expect(frame.frame![0]!.type).toBe("rect");
    expect(frame.frame![1]).toMatchObject({ type: "text", content: "created=1" });
    await host.shutdown();
  });

  test("onUpdate on repeat run_script; identical output skips repaint (D-010)", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate(args) { return [canvas.text(0, 0, "v" + args.data.n)]; }
      export function onUpdate(args) { return [canvas.text(0, 0, "v" + args.data.n)]; }
    `;
    host.handleMessage(runScript({ classKey: "fn", source: src, data: { n: 1 } }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    // Repeat with the SAME data → onUpdate emits an identical frame → skipped.
    host.handleMessage(runScript({ classKey: "fn", data: { n: 1 } }));
    await new Promise((r) => setTimeout(r, 100));
    expect(col.frames("e1").length).toBe(1);
    // Different data → new changed frame.
    host.handleMessage(runScript({ classKey: "fn", data: { n: 2 } }));
    await col.waitFor((ms) => col.frames("e1").length === 2);
    const second = col.frames("e1")[1]!;
    expect(second.changed).toBe(true);
    expect(second.revision).toBe(2);
    expect(second.frame![0]).toMatchObject({ content: "v2" });
    await host.shutdown();
  });

  test("class instance state persists across onUpdate calls (this.*)", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export default class S {
        ticks = 0;
        onCreate() { this.ticks++; return [canvas.text(0, 0, "t" + this.ticks)]; }
        onUpdate() { this.ticks++; return [canvas.text(0, 0, "t" + this.ticks)]; }
      }
    `;
    host.handleMessage(runScript({ classKey: "state", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1); // onCreate → t1
    host.handleMessage(runScript({ classKey: "state", data: {} }));
    await col.waitFor((ms) => col.frames("e1").length === 2);
    host.handleMessage(runScript({ classKey: "state", data: {} }));
    await col.waitFor((ms) => col.frames("e1").length === 3);
    const last = col.frames("e1")[2]!.frame![0] as { content: string };
    expect(last.content).toBe("t3");
    await host.shutdown();
  });

  test("onUiInit fires once after onCreate; ui_event → onUiChanged (D-014)", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      let last = null;
      export function onUiInit(args) {
        return <panel title="P"><slider key="t" min={0} max={10} value={5} /></panel>;
      }
      export function onUiChanged(args) {
        last = args.changed;
        return { draw: [canvas.text(0, 0, args.changed.key + "=" + args.changed.value)], ui: null };
      }
      export function onCreate() { return []; }
    `;
    host.handleMessage(runScript({ classKey: "jsx-ui", source: src }));
    await col.waitFor((ms) => ms.some((m) => m.type === "ui_frame"));
    const ui = col.messages.find((m): m is UiFrameMsg => m.type === "ui_frame")!;
    expect(ui.placement).toBe("inspector");
    expect(ui.ui!.type).toBe("panel");
    const slider = ui.ui!.children[0] as { type: string; props: Record<string, unknown> };
    expect(slider.type).toBe("slider");
    expect(slider.props.key).toBe("t");

    host.handleMessage({ type: "ui_event", scriptId: "e1", key: "t", component: "slider", value: 8, ui: { t: 8 } } as never);
    // onCreate already emitted an empty frame; the onUiChanged frame is #2.
    await col.waitFor((ms) => col.frames("e1").length === 2);
    expect(col.frames("e1")[1]!.frame![0]).toMatchObject({ content: "t=8" });
    await host.shutdown();
  });

  test("timers + refresh(): script schedules its own update (D-006)", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      let n = 0;
      export function onCreate(args) {
        setTimeout(() => args.refresh(), 30);
        return [canvas.text(0, 0, "v0")];
      }
      export function onUpdate() {
        n++;
        return [canvas.text(0, 0, "v" + n)];
      }
    `;
    host.handleMessage(runScript({ classKey: "timer", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 2);
    expect(col.frames("e1")[1]!.frame![0]).toMatchObject({ content: "v1" });
    await host.shutdown();
  });

  test("template with JSX runs end-to-end (chart.ts → draw + ui frames)", async () => {
    const { host, col } = makeHost();
    const source = await readFile(new URL("../templates/chart.ts", import.meta.url), "utf8");
    host.handleMessage(runScript({ classKey: "tpl-chart", source }));
    await col.waitFor((ms) => ms.some((m) => m.type === "ui_frame"));
    const drawFrames = col.frames("e1");
    expect(drawFrames.length).toBeGreaterThanOrEqual(1);
    // chart template draws with the graph API → path marks present.
    expect(drawFrames[0]!.frame!.some((c) => c.type === "path")).toBe(true);
    const ui = col.messages.find((m): m is UiFrameMsg => m.type === "ui_frame")!;
    expect(ui.ui!.type).toBe("panel");
    await host.shutdown();
  });

  test("runaway loop is killed by the per-tick budget (error, process survives)", async () => {
    const { host, col } = makeHost({ budgetMs: 150 });
    host.handleMessage(runScript({ classKey: "runaway", source: `export function onCreate() { while (true) {} }` }));
    await col.waitFor((ms) => ms.some((m) => m.type === "error" && (m as ErrorMessage).kind === "timeout"), 3000);
    const err = col.errors().find((e) => e.kind === "timeout")!;
    expect(err.scriptId).toBe("e1");
    // The host survives: a fresh class still runs after the kill.
    host.handleMessage(runScript({ scriptId: "e2", classKey: "after", source: `import { canvas } from "firecanvas"; export function onCreate(a) { return [canvas.text(0,0,"alive")]; }` }));
    await col.waitFor((ms) => col.frames("e2").length === 1);
    await host.shutdown();
  }, 15000);

  test("host_call bridges to the backend and back (typed stubs)", async () => {
    const host = new ScriptHost({ budgetMs: 2000 });
    const col: HostMessage[] = [];
    host["send"] = (m) => {
      col.push(m);
      // Test-side Rust stand-in: answer each capability with a canned result.
      if (m.type === "host_call") {
        const call = m as HostCallMsg;
        const result =
          call.capability === "db"
            ? { columns: ["a"], rows: [{ a: 1 }] }
            : call.capability === "fs"
              ? true
              : { status: 200, statusText: "OK", headers: {}, body: '{"msg":"hey"}' };
        host.handleMessage({ type: "host_call_result", id: call.id, ok: true, result } as never);
      }
    };
    const src = `
      import { canvas, http, db, fs } from "firecanvas";
      export default class Net {
        async onCreate() {
          const res = await http.fetch("https://example.test/api");
          const body = await res.json();
          const q = await db.query("sales", "SELECT 1");
          const has = await fs.exists("x");
          return [canvas.text(0, 0, body.msg + "/" + q.columns.length + "/" + has)];
        }
      }
    `;
    host.handleMessage(runScript({ scriptId: "e9", classKey: "net", source: src }));
    await new Promise<void>((resolve, reject) => {
      const t = setTimeout(() => reject(new Error("host_call test timeout")), 5000);
      const check = () => {
        const f = col.find((m): m is DrawListFrameMsg => m.type === "draw_list_frame" && m.scriptId === "e9");
        if (f) {
          clearTimeout(t);
          resolve();
        } else setTimeout(check, 20);
      };
      check();
    });
    const frame = col.find((m): m is DrawListFrameMsg => m.type === "draw_list_frame" && m.scriptId === "e9")!;
    expect(frame.frame![0]).toMatchObject({ content: "hey/1/true" });
    // The backend saw typed host_calls for each capability, attributed to e9.
    const calls = col.filter((m): m is HostCallMsg => m.type === "host_call");
    expect(calls.map((c) => `${c.capability}.${c.method}`).sort()).toEqual(["db.query", "fs.exists", "http.fetch"]);
    expect(calls.every((c) => c.scriptId === "e9")).toBe(true);
    await host.shutdown();
  }, 10000);

  test("script error → error message, previous frame kept, process survives", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      export function onCreate() { return [canvas.text(0, 0, "ok")]; }
      export function onUpdate() { throw new Error("boom"); }
    `;
    host.handleMessage(runScript({ classKey: "throws", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    host.handleMessage(runScript({ classKey: "throws", data: { n: 2 } }));
    await col.waitFor((ms) => col.errors().some((e) => e.kind === "script" && e.message.includes("boom")));
    expect(col.frames("e1").length).toBe(1); // previous frame kept
    await host.shutdown();
  });

  test("one run at a time: updates during a slow run become one further run", async () => {
    const { host, col } = makeHost();
    const src = `
      import { canvas } from "firecanvas";
      let runs = 0, active = 0, overlap = false;
      export async function onUpdate(args) {
        runs += 1; active += 1; overlap ||= active > 1;
        await new Promise((r) => setTimeout(r, args.data.wait));
        active -= 1;
        return [canvas.text(0, 0, [runs, args.data.n, overlap].join("/"))];
      }
      export function onCreate() { return [canvas.text(0, 0, "created")]; }
    `;
    host.handleMessage(runScript({ classKey: "slow", source: src, data: { n: 0, wait: 0 } }));
    await col.waitFor(() => col.frames("e1").length === 1);
    await new Promise((r) => setTimeout(r, 50)); // the panel hook after onCreate
    host.handleMessage(runScript({ classKey: "slow", data: { n: 1, wait: 80 } }));
    // three more while the first is still waiting; the later ones are quicker
    for (const n of [2, 3, 4]) host.handleMessage(runScript({ classKey: "slow", data: { n, wait: 1 } }));
    await col.waitFor(() => col.frames("e1").length === 3);
    await new Promise((r) => setTimeout(r, 60));
    const shown = col.frames("e1").map((f) => (f.frame![0] as { content: string }).content);
    expect(shown).toEqual(["created", "1/1/false", "2/4/false"]);
    await host.shutdown();
  });

  test("an error names its script and line, and a later success ends it", async () => {
    const { host, col } = makeHost();
    const src = [
      'import { canvas } from "firecanvas";',
      "// a comment the line numbers must survive",
      "export function onCreate() { return [canvas.text(0, 0, \"ok\")]; }",
      "export function onUpdate(args) {",
      "  if (args.data.n === 2) throw new Error(\"boom\");",
      "  return [canvas.text(0, 0, \"ok\")];",
      "}",
    ].join("\n");
    host.handleMessage(runScript({ classKey: "lines", source: src }));
    await col.waitFor(() => col.frames("e1").length === 1);
    host.handleMessage(runScript({ classKey: "lines", data: { n: 2 } }));
    await col.waitFor(() => col.errors().length === 1);
    expect(col.errors()[0]).toMatchObject({ scriptId: "e1", kind: "script" });
    expect(col.errors()[0]!.detail!.startsWith("at 5:")).toBe(true);
    // the same drawing as before is still sent, flagged as the recovery
    host.handleMessage(runScript({ classKey: "lines", data: { n: 3 } }));
    await col.waitFor(() => col.frames("e1").length === 2);
    expect(col.frames("e1")[1]).toMatchObject({ recovered: true });
    await host.shutdown();
  });

  test("a syntax error names its script and line", async () => {
    const { host, col } = makeHost();
    host.handleMessage(runScript({ classKey: "syntax", source: "export function onCreate() {}\nconst x = (;\n" }));
    await col.waitFor(() => col.errors().length >= 1);
    expect(col.errors()[0]).toMatchObject({ scriptId: "e1" });
    expect(col.errors()[0]!.detail!.startsWith("at 2:")).toBe(true);
    await host.shutdown();
  });

  test("all seven built-in templates run end-to-end (D-012)", async () => {
    const { host, col } = makeHost();
    for (const tpl of ["blank", "chart", "table", "kpi-card", "data-panel", "hotspot-operator", "nested-composition"]) {
      const source = await readFile(new URL(`../templates/${tpl}.ts`, import.meta.url), "utf8");
      const start = col.messages.length;
      host.handleMessage(runScript({ scriptId: `tpl-${tpl}`, classKey: `tpl-${tpl}`, source }));
      // Each template must produce a draw frame (and, except blank, a UI
      // panel) — or an error — on its own.
      await col.waitFor(
        (ms) =>
          ms.slice(start).some((m) => m.type === "error") ||
          (ms.slice(start).some((m) => m.type === "draw_list_frame") &&
            (tpl === "blank" || ms.slice(start).some((m) => m.type === "ui_frame"))),
        8000,
      );
      const errs = col.messages.slice(start).filter((m): m is ErrorMessage => m.type === "error");
      const frames = col.messages.slice(start).filter((m): m is DrawListFrameMsg => m.type === "draw_list_frame");
      expect(errs, `template ${tpl} loads and runs without errors`).toEqual([]);
      expect(frames.length, `template ${tpl} produced a draw frame`).toBeGreaterThanOrEqual(1);
      if (tpl !== "blank") {
        const ui = col.messages.slice(start).find((m): m is UiFrameMsg => m.type === "ui_frame");
        expect(ui, `template ${tpl} has a component UI panel`).toBeDefined();
        expect(ui!.ui!.type).toBe("panel");
      }
    }
    await host.shutdown();
  }, 30000);

  test("worker crash recovery: instances dropped, re-place with fresh source", async () => {
    const { host, col } = makeHost({ budgetMs: 150 });
    host.handleMessage(runScript({ classKey: "recov", source: `export function onCreate() { while (true) {} }` }));
    await col.waitFor((ms) => ms.some((m) => m.type === "error" && (m as ErrorMessage).kind === "timeout"), 3000);
    expect(host.instanceCount()).toBe(0); // killed worker's instances dropped
    // Source-less dispatch for an unknown class fails cleanly…
    host.handleMessage(runScript({ scriptId: "e2", classKey: "never-seen" }));
    await col.waitFor((ms) => ms.some((m) => m.type === "error" && String((m as ErrorMessage).message).includes("no source")), 3000);
    // …and the same class remounts with corrected source (fresh onCreate).
    host.handleMessage(runScript({
      classKey: "recov",
      source: `import { canvas } from "firecanvas";\nexport function onCreate(a) { return [canvas.text(0, 0, "recovered")]; }`,
    }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    expect(col.frames("e1")[0]!.frame![0]).toMatchObject({ content: "recovered" });
    await host.shutdown();
  }, 15000);

  test("stop_script: instance dropped; worker terminated when last instance gone (D-017b)", async () => {
    const { host, col } = makeHost();
    const src = CLASS_SCRIPT;
    // Two instances of the SAME class share one worker.
    host.handleMessage(runScript({ classKey: "life", source: src }));
    await col.waitFor((ms) => col.frames("e1").length === 1);
    host.handleMessage(runScript({ scriptId: "e2", classKey: "life", data: {} }));
    await col.waitFor((ms) => col.frames("e2").length === 1);
    const workerCount = () => (host as unknown as { workers: Map<string, unknown> }).workers.size;
    expect(workerCount()).toBe(1);

    // Stopping the FIRST instance keeps the worker (sibling remains).
    host.handleMessage({ type: "stop_script", scriptId: "e1" });
    await new Promise((r) => setTimeout(r, 50));
    expect(host.instanceCount()).toBe(1);
    expect(workerCount()).toBe(1);

    // Stopping the LAST instance terminates the worker (terminate-on-empty).
    host.handleMessage({ type: "stop_script", scriptId: "e2" });
    await new Promise((r) => setTimeout(r, 50));
    expect(host.instanceCount()).toBe(0);
    expect(workerCount()).toBe(0);

    // Re-placement re-boots the worker from the source cache — onCreate again.
    host.handleMessage(runScript({ scriptId: "e3", classKey: "life", data: {} }));
    await col.waitFor((ms) => col.frames("e3").length === 1);
    expect(col.frames("e3")[0]!.frame![1]).toMatchObject({ content: "created=1" }); // fresh instance
    host.handleMessage({ type: "shutdown" });
    await new Promise((r) => setTimeout(r, 50));
  });
});
