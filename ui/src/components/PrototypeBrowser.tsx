/**
 * Prototype browser (TASKS 14.4 + 16.4, DESIGN §5.3/§5.4): a dockable
 * inspector tab listing the prototype registry (`prototype.list`).
 *
 * M16 (16.4) additions:
 * - **occurrence count column** — reads the optional `occurrences` field of
 *   `prototype.list` items (recursive placement count across the document);
 *   renders "—" until the m16-backend lane lands;
 * - **double-click a row** → starts INSERT PLACEMENT mode (CanvasView wireframe
 *   preview follows the pointer; click commits, Esc cancels);
 * - **Delete opens a confirmation dialog** in the meshcraft wording: names
 *   the prototype and states that ALL its instances (including nested
 *   placements inside other prototypes) will be deleted. Cancel/Escape
 *   aborts; confirm dispatches the existing `prototype.delete`.
 *
 * Other per-prototype actions (M14): instantiate at viewport center, inline
 * rename (`prototype.update { name }`), open the prototype editor.
 *
 * When the proto-core backend lane has not landed, the panel renders an
 * explanatory state instead of an error (graceful unavailability).
 */

import { useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  deletePrototype,
  instantiatePrototype,
  updatePrototype,
  type PrototypesState,
} from "@/prototypes/api";
import { shapeIcon, type LibraryEntry } from "@/actions";
import type { PrototypeSummary } from "@/types";

export interface PrototypeBrowserProps {
  state: PrototypesState;
  /** World point where "instantiate" places the new instance (viewport center). */
  placement: { x: number; y: number };
  /** Open the editor (14.5) for a prototype. */
  onEdit: (prototype: PrototypeSummary) => void;
  /** M16 (16.4): double-click a row → start insert-placement mode. */
  onInsertPlacement?: (prototype: PrototypeSummary) => void;
  onCommandRun: () => void;
  /** Create a new scripted prototype and open its editor. */
  onNew: () => void;
  /** Built-in definitions (`prototype.library.list`). */
  library: LibraryEntry[];
  /** Copy a built-in into the document and place it. */
  onInsertBuiltin: (key: string) => void;
  /** Copy a built-in into the document and open its editor. */
  onEditBuiltin: (key: string) => void;
}

export function PrototypeBrowser({
  state,
  placement,
  onEdit,
  onInsertPlacement,
  onCommandRun,
  onNew,
  library,
  onInsertBuiltin,
  onEditBuiltin,
}: PrototypeBrowserProps) {
  const { prototypes, unavailable, error, refresh } = state;
  const [renaming, setRenaming] = useState<number | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  /** Row whose delete-confirmation dialog is open (meshcraft warning). */
  const [deleteTarget, setDeleteTarget] = useState<PrototypeSummary | null>(null);

  const run = async (label: string, action: () => Promise<unknown>) => {
    setBusy(label);
    try {
      await action();
      refresh();
      onCommandRun();
    } catch (err) {
      console.error(`${label} failed:`, err);
    } finally {
      setBusy(null);
    }
  };

  if (unavailable) {
    return (
      <div className="flex flex-col gap-2 p-3">
        <div className="flex flex-col items-center gap-2 rounded-lg border border-dashed p-6 text-center">
          <Icon name="prototype" size={20} className="text-muted-foreground" />
          <span className="text-xs text-muted-foreground">
            <span className="font-medium">Prototypes</span> arrive with the{" "}
            <code className="font-mono text-[10px]">proto-core</code> backend
            lane (M14): <code className="font-mono text-[10px]">prototype.list</code>{" "}
            is not registered yet, so the browser has nothing to show. This
            panel lights up automatically once that lands.
          </span>
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col gap-2 p-3">
      {error && (
        <div role="alert" className="rounded-md border border-destructive/50 bg-destructive/10 px-3 py-2 text-xs text-destructive">
          prototype.list failed: {error}
        </div>
      )}
      <div className="flex items-center justify-between">
        <span className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
          In this document ({prototypes.length})
        </span>
        <Button variant="outline" size="sm" className="ml-auto h-6 gap-1 px-2 text-xs" onClick={onNew}>
          <Icon name="new-prototype" size={12} />
          New
        </Button>
        <Tooltip>
          <TooltipTrigger asChild>
            <Button variant="ghost" size="icon-xs" aria-label="Refresh prototype list" onClick={refresh}>
              <Icon name="refresh" size={13} />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="left">Re-run prototype.list</TooltipContent>
        </Tooltip>
      </div>

      <ScrollArea className="min-h-0 flex-1 pr-1">
        <div className="flex flex-col gap-1.5">
          {prototypes.map((p) => (
            <div
              key={p.id}
              className="cursor-pointer rounded-lg border bg-card p-2 hover:border-ring/50"
              title="Double-click to insert a placement (click the canvas to commit, Esc cancels)"
              onDoubleClick={() => onInsertPlacement?.(p)}
            >
              <div className="flex items-center gap-1.5">
                <Icon name="prototype" size={14} className="shrink-0 text-muted-foreground" />
                {renaming === p.id ? (
                  <Input
                    autoFocus
                    className="h-6 flex-1 px-1.5 font-mono text-xs"
                    value={renameDraft}
                    onChange={(e) => setRenameDraft(e.target.value)}
                    onBlur={() => {
                      setRenaming(null);
                      const name = renameDraft.trim();
                      if (name && name !== p.name) void run("prototype.rename", () => updatePrototype(p.id, { name }));
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") (e.target as HTMLInputElement).blur();
                      if (e.key === "Escape") setRenaming(null);
                    }}
                  />
                ) : (
                  <span className="min-w-0 flex-1 truncate text-xs font-medium">{p.name}</span>
                )}
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Rename ${p.name}`}
                      onClick={() => {
                        setRenaming(p.id);
                        setRenameDraft(p.name);
                      }}
                    >
                      <Icon name="rename" size={12} />
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent side="left">Rename (inline)</TooltipContent>
                </Tooltip>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Edit ${p.name}`}
                      onClick={() => onEdit(p)}
                    >
                      <Icon name="script" size={12} />
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent side="left">Open the prototype editor (code / preview / drawing)</TooltipContent>
                </Tooltip>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Instantiate ${p.name}`}
                      disabled={busy !== null}
                      onClick={() =>
                        void run("prototype.instantiate", () => instantiatePrototype(p.id, placement.x, placement.y))
                      }
                    >
                      <Icon name="place" size={12} />
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent side="left">Instantiate at viewport center</TooltipContent>
                </Tooltip>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Delete ${p.name}`}
                      disabled={busy !== null}
                      onClick={() => setDeleteTarget(p)}
                    >
                      <Icon name="delete-prototype" size={12} />
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent side="left">Delete prototype (warns about its instances)</TooltipContent>
                </Tooltip>
              </div>
              <div className="mt-1 flex gap-2 font-mono text-[10px] text-muted-foreground">
                <span>#{p.id}</span>
                <span>{(p.properties ?? []).length} props</span>
                <span>{(p.hotspots ?? []).length} hotspots</span>
                {/* M16 16.4: occurrence count column — `occurrences` is the
                    recursive placement count once the m16-backend lane lands;
                    "—" until then. */}
                <span title="Placements in the document (recursive, including nested)">
                  occurrences {p.occurrences ?? "—"}
                </span>
              </div>
            </div>
          ))}
          {prototypes.length === 0 && !error && (
            <div className="rounded-lg border border-dashed p-6 text-center text-xs text-muted-foreground">
              No prototypes in this document yet. Press <span className="font-medium">New</span>,
              turn a selection into one (Objects ▸ From selection), or use a built-in below.
            </div>
          )}

          <span className="mt-3 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Built-in library
          </span>
          {library.map((entry) => (
            <div
              key={entry.key}
              className="flex cursor-pointer items-center gap-1.5 rounded-md border px-2 py-1 hover:border-ring/50"
              title="Double-click to draw it on the canvas"
              onDoubleClick={() => onInsertBuiltin(entry.key)}
            >
              <Icon name={shapeIcon(entry.key)} size={13} className="shrink-0 text-muted-foreground" />
              <span className="min-w-0 flex-1 truncate text-xs">{entry.name}</span>
              <span className="text-[10px] text-muted-foreground">{entry.category}</span>
              <Button variant="ghost" size="icon-xs" aria-label={`Insert ${entry.name}`} title="Insert" onClick={() => onInsertBuiltin(entry.key)}>
                <Icon name="place" size={12} />
              </Button>
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label={`Edit a copy of ${entry.name}`}
                title="Add an editable copy to the document and open it"
                onClick={() => onEditBuiltin(entry.key)}
              >
                <Icon name="library-add" size={12} />
              </Button>
            </div>
          ))}
        </div>
      </ScrollArea>

      {/* ---- delete confirmation (16.4, D-025): meshcraft wording. The
          dialog names the prototype and states that ALL its instances
          (including nested placements inside other prototypes) will be
          deleted. Cancel / Escape aborts; confirm → prototype.delete. */}
      <Dialog open={deleteTarget !== null} onOpenChange={(open) => { if (!open) setDeleteTarget(null); }}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Delete prototype “{deleteTarget?.name}”?</DialogTitle>
            <DialogDescription>
              {deleteTarget &&
                (deleteTarget.occurrences ?? 0) > 0
                ? `All ${deleteTarget.occurrences} instances of “${deleteTarget.name}” — including nested placements inside other prototypes — will be deleted.`
                : `All instances of “${deleteTarget?.name}” — including nested placements inside other prototypes — will be deleted.`}
              {" "}The prototype definition itself is removed too. This cannot be undone.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setDeleteTarget(null)}>
              Cancel
            </Button>
            <Button
              variant="destructive"
              disabled={busy !== null || deleteTarget === null}
              onClick={() => {
                const target = deleteTarget;
                setDeleteTarget(null);
                if (target) void run("prototype.delete", () => deletePrototype(target.id));
              }}
            >
              <Icon name="trash" size={14} />
              Delete prototype
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
