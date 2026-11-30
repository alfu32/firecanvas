import { describe, expect, test } from "bun:test";

import { dateFormat, excelDate, workbook } from "../src/webapp/sheets";
import { Files, webTable } from "../src/webapp/services";

const fixture = async (name: string) =>
  new Uint8Array(await Bun.file(`${import.meta.dir}/../../src-tauri/src/capabilities/table/fixtures/${name}`).arrayBuffer());

describe("spreadsheets in the web app", () => {
  // the same files, and the same answers, as the desktop reader's tests
  for (const format of ["xlsx", "ods"]) {
    test(`${format} gives typed rows in column order`, async () => {
      const bytes = await fixture(`orders.${format}`);
      const table = (await webTable(bytes)) as any;
      expect(table.format).toBe(format);
      expect(table.sheets).toEqual(["Orders", "Notes"]);
      expect(table.columns).toEqual(["id", "item", "price", "day", "paid"]);
      for (const sheet of ["notes", 2]) {
        expect(((await webTable(bytes, { sheet })) as any).rows).toEqual([{ note: "second sheet" }]);
      }
      await expect(webTable(bytes, { sheet: "nowhere" })).rejects.toThrow("Orders, Notes");
    });
  }

  test("both say the same about the cells", async () => {
    const rows = async (n: string) => ((await webTable(await fixture(n))) as any).rows;
    const xlsx = await rows("orders.xlsx");
    expect(xlsx).toEqual(await rows("orders.ods"));
    expect(xlsx).toEqual([
      { id: 1, item: "Desk", price: 129.5, day: "2026-03-05", paid: 1 },
      { id: 2, item: "Chair", price: null, day: "2026-04-17", paid: 0 },
    ]);
  });

  test("old and broken files are refused with a reason", async () => {
    await expect(webTable(await fixture("orders.xls"))).rejects.toThrow("save it as xlsx");
    await expect(webTable(new Uint8Array([0x50, 0x4b, 3, 4, 1, 2, 3]))).rejects.toThrow("not a readable");
    await expect(workbook(new Uint8Array(40), "")).rejects.toThrow("not a readable");
  });

  test("base64 and chosen files are read", async () => {
    const bytes = await fixture("orders.xlsx");
    const base64 = Buffer.from(bytes).toString("base64");
    expect(((await webTable(base64)) as any).format).toBe("xlsx");
    const files = new Files();
    expect(() => files.read("/home/someone/orders.xlsx")).toThrow("choose the file 'orders.xlsx'");
    files.chosen.set("/home/someone/orders.xlsx", { name: "orders.xlsx", data: bytes });
    expect(files.read("/home/someone/orders.xlsx")).toBe(bytes);
    expect([...files.wanted]).toEqual(["/home/someone/orders.xlsx"]);
  });

  test("dates are told from numbers", () => {
    expect(dateFormat("yyyy-mm-dd")).toBe(true);
    expect(dateFormat('#,##0.00 "days"')).toBe(false);
    expect(dateFormat("[Red]0.00")).toBe(false);
    expect(dateFormat("[h]:mm")).toBe(false);
    expect(excelDate(46022, false)).toBe("2025-12-31");
    expect(excelDate(46022.5, false)).toBe("2025-12-31 12:00:00");
    expect(excelDate(0.25, false)).toBe("06:00:00");
    expect(excelDate(1, false)).toBe("1900-01-01");
  });
});
