/**
 * Command panel dialog — a preview of the M13 palette: lists `commands.list`
 * (the registry) with filter; clicking runs the command through the registry
 * exactly like a toolbar button.
 */

import { useEffect, useMemo, useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import { fetchCommands, runCommand } from "@/ipc";
import type { CommandInfo } from "@/types";

const OPEN_EVENT = "firecanvas:command-panel";

export function listenForCommandPanel(open: () => void): () => void {
  const handler = () => open();
  window.addEventListener(OPEN_EVENT, handler);
  return () => window.removeEventListener(OPEN_EVENT, handler);
}

export function CommandPanelDialog({
  openState,
  onOpenChange,
  onCommandRun,
}: {
  openState: boolean;
  onOpenChange: (open: boolean) => void;
  onCommandRun: () => void;
}) {
  const [commands, setCommands] = useState<CommandInfo[]>([]);
  const [filter, setFilter] = useState("");

  useEffect(() => {
    if (openState && commands.length === 0) {
      void fetchCommands().then(setCommands).catch(() => {});
    }
  }, [openState, commands.length]);

  const filtered = useMemo(() => {
    const f = filter.trim().toLowerCase();
    return commands.filter(
      (c) =>
        f === "" ||
        c.id.toLowerCase().includes(f) ||
        c.title.toLowerCase().includes(f) ||
        c.category.toLowerCase().includes(f),
    );
  }, [commands, filter]);

  const run = async (id: string) => {
    onOpenChange(false);
    try {
      await runCommand(id);
      onCommandRun();
    } catch (err) {
      console.error(`command ${id} failed:`, err);
    }
  };

  return (
    <Dialog open={openState} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl p-0">
        <DialogHeader className="px-4 pt-4">
          <DialogTitle>Command panel</DialogTitle>
          <DialogDescription>
            Every action is a registered command (DESIGN.md §8.1).
          </DialogDescription>
        </DialogHeader>
        <div className="flex max-h-[60vh] flex-col gap-2 px-4 pb-4">
          <Input
            autoFocus
            placeholder="Filter commands…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          <ScrollArea className="h-[46vh] pr-2">
            <div className="flex flex-col gap-0.5">
              {filtered.map((c) => (
                <Button
                  key={c.id}
                  variant="ghost"
                  className="justify-start gap-2.5 font-normal"
                  onClick={() => void run(c.id)}
                >
                  <Icon name={c.icon as never} size={15} className="text-muted-foreground" />
                  <span>{c.title}</span>
                  <span className="ml-auto font-mono text-[10px] text-muted-foreground">
                    {c.id}
                  </span>
                </Button>
              ))}
              {filtered.length === 0 && (
                <div className="py-6 text-center text-sm text-muted-foreground">
                  No matching commands.
                </div>
              )}
            </div>
          </ScrollArea>
        </div>
      </DialogContent>
    </Dialog>
  );
}
