/**
 * Prototype browser (TASKS 14.4, DESIGN §5.3): a dockable inspector tab
 * listing the prototype registry (`prototype.list`). Per-prototype actions:
 * - **instantiate** → `prototype.instantiate` at the viewport center;
 * - **rename** → inline edit → `prototype.update { name }`;
 * - **edit** → opens the three-panel prototype editor (14.5, caller-wired);
 * - **delete** → `prototype.delete`.
 *
 * When the proto-core backend lane has not landed, the panel renders an
 * explanatory state instead of an error (graceful unavailability).
 */

import { useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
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
import type { PrototypeSummary } from "@/types";

export interface PrototypeBrowserProps {
  state: PrototypesState;
  /** Entities — instance counts per prototype. */
  entities: { prototype?: { prototype: number } }[];
  /** World point where "instantiate" places the new instance (viewport center). */
  placement: { x: number; y: number };
  /** Open the editor (14.5) for a prototype. */
  onEdit: (prototype: PrototypeSummary) => void;
  onCommandRun: () => void;
}

export function PrototypeBrowser({ state, entities, placement, onEdit, onCommandRun }: PrototypeBrowserProps) {
  const { prototypes, unavailable, error, refresh } = state;
  const [renaming, setRenaming] = useState<number | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [busy, setBusy] = useState<string | null>(null);

  const instanceCount = (id: number) =>
    entities.filter((e) => e.prototype?.prototype === id).length;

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
          Prototypes ({prototypes.length})
        </span>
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
            <div key={p.id} className="rounded-lg border bg-card p-2">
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
                      <Icon name="pencil" size={12} />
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
                      <Icon name="plus" size={12} />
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
                      onClick={() => {
                        if (window.confirm(`Delete prototype "${p.name}"? Instances keep their entity but lose the prototype link.`)) {
                          void run("prototype.delete", () => deletePrototype(p.id));
                        }
                      }}
                    >
                      <Icon name="trash" size={12} />
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent side="left">Delete prototype</TooltipContent>
                </Tooltip>
              </div>
              <div className="mt-1 flex gap-2 font-mono text-[10px] text-muted-foreground">
                <span>#{p.id}</span>
                <span>{(p.properties ?? []).length} props</span>
                <span>{(p.hotspots ?? []).length} hotspots</span>
                <span>{instanceCount(p.id)} instances</span>
              </div>
            </div>
          ))}
          {prototypes.length === 0 && !error && (
            <div className="rounded-lg border border-dashed p-6 text-center text-xs text-muted-foreground">
              No prototypes yet. Select entities and press{" "}
              <span className="font-medium">Prototype</span> in the toolbar to
              create one from the selection (14.8).
            </div>
          )}
        </div>
      </ScrollArea>
    </div>
  );
}
