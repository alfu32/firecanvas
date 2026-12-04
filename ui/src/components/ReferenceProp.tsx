/**
 * Editor of a property that names a stored entry (#140): a searchable list of
 * the existing names with "Add new…", which opens the matching dialog and
 * selects what was added there. Arrows move, Enter picks, Escape closes.
 */

import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Popover } from "radix-ui";

import { AiAccountsDialog } from "@/components/AiAccountsDialog";
import { ApiKeysDialog } from "@/components/ApiKeysDialog";
import { DataDialog } from "@/components/DataDialog";
import { Icon } from "@/components/Icon";
import { MailAccountsDialog } from "@/components/MailAccountsDialog";
import {
  addedName,
  entriesOf,
  initialActive,
  optionsFor,
  REFERENCES,
  step,
  type Option,
  type ReferenceEntry,
  type ReferenceTarget,
} from "@/components/reference";
import { Input } from "@/components/ui/input";
import { fetchSnapshot, onDocumentChanged, runCommand } from "@/ipc";
import type { Snapshot } from "@/types";

const LIST_COMMAND = { apikey: "apikey.list", "ai-account": "ai.account.list", "mail-account": "mail.account.list" } as const;

export function ReferenceProp({
  target,
  label,
  value,
  onCommit,
}: {
  target: ReferenceTarget;
  label: string;
  value: unknown;
  onCommit: (v: string) => void;
}) {
  const stored = typeof value === "string" ? value : "";
  const { noun } = REFERENCES[target];
  /** `null` until listed: nothing is marked missing before that. */
  const [entries, setEntries] = useState<ReferenceEntry[] | null>(null);
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  /** The entries when "Add new…" was chosen; non-null while the dialog is open. */
  const [adding, setAdding] = useState<ReferenceEntry[] | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const listId = useId();

  const load = useCallback(async (): Promise<ReferenceEntry[]> => {
    let listed: unknown;
    if (target === "db-connection") {
      const next = await fetchSnapshot();
      setSnapshot(next);
      const inside = (next.databases ?? []).map((d) => ({ name: d.name, driver: "in this document" }));
      listed = [...inside, ...(next.document.connections ?? [])];
    } else listed = await runCommand(LIST_COMMAND[target]);
    const next = entriesOf(target, listed);
    setEntries(next);
    return next;
  }, [target]);
  const reload = useCallback(() => void load().catch((err) => console.error(`listing ${noun}s failed:`, err)), [load, noun]);

  useEffect(() => {
    reload();
    // entries are also added and deleted from the ribbon's dialogs
    const stop = onDocumentChanged(reload);
    return () => void stop.then((off) => off()).catch(() => {});
  }, [reload]);

  const options = optionsFor(entries ?? [], query, stored);
  const current = Math.min(active, options.length - 1);
  const missing = !!stored && entries !== null && !entries.some((e) => e.name === stored);

  const show = () => {
    if (open) return;
    setQuery("");
    setActive(initialActive(optionsFor(entries ?? [], "", stored), "", stored));
    setOpen(true);
    reload();
  };
  const close = () => {
    setOpen(false);
    setQuery("");
  };
  const choose = (option: Option) => {
    close();
    if (option.kind === "add") return setAdding(entries ?? []);
    const name = option.kind === "entry" ? option.entry.name : "";
    if (name !== stored) onCommit(name);
  };
  const closeDialog = (stillOpen: boolean) => {
    if (stillOpen || !adding) return;
    setAdding(null);
    void load()
      .then((after) => {
        const name = addedName(adding, after);
        if (name) onCommit(name);
      })
      .catch((err) => console.error(`listing ${noun}s failed:`, err));
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!open) return show();
      setActive(step(current, e.key === "ArrowDown" ? 1 : -1, options.length));
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (!open) return show();
      choose(options[current]);
    } else if (e.key === "Escape" && open) {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Tab") close();
  };

  useEffect(() => {
    if (open) document.getElementById(`${listId}-${current}`)?.scrollIntoView({ block: "nearest" });
  }, [open, current, listId]);

  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <Popover.Root open={open} onOpenChange={(next) => !next && close()}>
        <Popover.Anchor asChild>
          <div className="relative">
            <Input
              ref={input}
              role="combobox"
              aria-label={label}
              aria-expanded={open}
              aria-controls={listId}
              aria-activedescendant={open ? `${listId}-${current}` : undefined}
              aria-invalid={missing}
              autoComplete="off"
              spellCheck={false}
              className="h-7 pr-6 pl-2 text-xs"
              placeholder={open ? stored || `search ${noun}s` : `choose ${noun}…`}
              value={open ? query : stored}
              onClick={show}
              onChange={(e) => {
                const next = e.target.value;
                setQuery(next);
                setActive(initialActive(optionsFor(entries ?? [], next, stored), next, stored));
                setOpen(true);
              }}
              onBlur={close}
              onKeyDown={onKeyDown}
            />
            <span aria-hidden className="pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[9px] text-muted-foreground">
              ▼
            </span>
          </div>
        </Popover.Anchor>
        <Popover.Portal>
          <Popover.Content
            align="start"
            sideOffset={4}
            className="z-50 max-h-60 w-(--radix-popover-trigger-width) min-w-56 overflow-y-auto rounded-md border bg-popover p-1 text-xs text-popover-foreground shadow-md"
            onOpenAutoFocus={(e) => e.preventDefault()}
            onCloseAutoFocus={(e) => e.preventDefault()}
            onInteractOutside={(e) => e.target === input.current && e.preventDefault()}
            // the field keeps the focus while the list is used
            onMouseDown={(e) => e.preventDefault()}
          >
            <div role="listbox" id={listId} aria-label={`${noun}s`}>
              {options.map((option, i) => (
                <div
                  key={option.kind === "entry" ? `entry:${option.entry.name}` : option.kind}
                  id={`${listId}-${i}`}
                  role="option"
                  aria-selected={i === current}
                  className={`flex cursor-pointer items-center gap-2 rounded px-2 py-1 ${i === current ? "bg-accent text-accent-foreground" : ""} ${option.kind === "add" ? "border-t" : ""}`}
                  onMouseMove={() => setActive(i)}
                  onClick={() => choose(option)}
                >
                  {option.kind === "entry" ? (
                    <>
                      <span className={option.entry.name === stored ? "font-semibold" : ""}>{option.entry.name}</span>
                      <span className="ml-auto truncate text-muted-foreground">{option.entry.detail}</span>
                    </>
                  ) : option.kind === "none" ? (
                    <span className="text-muted-foreground">(none)</span>
                  ) : (
                    <>
                      <Icon name="property-add" size={12} /> Add new…
                    </>
                  )}
                </div>
              ))}
            </div>
            {entries !== null && !options.some((o) => o.kind === "entry") && (
              <p className="px-2 py-1 text-muted-foreground">{query ? "No match." : `No ${noun} yet.`}</p>
            )}
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
      {missing && (
        <span role="status" className="text-[11px] text-destructive">
          Missing: no {noun} named “{stored}”.
        </span>
      )}
      {adding && target === "apikey" && <ApiKeysDialog open onOpenChange={closeDialog} />}
      {adding && target === "ai-account" && <AiAccountsDialog open onOpenChange={closeDialog} />}
      {adding && target === "mail-account" && <MailAccountsDialog open onOpenChange={closeDialog} />}
      {adding && target === "db-connection" && (
        <DataDialog
          open
          onOpenChange={closeDialog}
          connections={snapshot?.document.connections ?? []}
          databases={snapshot?.databases ?? []}
          granted={snapshot?.permissions?.granted ?? []}
          onChanged={reload}
        />
      )}
    </div>
  );
}
