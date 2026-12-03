/**
 * A property that a JSON editor goes with: the text, editable by hand, and the
 * button that opens the editor on what arrives at the object.
 */

import { useState } from "react";

import { latestValue } from "@/canvas/ports";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { InstanceNode, PrototypeProperty, PrototypeSummary } from "@/types";

import { ComposerEditor } from "./ComposerEditor";
import { MapperEditor } from "./MapperEditor";
import { WrapperEditor } from "./WrapperEditor";

export const JSON_EDITORS = ["json-columns", "json-places", "json-template"] as const;

export const isJsonEditor = (reference: string | null | undefined) => (JSON_EDITORS as readonly string[]).includes(reference ?? "");

export function JsonProp({
  prop,
  instance,
  prototype,
  inputs,
  onCommit,
}: {
  prop: PrototypeProperty;
  instance: InstanceNode;
  prototype: PrototypeSummary;
  inputs: Record<string, unknown> | undefined;
  /** Commit any property of the object. */
  onCommit: (key: string, value: unknown) => void;
}) {
  const [open, setOpen] = useState(false);
  const text = (key: string) => {
    const own = instance.propertyValues?.[key] ?? prototype.properties?.find((p) => p.key === key)?.default;
    return typeof own === "string" ? own : "";
  };
  /** What the object reads: the input, else its typed stand-in. */
  const arriving = (key: string, stand?: string) => latestValue(inputs?.[key]) ?? (stand === undefined ? undefined : text(stand));
  const value = text(prop.key);
  const ports = (prototype.slots ?? []).filter((s) => s.direction === "input").map((s) => s.key);
  return (
    <div className="flex flex-col gap-1">
      <textarea
        key={value}
        className="w-full resize-y rounded-md border border-input bg-transparent px-2 py-1 font-mono text-xs leading-5 outline-none focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/40"
        aria-label={prop.label || prop.key}
        rows={Math.min(10, Math.max(3, value.split("\n").length + 1))}
        wrap="off"
        spellCheck={false}
        defaultValue={value}
        onBlur={(e) => e.target.value !== value && onCommit(prop.key, e.target.value)}
      />
      <Button size="sm" variant="outline" className="h-7 self-start text-xs" onClick={() => setOpen(true)}>
        {prop.reference === "json-places" ? "Place the inputs…" : prop.reference === "json-template" ? "Edit with preview…" : "Pick from the JSON…"}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-h-[92vh] w-[64rem] max-w-[95vw] overflow-auto sm:max-w-[95vw] lg:max-w-[64rem]">
          <DialogHeader>
            <DialogTitle>{prototype.name}</DialogTitle>
            <DialogDescription>Changes are applied as you make them.</DialogDescription>
          </DialogHeader>
          {open && prop.reference === "json-columns" && (
            <MapperEditor data={arriving("json", "content")} rows={text("rows")} columns={value} onCommit={onCommit} />
          )}
          {open && prop.reference === "json-places" && (
            <ComposerEditor ports={ports} inputs={Object.fromEntries(ports.map((p) => [p, arriving(p)]))} places={value} onCommit={onCommit} />
          )}
          {open && prop.reference === "json-template" && <WrapperEditor input={arriving("in")} template={value} onCommit={onCommit} />}
        </DialogContent>
      </Dialog>
    </div>
  );
}
