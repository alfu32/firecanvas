/**
 * Properties that hold a path (#142). Only types are imported: the exported web
 * app uses this too.
 */

import type { PrototypeProperty } from "../types";

export const PATH_TARGETS = ["file", "folder", "save-file"] as const;
export type PathTarget = (typeof PATH_TARGETS)[number];

export const PATHS: Record<PathTarget, { noun: string }> = {
  file: { noun: "file" },
  folder: { noun: "folder" },
  "save-file": { noun: "save path" },
};

/** Library copies saved before `$PATH`, by their exact key and label. */
const FORMER: [key: string, label: string, extensions: string[]][] = [
  ["file", "File path", []],
  ["file", "File path (csv, xlsx, xls, ods, html)", ["csv", "tsv", "txt", "xlsx", "xls", "ods", "html", "htm"]],
];

export function pathOf(
  prop: Pick<PrototypeProperty, "key" | "label" | "kind" | "reference" | "extensions">,
): { target: PathTarget; extensions: string[] } | null {
  // the exported page gets the wire shape, `{kind: "text"}`
  const kind = typeof prop.kind === "string" ? prop.kind : (prop.kind as { kind?: string } | undefined)?.kind;
  if (kind !== "text") return null;
  if (prop.reference) {
    const target = PATH_TARGETS.find((t) => t === prop.reference);
    return target ? { target, extensions: prop.extensions ?? [] } : null;
  }
  const former = FORMER.find(([key, label]) => key === prop.key && label === prop.label);
  return former ? { target: "file", extensions: former[2] } : null;
}

/** Options of the native dialog. */
export function pickerOptions(target: PathTarget, extensions: string[], current: string) {
  return {
    ...(target === "folder" ? { directory: true } : {}),
    // a relative path starts at the document's folder, which the dialog does not know
    ...(/^([\\/]|[a-z]:)/i.test(current) ? { defaultPath: current } : {}),
    ...(extensions.length && target !== "folder"
      ? { filters: [{ name: "Supported files", extensions }, { name: "All files", extensions: ["*"] }] }
      : {}),
  };
}
