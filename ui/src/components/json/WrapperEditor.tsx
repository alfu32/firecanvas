/**
 * The editor of **JSON wrapper** (#146): the incoming JSON as a tree, the
 * template, checked as it is typed, and the result.
 */

import { useRef, useState } from "react";

import { placeholderFor, read, wrap, type Wrapped } from "../../../../script-runtime/src/jsonpath.ts";
import { insertAt } from "./edit";
import { JsonTree } from "./JsonTree";

export function WrapperEditor({
  input,
  template,
  onCommit,
}: {
  input: unknown;
  template: string;
  onCommit: (key: "template", value: string) => void;
}) {
  const [text, setText] = useState(template);
  const area = useRef<HTMLTextAreaElement>(null);
  const saved = useRef(template);
  const arrives = input !== undefined && input !== null;

  let result: Wrapped | null = null;
  let error = "";
  try {
    result = wrap(text, input);
  } catch (e) {
    error = (e as Error).message;
  }
  /** Only a template that is right reaches the object. */
  const save = (next: string) => {
    if (next === saved.current) return;
    try {
      wrap(next, undefined);
    } catch {
      return;
    }
    saved.current = next;
    onCommit("template", next);
  };
  const change = (next: string) => {
    setText(next);
    save(next);
  };

  return (
    <div className="grid min-h-0 grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-3 text-xs">
      <section aria-label="Incoming JSON" className="flex min-h-0 flex-col gap-1">
        <h3 className="font-medium">Incoming JSON: click to insert its placeholder</h3>
        <div className="h-[27rem] overflow-auto rounded-md border p-1">
          <JsonTree
            value={arrives ? read(input) : undefined}
            pickTitle="Put its placeholder at the cursor of the template"
            onPick={(path) => {
              const box = area.current!;
              change(insertAt(text, box.selectionStart, box.selectionEnd, placeholderFor(path)));
              box.focus();
            }}
          />
        </div>
      </section>
      <div className="flex min-h-0 min-w-0 flex-col gap-1">
        <h3 className="font-medium">Template</h3>
        <textarea
          ref={area}
          aria-label="Template"
          aria-invalid={!!error}
          className={`h-44 w-full resize-none rounded-md border bg-transparent p-2 font-mono text-[11px] outline-none ${error ? "border-destructive" : "border-input"}`}
          spellCheck={false}
          value={text}
          onChange={(e) => change(e.target.value)}
        />
        {error ? (
          <p role="alert" className="text-destructive">{error} The object keeps the last template that was right.</p>
        ) : (
          <p className="text-muted-foreground">
            {!arrives ? "Nothing arrives yet." : result!.missing.length ? `Missing in the input: ${result!.missing.join(", ")}` : "The template is right."}
          </p>
        )}
        <h3 className="font-medium">Preview</h3>
        <pre aria-label="Result" className="h-44 overflow-auto rounded-md border p-2 font-mono text-[11px]">
          {result && arrives ? JSON.stringify(result.value, null, 2).slice(0, 20_000) : ""}
        </pre>
      </div>
    </div>
  );
}
