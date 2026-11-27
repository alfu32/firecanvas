// jsx-runtime output shape (D-011/D-014) — exercised through Bun's automatic
// runtime via a real .tsx file (tsconfig jsxImportSource: "firecanvas").

import { describe, expect, test } from "bun:test";
import { normalizeUiTree } from "../src/protocol.ts";
import { Fragment, isFragment } from "../src/jsx-runtime.ts";

// The test file itself is .tsx-compiled by Bun (tsconfig at script-runtime/
// applies), so `el` below exercises the real transform end to end.
const tree = (
  <panel title="Chart" key="root">
    <select key="kind" options={["line", "bar"]} />
    <slider min={0} max={100} value={40} />
    {null}
    {false}
    {7}
    <Fragment>
      <button label="Go" icon="refresh" />
      <editor path="foo.ts" />
    </Fragment>
  </panel>
);

describe("jsx-runtime", () => {
  test("serializes to UiNode {type, props, children} with open names", () => {
    const ui = normalizeUiTree(tree)!;
    expect(ui.type).toBe("panel");
    expect(ui.props).toEqual({ title: "Chart", key: "root" });
    // children: flat, null/false dropped, number kept, Fragment collapsed.
    // JSX with an expression child is dynamic — the runtime hands us an
    // array, which normalizes flat.
    const kinds = ui.children.map((c) => (typeof c === "string" || typeof c === "number" ? c : c.type));
    expect(kinds).toContain("select");
    expect(kinds).toContain("slider");
    expect(kinds).toContain("button");
    expect(kinds).toContain("editor"); // privileged registry component, D-014
    expect(kinds).toContain(7);
    expect(kinds).not.toContain(null);
  });

  test("key lands in props (UiEvent routing), not in a special slot", () => {
    const ui = normalizeUiTree(<select key="region" options={["a"]} />)!;
    expect(ui.props.key).toBe("region");
  });

  test("nested trees serialize recursively", () => {
    const ui = normalizeUiTree(
      <panel>
        <panel>
          <panel id="deep" />
        </panel>
      </panel>,
    )!;
    const inner = ui.children[0] as typeof ui;
    const deep = inner.children[0] as typeof ui;
    expect(deep.type).toBe("panel");
    expect(deep.props.id).toBe("deep");
  });

  test("Fragment marker + isFragment", () => {
    const node = <Fragment><b>x</b></Fragment>;
    expect(isFragment(node)).toBe(true);
    expect(isFragment(<button label="x" />)).toBe(false);
    // The marker is a function (valid JSX element type) — never callable.
    expect(typeof Fragment).toBe("function");
    expect(() => (Fragment as () => never)()).toThrow(/structural marker/);
  });

  test("JSON-safe: the normalized tree survives a serialize round trip", () => {
    const ui = normalizeUiTree(tree)!;
    expect(JSON.parse(JSON.stringify(ui))).toEqual(ui);
  });
});
