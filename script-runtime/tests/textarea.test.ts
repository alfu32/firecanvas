import { describe, expect, test } from "bun:test";

import * as scripts from "../../ui/src/samples/scripts.ts";
import { declarationGlobals, emptyManifest, setSinkProvider } from "../src/declare.ts";

describe("multi-line properties", () => {
  test("$TEXTAREA declares a multiline property", () => {
    const manifest = emptyManifest();
    setSinkProvider(() => ({ scope: "instance", manifest }));
    declarationGlobals.$TEXTAREA("rows", "Rows", "a\nb");
    setSinkProvider(() => null);
    expect(manifest.declarations[0]).toMatchObject({ kind: "multiline", default: "a\nb" });
  });

  test("the samples list one entry per line", () => {
    const source = scripts.budget();
    expect(source).toContain('$TEXTAREA("expenses"');
    expect(source).toContain("Rent 1100\\nGroceries 450");
  });
});
