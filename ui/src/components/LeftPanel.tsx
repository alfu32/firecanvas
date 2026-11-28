/**
 * Left tool panel (DESIGN.md §4.2, ArtCraft workspace layout): a search box
 * above scrolling, collapsible tool sections. Search matches section, label
 * and command id, all words, ignoring case; empty sections disappear.
 */

import { useState } from "react";

import type { ActionGroup } from "@/actions";
import { Icon } from "@/components/Icon";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

export function filterGroups(groups: ActionGroup[], query: string): ActionGroup[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return groups;
  return groups
    .map((g) => ({
      ...g,
      actions: g.actions.filter((a) => {
        const hay = `${g.label} ${a.label} ${a.id}`.toLowerCase();
        return words.every((w) => hay.includes(w));
      }),
    }))
    .filter((g) => g.actions.length > 0);
}

export function LeftPanel({ groups }: { groups: ActionGroup[] }) {
  const [query, setQuery] = useState("");
  const [closed, setClosed] = useState<Record<string, boolean>>({});
  const shown = filterGroups(groups, query);

  return (
    <aside className="flex h-full flex-col bg-background">
      <div className="border-b p-2">
        <Input
          className="h-7 text-xs"
          placeholder="Search tools…"
          aria-label="Search tools"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && setQuery("")}
        />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-1">
        {shown.map((group) => {
          const open = query !== "" || !closed[group.id];
          return (
            <section key={group.id} className="mb-1">
              <button
                type="button"
                aria-expanded={open}
                onClick={() => setClosed((c) => ({ ...c, [group.id]: !c[group.id] }))}
                className="flex w-full items-center gap-1 rounded px-1.5 py-1 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground hover:bg-accent"
              >
                <span className="w-3">{open ? "▾" : "▸"}</span>
                {group.label}
              </button>
              {open &&
                group.actions.map((a) => (
                  <button
                    key={a.id}
                    type="button"
                    title={a.title}
                    aria-disabled={a.disabled}
                    aria-pressed={a.active}
                    onClick={() => !a.disabled && a.run()}
                    className={cn(
                      "flex w-full items-center gap-2 rounded px-2 py-1 text-left text-xs",
                      a.disabled ? "opacity-40" : "hover:bg-accent",
                      a.active && "bg-accent font-medium",
                    )}
                  >
                    <Icon name={a.icon} size={14} className="shrink-0" />
                    <span className="truncate">{a.label}</span>
                  </button>
                ))}
            </section>
          );
        })}
        {shown.length === 0 && <p className="p-3 text-xs text-muted-foreground">No tool matches “{query}”.</p>}
      </div>
    </aside>
  );
}
