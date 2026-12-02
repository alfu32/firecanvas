import { describe, expect, test } from "bun:test";

import { pathOf, pickerOptions } from "../src/components/paths";

const text = (key: string, label: string, reference?: string, extensions?: string[]) => ({ key, label, kind: "text", reference, extensions });

describe("path properties", () => {
  test("declared, or a former library copy; never guessed from the name", () => {
    expect(pathOf(text("x", "X", "folder"))).toEqual({ target: "folder", extensions: [] });
    expect(pathOf(text("x", "X", "file", ["csv"]))).toEqual({ target: "file", extensions: ["csv"] });
    expect(pathOf(text("file", "File path"))?.target).toBe("file");
    expect(pathOf(text("file", "File path (csv, xlsx, xls, ods, html)"))?.extensions).toContain("ods");
    expect(pathOf(text("file", "Calendar file name"))).toBeNull();
    expect(pathOf(text("folder", "Folder"))).toBeNull();
    expect(pathOf(text("k", "K", "apikey"))).toBeNull();
    // the exported page has the wire shape of the kind
    expect(pathOf({ ...text("x", "X", "file"), kind: { kind: "text" } as unknown as string })?.target).toBe("file");
  });

  test("dialog options", () => {
    expect(pickerOptions("folder", ["csv"], "data")).toEqual({ directory: true });
    expect(pickerOptions("file", ["csv"], "/tmp/a.csv")).toEqual({
      defaultPath: "/tmp/a.csv",
      filters: [{ name: "Supported files", extensions: ["csv"] }, { name: "All files", extensions: ["*"] }],
    });
    expect(pickerOptions("save-file", [], "C:\\out.txt")).toEqual({ defaultPath: "C:\\out.txt" });
  });
});
