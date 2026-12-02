/**
 * Editors for declared property values, one per kind
 * (number / text / multiline / location / boolean / color / enum, and text
 * that names a stored entry or is a path). Used by the instance inspector.
 */

import { useEffect, useState } from "react";

import { ColumnsProp } from "@/components/ColumnsProp";
import { LocationProp } from "@/components/LocationPicker";
import { pathOf } from "@/components/paths";
import { PathProp } from "@/components/PathProp";
import { referenceOf } from "@/components/reference";
import { ReferenceProp } from "@/components/ReferenceProp";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { PrototypeProperty } from "@/types";

/** Per-kind editor; `onCommit` receives the new value. */
export function PropEditor({
  prop,
  value,
  onCommit,
  columns = [],
}: {
  prop: PrototypeProperty;
  value: unknown;
  onCommit: (v: unknown) => void;
  /** Columns of the object's table, for `column` references. */
  columns?: string[];
}) {
  if (prop.kind === "text" && prop.reference === "column") {
    return <ColumnsProp label={prop.label || prop.key} value={value} columns={columns} onCommit={onCommit} />;
  }
  const reference = referenceOf(prop);
  if (reference) {
    return <ReferenceProp target={reference} label={prop.label || prop.key} value={value} onCommit={onCommit} />;
  }
  const path = pathOf(prop);
  if (path) {
    return <PathProp {...path} label={prop.label || prop.key} value={value} onCommit={onCommit} />;
  }
  switch (prop.kind) {
    case "number":
      return <NumberProp value={numOf(value)} onCommit={(v) => onCommit(v)} />;
    case "boolean":
      return <BooleanProp value={value === true} onCommit={(v) => onCommit(v)} />;
    case "color":
      return <ColorProp value={value} onCommit={(v) => onCommit(v)} />;
    case "enum": {
      const options = (prop.options ?? []).filter((o): o is string => typeof o === "string");
      return (
        <Select
          value={typeof value === "string" ? value : undefined}
          onValueChange={(v) => onCommit(v)}
        >
          <SelectTrigger className="h-7 w-full text-xs">
            <SelectValue placeholder="Choose…" />
          </SelectTrigger>
          <SelectContent>
            {options.map((o) => (
              <SelectItem key={o} value={o}>
                {o}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      );
    }
    case "button":
      return (
        <Button size="sm" variant="outline" className="h-7 text-xs" onClick={() => onCommit(Date.now())}>
          {prop.label}
        </Button>
      );
    case "location":
      return <LocationProp value={value} onCommit={(v) => onCommit(v)} />;
    case "multiline":
      return <LinesProp value={value} onCommit={(v) => onCommit(v)} />;
    default:
      // text + unknown kinds: single-line input
      return <TextProp value={value} onCommit={(v) => onCommit(v)} />;
  }
}

export function numOf(v: unknown): number {
  return typeof v === "number" && Number.isFinite(v) ? v : 0;
}

/** Local-draft number field (commit on blur/Enter — same UX as geometry). */
function NumberProp({ value, onCommit }: { value: number; onCommit: (v: number) => void }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = () => {
    const n = Number(text);
    if (text.trim() === "" || !Number.isFinite(n)) {
      setText(String(value));
      return;
    }
    onCommit(n);
  };
  return (
    <Input
      className="h-7 px-2 font-mono text-xs"
      type="number"
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
    />
  );
}

function TextProp({ value, onCommit }: { value: unknown; onCommit: (v: string) => void }) {
  const [text, setText] = useState(typeof value === "string" ? value : "");
  useEffect(() => setText(typeof value === "string" ? value : ""), [value]);
  return (
    <Input
      className="h-7 px-2 text-xs"
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => text !== value && onCommit(text)}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
    />
  );
}

/** Several lines: Enter adds one; leaving the field or Ctrl+Enter saves. */
function LinesProp({ value, onCommit }: { value: unknown; onCommit: (v: string) => void }) {
  const stored = typeof value === "string" ? value : "";
  const [text, setText] = useState(stored);
  useEffect(() => setText(stored), [stored]);
  return (
    <textarea
      className="w-full resize-y rounded-md border border-input bg-transparent px-2 py-1 font-mono text-xs leading-5 outline-none focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/40"
      rows={Math.min(14, Math.max(4, text.split("\n").length + 1))}
      wrap="off"
      spellCheck={false}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => text !== stored && onCommit(text)}
      onKeyDown={(e) => {
        if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) e.currentTarget.blur();
        if (e.key === "Escape") setText(stored);
      }}
    />
  );
}

function BooleanProp({ value, onCommit }: { value: boolean; onCommit: (v: boolean) => void }) {
  return (
    <label className="flex h-7 items-center gap-2 text-xs">
      <input
        type="checkbox"
        className="h-3.5 w-3.5 accent-[var(--primary)]"
        checked={value}
        onChange={(e) => onCommit(e.target.checked)}
      />
      <span className="text-muted-foreground">{value ? "on" : "off"}</span>
    </label>
  );
}

/** Color properties are strings on the wire: `#rrggbb` or `#rrggbbaa`. */
function ColorProp({ value, onCommit }: { value: unknown; onCommit: (v: string) => void }) {
  const m = typeof value === "string" ? /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(value) : null;
  const hex = m ? `#${m[1].toLowerCase()}` : "#ffffff";
  const alpha = m?.[2] ?? "ff";
  const [draft, setDraft] = useState(hex);
  useEffect(() => setDraft(hex), [hex]);
  return (
    <div className="flex h-7 items-center gap-1.5">
      <label className="relative h-7 w-9 shrink-0 cursor-pointer overflow-hidden rounded-md border" title={m ? hex : "none"}>
        <input
          type="color"
          className="absolute -inset-2 h-[calc(100%+16px)] w-[calc(100%+16px)] cursor-pointer"
          value={draft}
          // preview while picking; commit once when the picker closes
          onChange={(e) => setDraft(e.target.value)}
          onBlur={() => draft !== hex && onCommit(`${draft}${alpha}`)}
        />
      </label>
      <Input
        className="h-7 w-28 px-1.5 font-mono text-xs"
        aria-label="Color value"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
        onBlur={() => {
          if (/^#[0-9a-f]{6}$/i.test(draft)) {
            if (draft.toLowerCase() !== hex) onCommit(`${draft}${alpha}`);
          } else if (/^#[0-9a-f]{8}$/i.test(draft)) onCommit(draft);
          else setDraft(hex);
        }}
      />
    </div>
  );
}
