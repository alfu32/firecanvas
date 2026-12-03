/**
 * The editor of **JSON composer** (#146): what arrives on each input as a
 * tree, where each part goes, and the result.
 */

import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

import { compose, formatPlacements, parsePlacements, read, type Composed, type Placement } from "../../../../script-runtime/src/jsonpath.ts";
import { addPlacement, moveItem } from "./edit";
import { JsonTree } from "./JsonTree";

export function ComposerEditor({
  ports,
  inputs,
  places,
  onCommit,
}: {
  /** The object's inputs. */
  ports: string[];
  inputs: Record<string, unknown>;
  places: string;
  onCommit: (key: "places", value: string) => void;
}) {
  const parsed = (() => {
    try {
      return { list: parsePlacements(places, ports), error: "" };
    } catch (e) {
      return { list: [] as Placement[], error: (e as Error).message };
    }
  })();
  const [list, setList] = useState(parsed.list);
  /** Lines that do not read are left to the text field. */
  const broken = parsed.error;
  const save = (next: Placement[]) => {
    setList(next);
    onCommit("places", formatPlacements(next));
  };
  const linked = ports.filter((p) => inputs[p] !== undefined && inputs[p] !== null);

  let result: Composed | null = null;
  let error = broken;
  try {
    // as the object does: without a choice, every input under its own letter
    const spec = list.length ? formatPlacements(list) : linked.map((p) => `${p} = ${p}`).join("\n");
    if (!broken) result = compose(spec, inputs, ports);
  } catch (e) {
    error = (e as Error).message;
  }
  const missing = (p: Placement) => result?.missing.some((m) => m.target === p.target && m.port === p.port && m.path === p.path);

  return (
    <div className="grid min-h-0 grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-3 text-xs">
      <section aria-label="Inputs" className="flex min-h-0 flex-col gap-1">
        <h3 className="font-medium">Inputs: click a value to place it</h3>
        <div className="h-[27rem] overflow-auto rounded-md border p-1">
          {linked.length === 0 && <p className="text-muted-foreground">Nothing arrives yet: link or type an input.</p>}
          {linked.map((port) => (
            <div key={port} className="mb-2">
              <div className="font-medium">Input {port.toUpperCase()}</div>
              <JsonTree
                value={read(inputs[port])}
                pickTitle={`Place this part of input ${port}`}
                onPick={(path) => !broken && save(addPlacement(list, port, path))}
              />
            </div>
          ))}
        </div>
      </section>
      <div className="flex min-h-0 min-w-0 flex-col gap-2">
        <div className="flex max-h-48 flex-col gap-1 overflow-auto" role="group" aria-label="Places">
          {list.length === 0 && !broken && <p className="text-muted-foreground">Nothing placed: every input goes under its own letter.</p>}
          {list.map((p, i) => (
            <div key={i} className="flex items-center gap-1">
              <Input
                className="h-7 px-2 font-mono text-xs"
                aria-label={`Place ${i + 1} target`}
                title="Where it goes: a name, a.b, items[], items[0].name"
                value={p.target}
                onChange={(e) => setList(list.map((q, j) => (j === i ? { ...q, target: e.target.value } : q)))}
                onBlur={() => save(list)}
                onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
              />
              <span>=</span>
              <select
                className="h-7 shrink-0 appearance-none rounded border bg-background px-3 text-center text-xs text-foreground"
                aria-label={`Place ${i + 1} input`}
                value={p.port}
                onChange={(e) => save(list.map((q, j) => (j === i ? { ...q, port: e.target.value } : q)))}
              >
                {ports.map((port) => (
                  <option key={port} value={port}>
                    {port.toUpperCase()}
                  </option>
                ))}
              </select>
              <Input
                className={`h-7 px-2 font-mono text-xs ${missing(p) ? "border-destructive" : ""}`}
                aria-label={`Place ${i + 1} path`}
                title="What of the input: . for all of it"
                value={p.path}
                onChange={(e) => setList(list.map((q, j) => (j === i ? { ...q, path: e.target.value } : q)))}
                onBlur={() => save(list)}
                onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
              />
              {missing(p) && <span className="shrink-0 text-[10px] text-destructive">missing</span>}
              <Button variant="ghost" size="icon-xs" aria-label={`Move place ${i + 1} up`} disabled={i === 0} onClick={() => save(moveItem(list, i, -1))}>
                ↑
              </Button>
              <Button variant="ghost" size="icon-xs" aria-label={`Move place ${i + 1} down`} disabled={i === list.length - 1} onClick={() => save(moveItem(list, i, 1))}>
                ↓
              </Button>
              <Button variant="ghost" size="icon-xs" aria-label={`Remove place ${i + 1}`} onClick={() => save(list.filter((_, j) => j !== i))}>
                ✕
              </Button>
            </div>
          ))}
        </div>
        <h3 className="font-medium">Preview</h3>
        {error && <p role="alert" className="text-destructive">{error}</p>}
        <pre aria-label="Result" className="h-56 overflow-auto rounded-md border p-2 font-mono text-[11px]">
          {result ? JSON.stringify(result.value, null, 2).slice(0, 20_000) : ""}
        </pre>
      </div>
    </div>
  );
}
