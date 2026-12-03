/**
 * The column picker of **JSON to table** (#144): the incoming JSON as a tree,
 * the columns, and the table they make. The preview runs the same code as the
 * object.
 */

import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

import { map, read, type Mapped } from "../../../../script-runtime/src/jsonpath.ts";
import { addColumn, columnLines, columnText, moveItem, rowsPathFor, short } from "./edit";
import { JsonTree } from "./JsonTree";

export function MapperEditor({
  data,
  rows,
  columns,
  onCommit,
}: {
  data: unknown;
  rows: string;
  columns: string;
  onCommit: (key: "rows" | "columns", value: string) => void;
}) {
  const source = data === "" ? undefined : read(data);
  const [rowsPath, setRows] = useState(rows);
  const [list, setList] = useState(() => columnLines(columns));
  const saveRows = (path: string) => {
    setRows(path);
    if (path !== rows) onCommit("rows", path);
  };
  const save = (next: typeof list) => {
    setList(next);
    onCommit("columns", columnText(next));
  };

  let result: Mapped | null = null;
  let error = "";
  try {
    result = source === undefined ? null : map(source, rowsPath, columnText(list));
  } catch (e) {
    error = (e as Error).message;
  }
  const missing = (path: string) => {
    const column = result?.columns.find((c) => c.path === path);
    if (!column?.missing) return "";
    return column.missing === result!.rows.length ? "missing" : `missing in ${column.missing} of ${result!.rows.length}`;
  };

  return (
    <div className="grid min-h-0 grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-3 text-xs">
      <section aria-label="Incoming JSON" className="flex min-h-0 flex-col gap-1">
        <h3 className="font-medium">Incoming JSON: click a value to add a column</h3>
        <div className="h-[27rem] overflow-auto rounded-md border p-1">
          <JsonTree
            value={source}
            pickTitle="Add as a column"
            onPick={(path) => save(addColumn(list, rowsPath, source, path))}
            action={(path, value) =>
              Array.isArray(value) && (
                <button
                  type="button"
                  className="rounded border px-1 text-[10px] hover:bg-accent"
                  aria-pressed={rowsPathFor(path) === rowsPath}
                  title="One row for each item of this list"
                  onClick={() => saveRows(rowsPathFor(path))}
                >
                  {rowsPathFor(path) === (rowsPath || ".") ? "✓ rows" : "use as rows"}
                </button>
              )
            }
          />
        </div>
      </section>
      <div className="flex min-h-0 min-w-0 flex-col gap-2">
        <label className="flex items-center gap-2">
          <span className="shrink-0 font-medium">Rows are the items at</span>
          <Input
            className="h-7 px-2 font-mono text-xs"
            aria-label="Rows path"
            placeholder=". (the top)"
            value={rowsPath}
            onChange={(e) => setRows(e.target.value)}
            onBlur={() => saveRows(rowsPath.trim())}
            onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
          />
        </label>
        <div className="flex max-h-48 flex-col gap-1 overflow-auto" role="group" aria-label="Columns">
          {list.length === 0 && <p className="text-muted-foreground">No columns chosen: every property of a row is one.</p>}
          {list.map((column, i) => (
            <div key={i} className="flex items-center gap-1">
              {(["title", "path"] as const).map((field) => (
                <Input
                  key={field}
                  className={`h-7 px-2 text-xs ${field === "path" ? "font-mono" : ""} ${field === "path" && missing(column.path) ? "border-destructive" : ""}`}
                  aria-label={`Column ${i + 1} ${field}`}
                  value={column[field]}
                  onChange={(e) => setList(list.map((c, j) => (j === i ? { ...c, [field]: e.target.value } : c)))}
                  onBlur={() => columnText(list) !== columnText(columnLines(columns)) && save(list)}
                  onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
                />
              ))}
              {missing(column.path) && <span className="shrink-0 text-[10px] text-destructive">{missing(column.path)}</span>}
              <Button variant="ghost" size="icon-xs" aria-label={`Move column ${i + 1} up`} disabled={i === 0} onClick={() => save(moveItem(list, i, -1))}>
                ↑
              </Button>
              <Button variant="ghost" size="icon-xs" aria-label={`Move column ${i + 1} down`} disabled={i === list.length - 1} onClick={() => save(moveItem(list, i, 1))}>
                ↓
              </Button>
              <Button variant="ghost" size="icon-xs" aria-label={`Remove column ${i + 1}`} onClick={() => save(list.filter((_, j) => j !== i))}>
                ✕
              </Button>
            </div>
          ))}
        </div>
        <h3 className="font-medium">
          Preview{result ? `: ${result.total} row${result.total === 1 ? "" : "s"}` : ""}
        </h3>
        {error && <p role="alert" className="text-destructive">{error}</p>}
        {result?.noRows && <p role="alert" className="text-destructive">Nothing at the rows path.</p>}
        <div className="h-44 overflow-auto rounded-md border">
          <table className="w-full border-collapse font-mono text-[11px]">
            <thead className="sticky top-0 bg-muted">
              <tr>
                {result?.columns.map((c) => (
                  <th key={c.title} className="border px-1 text-left">{c.title}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {result?.rows.slice(0, 20).map((row, i) => (
                <tr key={i}>
                  {result.columns.map((c) => (
                    <td key={c.title} className="border px-1 whitespace-nowrap">
                      {typeof row[c.title] === "string" ? String(row[c.title]).slice(0, 60) : short(row[c.title], 60)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
