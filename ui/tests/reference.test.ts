import { describe, expect, test } from "bun:test";

import { addedName, entriesOf, initialActive, optionsFor, referenceOf, step } from "../src/components/reference";

const text = (key: string, label: string, reference?: string) => ({ key, label, kind: "text", reference });

describe("reference properties", () => {
  test("the declaration decides, not the name", () => {
    expect(referenceOf(text("anything", "Anything", "apikey"))).toBe("apikey");
    expect(referenceOf(text("account", "Account"))).toBeNull();
    expect(referenceOf(text("connection", "Connection"))).toBeNull();
    expect(referenceOf(text("x", "X", "something-newer"))).toBeNull();
    expect(referenceOf({ ...text("x", "X", "apikey"), kind: "number" })).toBeNull();
  });

  test("library copies from before are known by their exact key and label", () => {
    expect(referenceOf(text("key", "API key name (Data ▸ API keys)"))).toBe("apikey");
    expect(referenceOf(text("account", "AI account (Data ▸ AI accounts)"))).toBe("ai-account");
    expect(referenceOf(text("account", "Mail account (Objects ▸ Mail accounts)"))).toBe("mail-account");
    expect(referenceOf(text("connection", "Connection name"))).toBe("db-connection");
  });

  test("only the name and a harmless detail are taken from a list", () => {
    const listed = [{ name: "db", driver: "Postgres", user: "u", secret_ref: "env:PW" }];
    expect(entriesOf("db-connection", listed)).toEqual([{ name: "db", detail: "Postgres" }]);
    expect(entriesOf("mail-account", [{ name: "m", address: "", user: "a@b.c" }])).toEqual([{ name: "m", detail: "a@b.c" }]);
    expect(entriesOf("apikey", null)).toEqual([]);
  });

  test("searching, moving and opening", () => {
    const entries = [{ name: "google-places", detail: "places.googleapis.com" }, { name: "weather", detail: "api.example" }];
    const all = optionsFor(entries, "", "weather");
    expect(all.map((o) => o.kind)).toEqual(["none", "entry", "entry", "add"]);
    expect(initialActive(all, "", "weather")).toBe(2);
    const found = optionsFor(entries, "GOOG", "weather");
    expect(found.map((o) => o.kind)).toEqual(["entry", "add"]);
    expect(initialActive(found, "GOOG", "weather")).toBe(0);
    expect(optionsFor(entries, "zzz", "").map((o) => o.kind)).toEqual(["add"]);
    expect(step(0, -1, 4)).toBe(3);
    expect(step(3, 1, 4)).toBe(0);
  });

  test("the newly added entry is the one that appeared", () => {
    const a = { name: "a", detail: "" };
    expect(addedName([a], [a, { name: "b", detail: "" }])).toBe("b");
    expect(addedName([a], [a])).toBeNull();
    expect(addedName([a], [])).toBeNull();
  });
});
