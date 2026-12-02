/**
 * Editor of a property that names columns (#143): the names as text, and a
 * dropdown of the table's headers to tick them in.
 */

import { useEffect, useState } from "react";
import { Popover } from "radix-ui";

import { columnList, toggleColumn } from "@/components/reference";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

export function ColumnsProp({
  label,
  value,
  columns,
  onCommit,
}: {
  label: string;
  value: unknown;
  columns: string[];
  onCommit: (v: string) => void;
}) {
  const stored = typeof value === "string" ? value : "";
  const [text, setText] = useState(stored);
  useEffect(() => setText(stored), [stored]);
  const chosen = new Set(columnList(stored));
  return (
    <div className="flex min-w-0 gap-1">
      <Input
        className="h-7 px-2 text-xs"
        aria-label={label}
        placeholder="none"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => text !== stored && onCommit(text)}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
      <Popover.Root>
        <Popover.Trigger asChild>
          <Button size="sm" variant="outline" className="h-7 px-2 text-xs" aria-label={`Choose ${label}`}>
            ▼
          </Button>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            align="end"
            sideOffset={4}
            className="z-50 max-h-60 min-w-48 overflow-y-auto rounded-md border bg-popover p-1 text-xs text-popover-foreground shadow-md"
          >
            {columns.length === 0 && <p className="px-2 py-1 text-muted-foreground">No headers yet: read the file first.</p>}
            {columns.map((name) => (
              <label key={name} className="flex cursor-pointer items-center gap-2 rounded px-2 py-1 hover:bg-accent">
                <input type="checkbox" checked={chosen.has(name)} onChange={() => onCommit(toggleColumn(stored, name, columns))} />
                {name}
              </label>
            ))}
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    </div>
  );
}
