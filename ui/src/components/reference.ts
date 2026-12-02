/**
 * Properties that name a stored entry (#140): which entries each target has
 * and the logic of the searchable list. Only names and non-secret details are
 * kept from what the backend lists.
 */

import type { PrototypeProperty } from "@/types";

export const REFERENCE_TARGETS = ["apikey", "ai-account", "mail-account", "db-connection"] as const;
export type ReferenceTarget = (typeof REFERENCE_TARGETS)[number];

export const REFERENCES: Record<ReferenceTarget, { noun: string }> = {
  apikey: { noun: "API key" },
  "ai-account": { noun: "AI account" },
  "mail-account": { noun: "mail account" },
  "db-connection": { noun: "database connection" },
};

/**
 * Library copies saved before `$REFERENCE` declare plain text. They are known
 * by the exact key and label the library gave them; nothing else is guessed.
 */
const FORMER: [key: string, label: string, target: ReferenceTarget][] = [
  ["key", "API key name (Data ▸ API keys)", "apikey"],
  ["account", "AI account (Data ▸ AI accounts)", "ai-account"],
  ["account", "Mail account (Objects ▸ Mail accounts)", "mail-account"],
  ["connection", "Connection name", "db-connection"],
];

export function referenceOf(prop: Pick<PrototypeProperty, "key" | "label" | "kind" | "reference">): ReferenceTarget | null {
  if (prop.kind !== "text") return null;
  if (prop.reference) return REFERENCE_TARGETS.find((t) => t === prop.reference) ?? null;
  return FORMER.find(([key, label]) => key === prop.key && label === prop.label)?.[2] ?? null;
}

export interface ReferenceEntry {
  name: string;
  detail: string;
}

/** The backend's list → name and one non-secret detail. */
export function entriesOf(target: ReferenceTarget, listed: unknown): ReferenceEntry[] {
  const rows = Array.isArray(listed) ? (listed as Record<string, unknown>[]) : [];
  const field = { apikey: ["host"], "ai-account": ["provider"], "mail-account": ["address", "user", "provider"], "db-connection": ["driver"] }[target];
  return rows.map((row) => ({
    name: String(row.name ?? ""),
    detail: String(field.map((f) => row[f]).find(Boolean) ?? ""),
  }));
}

export function filterEntries(entries: ReferenceEntry[], query: string): ReferenceEntry[] {
  const q = query.trim().toLowerCase();
  return q ? entries.filter((e) => `${e.name} ${e.detail}`.toLowerCase().includes(q)) : entries;
}

export type Option = { kind: "none" } | { kind: "entry"; entry: ReferenceEntry } | { kind: "add" };

/** The rows of the open list; "none" only while not searching. */
export function optionsFor(entries: ReferenceEntry[], query: string, value: string): Option[] {
  return [
    ...(value && !query ? [{ kind: "none" } as const] : []),
    ...filterEntries(entries, query).map((entry) => ({ kind: "entry", entry }) as const),
    { kind: "add" } as const,
  ];
}

/** The row to highlight when the list opens or the search changes. */
export function initialActive(options: Option[], query: string, value: string): number {
  const at = options.findIndex((o) => o.kind === "entry" && (query ? true : o.entry.name === value));
  return Math.max(0, at);
}

export function step(active: number, by: 1 | -1, count: number): number {
  return (active + by + count) % count;
}

/** The entry that appeared while the dialog was open. */
export function addedName(before: ReferenceEntry[], after: ReferenceEntry[]): string | null {
  const had = new Set(before.map((e) => e.name));
  return after.filter((e) => !had.has(e.name)).pop()?.name ?? null;
}
