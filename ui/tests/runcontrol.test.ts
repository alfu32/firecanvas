// Title-bar Play / Stop (#139).

import { describe, expect, test } from "bun:test";

import { ActivityTracker, DONE_MS } from "../src/canvas/activity";
import { runControl } from "../src/canvas/runControl";
import { buildActionGroups, type ActionContext } from "../src/actions";

const set = (...ids: string[]) => new Set(ids);

describe("run controls", () => {
  test("play runs the selected runnable boxes, else all, else is disabled", () => {
    const base = { runnable: set("1", "2", "3"), busy: set() };
    expect(runControl({ ...base, selected: set("2") }).play).toMatchObject({ command: "instance.run_selected", disabled: false });
    expect(runControl({ ...base, selected: set("9") }).play).toMatchObject({ command: "instance.run_all", disabled: false });
    expect(runControl({ ...base, selected: set() }).play.title).toContain("all 3");
    expect(runControl({ runnable: set(), selected: set(), busy: set() }).play.disabled).toBe(true);
  });

  test("stop is enabled only while something is busy, selected first", () => {
    const idle = runControl({ runnable: set("1"), selected: set("1"), busy: set() });
    expect(idle.stop.disabled).toBe(true);
    expect(runControl({ runnable: set("1"), selected: set("1"), busy: set("1") }).stop).toMatchObject({ command: "instance.stop", disabled: false });
    const other = runControl({ runnable: set("1"), selected: set("1"), busy: set("5") }).stop;
    expect(other).toMatchObject({ command: "instance.stop_all", disabled: false });
    expect(other.title).toContain("cannot be undone");
  });

  test("the buttons dispatch the registry commands and follow the enabled state", () => {
    const sent: string[] = [];
    const run = runControl({ runnable: set("1"), selected: set(), busy: set() });
    const ctx = { targets: [], allTargets: [], library: [], theme: "system", tool: "select", run, dispatch: (c: string) => sent.push(c) } as unknown as ActionContext;
    const actions = buildActionGroups(ctx).file.actions;
    const play = actions.find((a) => a.id === "run.play")!;
    const stop = actions.find((a) => a.id === "run.stop")!;
    play.run();
    stop.run();
    expect(sent).toEqual(["instance.run_all"]);
    expect([play.disabled, stop.disabled]).toEqual([false, true]);
    // the run commands left the Objects group but stay in the Run group
    const g = buildActionGroups(ctx);
    expect(g.objects.actions.some((a) => a.id.startsWith("instance.run"))).toBe(false);
    expect(g.run.actions.map((a) => a.id)).toEqual(["instance.run_selected", "instance.run_all"]);
  });
});

describe("abort in the activity tracker", () => {
  test("an abort drops the ring without a check and shows a quiet aborted mark", () => {
    const a = new ActivityTracker();
    a.feed("1", true, 0, 0);
    expect(a.state("1", 500)).toBe("busy");
    a.feed("1", false, 1, 600);
    expect(a.state("1", 700)).toBe("aborted");
    expect(a.state("1", 600 + DONE_MS + 1)).toBe("quiet");
    expect(a.animating(600 + DONE_MS + 1)).toBe(false);
  });

  test("an abort also ends a press window; a normal finish still gets its check", () => {
    const a = new ActivityTracker();
    a.press("2", 0);
    a.feed("2", false, 0, 10);
    a.abort("2", 20);
    expect(a.state("2", 30)).toBe("aborted");
    const b = new ActivityTracker();
    b.feed("3", true, 0, 0);
    b.feed("3", false, 0, 1000);
    expect(b.state("3", 1100)).toBe("done");
  });

  test("an abort count already there when first seen is not an abort", () => {
    const a = new ActivityTracker();
    a.feed("1", false, 4, 0);
    expect(a.state("1", 10)).toBe("quiet");
  });
});
