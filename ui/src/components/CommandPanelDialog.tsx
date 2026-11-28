/**
 * Command panel (M13, Ctrl+Shift+P): fuzzy search over the application's
 * actions and over the registry commands that need no arguments, grouped by
 * category, with their icons and keys; and the keyboard shortcut editor.
 */

import { useEffect, useMemo, useState } from "react";

import type { ActionGroup } from "@/actions";
import { Icon, type IconName } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { fuzzyFilter } from "@/fuzzy";
import { fetchCommands, runCommand } from "@/ipc";
import {
  comboFromEvent,
  comboOf,
  conflictsOf,
  formatCombo,
  isCustom,
  KEYBINDINGS,
  setBinding,
} from "@/keybindings";
import type { CommandInfo } from "@/types";

const OPEN_EVENT = "firecanvas:command-panel";

export function listenForCommandPanel(open: () => void): () => void {
  const handler = () => open();
  window.addEventListener(OPEN_EVENT, handler);
  return () => window.removeEventListener(OPEN_EVENT, handler);
}

interface Item {
  id: string;
  title: string;
  category: string;
  icon: IconName;
  keys: string;
  run: () => void;
}

/** The keys bound to an action or command id. */
function keysFor(id: string): string {
  return KEYBINDINGS.filter((entry) => {
    if (entry.id === id) return true;
    return entry.target.kind === "command" && entry.target.commandId === id && !entry.perSelected && !entry.perInstance;
  })
    .map((entry) => comboOf(entry))
    .filter(Boolean)
    .map(formatCombo)
    .join(", ");
}

export function CommandPanelDialog({
  openState,
  onOpenChange,
  actions,
  onCommandRun,
}: {
  openState: boolean;
  onOpenChange: (open: boolean) => void;
  /** The ribbon's action groups. */
  actions: ActionGroup[];
  onCommandRun: () => void;
}) {
  const [commands, setCommands] = useState<CommandInfo[]>([]);
  const [filter, setFilter] = useState("");
  const [cursor, setCursor] = useState(0);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!openState) return;
    setFilter("");
    setCursor(0);
    setError(null);
    if (commands.length === 0) void fetchCommands().then(setCommands).catch(() => {});
  }, [openState]);

  const items = useMemo<Item[]>(() => {
    const own: Item[] = actions.flatMap((group) =>
      group.actions
        .filter((a) => !a.disabled && a.id !== "ui.commandPanel")
        .map((a) => ({
          id: a.id,
          title: a.label,
          category: group.label,
          icon: a.icon,
          keys: keysFor(a.id),
          run: () => {
            onOpenChange(false);
            a.run();
          },
        })),
    );
    const taken = new Set(own.map((i) => i.id));
    const direct: Item[] = commands
      .filter((c) => !taken.has(c.id) && !c.id.startsWith("history.") && !(c.args as { required?: string[] }).required?.length)
      // without arguments only these do something sensible
      .filter((c) => ["document.undo", "document.redo", "prototype.edit.exit", "zoom.in", "zoom.out", "zoom.reset"].includes(c.id))
      .map((c) => ({
        id: c.id,
        title: c.title,
        category: c.category,
        icon: c.icon as IconName,
        keys: keysFor(c.id),
        run: () => {
          void runCommand(c.id)
            .then(() => {
              onOpenChange(false);
              onCommandRun();
            })
            .catch((err) => setError(String(err)));
        },
      }));
    return [...own, ...direct];
  }, [actions, commands, onOpenChange, onCommandRun]);

  const shown = fuzzyFilter(items, filter, (i) => [i.title, `${i.category} ${i.title}`, i.id]);
  const selected = Math.min(cursor, shown.length - 1);

  return (
    <Dialog open={openState} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl grid-cols-[minmax(0,1fr)] p-0 sm:max-w-xl">
        <DialogHeader className="px-4 pt-4">
          <DialogTitle>Command panel</DialogTitle>
          <DialogDescription>Run any action, or change its keyboard shortcut.</DialogDescription>
        </DialogHeader>
        <Tabs defaultValue="commands" className="px-4 pb-4">
          <TabsList>
            <TabsTrigger value="commands">Commands</TabsTrigger>
            <TabsTrigger value="keys">Keyboard shortcuts</TabsTrigger>
          </TabsList>
          <TabsContent value="commands" className="flex flex-col gap-2">
            <Input
              autoFocus
              placeholder="Type to search…"
              aria-label="Search commands"
              value={filter}
              onChange={(e) => {
                setFilter(e.target.value);
                setCursor(0);
              }}
              onKeyDown={(e) => {
                if (e.key === "ArrowDown") setCursor(Math.min(selected + 1, shown.length - 1));
                else if (e.key === "ArrowUp") setCursor(Math.max(selected - 1, 0));
                else if (e.key === "Enter") shown[selected]?.run();
                else return;
                e.preventDefault();
              }}
            />
            <div className="h-[46vh] overflow-y-auto">
              {shown.map((item, i) => (
                <div key={item.id}>
                  {filter === "" && item.category !== shown[i - 1]?.category && (
                    <div className="px-2 pt-2 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground">
                      {item.category}
                    </div>
                  )}
                  <button
                    type="button"
                    ref={i === selected ? (el) => el?.scrollIntoView({ block: "nearest" }) : undefined}
                    className={`flex w-full items-center gap-2.5 rounded px-2 py-1 text-left text-sm ${i === selected ? "bg-accent" : "hover:bg-accent/50"}`}
                    onPointerMove={() => setCursor(i)}
                    onClick={item.run}
                  >
                    <Icon name={item.icon} size={15} className="shrink-0 text-muted-foreground" />
                    <span className="truncate">{item.title}</span>
                    {filter !== "" && <span className="text-[11px] text-muted-foreground">{item.category}</span>}
                    <span className="ml-auto font-mono text-[11px] text-muted-foreground">{item.keys}</span>
                  </button>
                </div>
              ))}
              {shown.length === 0 && <div className="py-6 text-center text-sm text-muted-foreground">No matching commands.</div>}
            </div>
            {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
          </TabsContent>
          <TabsContent value="keys">
            <ShortcutEditor />
          </TabsContent>
        </Tabs>
      </DialogContent>
    </Dialog>
  );
}

/** One row per binding: press the button, then the new keys. */
function ShortcutEditor() {
  const [listening, setListening] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [, setVersion] = useState(0);

  useEffect(() => {
    if (!listening) return;
    const onKey = (ev: KeyboardEvent) => {
      // the keys being recorded must not run anything or close the dialog
      ev.preventDefault();
      ev.stopImmediatePropagation();
      const combo = comboFromEvent(ev);
      if (!combo) return;
      const clash = conflictsOf(listening, combo)[0];
      if (clash) {
        setMessage(`${formatCombo(combo)} is already used by “${clash.description}”.`);
      } else {
        setBinding(listening, combo);
        setMessage(null);
      }
      setListening(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [listening]);

  const change = (id: string, combo: null | undefined) => {
    setBinding(id, combo);
    setMessage(null);
    setVersion((v) => v + 1);
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="h-[48vh] overflow-y-auto pr-4">
        {KEYBINDINGS.map((entry) => (
          <div key={entry.id} className="flex items-center gap-2 py-0.5 text-xs">
            <span className="min-w-0 flex-1 truncate" title={entry.id}>
              {entry.description}
            </span>
            <Button
              variant={listening === entry.id ? "secondary" : "outline"}
              size="sm"
              className="h-6 w-36 font-mono text-[11px]"
              aria-label={`Change the shortcut for ${entry.description}`}
              onClick={() => setListening(entry.id)}
            >
              {listening === entry.id ? "press keys…" : formatCombo(comboOf(entry))}
            </Button>
            <Button variant="ghost" size="icon-xs" aria-label="No shortcut" title="No shortcut" onClick={() => change(entry.id, null)}>
              <Icon name="unlink" size={12} />
            </Button>
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label="Reset to default"
              title="Reset to default"
              disabled={!isCustom(entry.id)}
              onClick={() => change(entry.id, undefined)}
            >
              <Icon name="revert" size={12} />
            </Button>
          </div>
        ))}
      </div>
      <p role="status" className="min-h-4 text-xs text-destructive">
        {message}
      </p>
    </div>
  );
}
