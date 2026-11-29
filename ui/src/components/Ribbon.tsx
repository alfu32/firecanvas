/**
 * Ribbon (DESIGN.md §4.2, ArtCraft workspace layout): a title row with the
 * file actions and command search, tab strip, and one horizontally scrolling
 * strip of labelled groups. The height never grows with the content.
 */

import { useState } from "react";

import type { ActionGroup, buildActionGroups, UiAction } from "@/actions";
import { Icon } from "@/components/Icon";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

type Groups = ReturnType<typeof buildActionGroups>;

const TABS = ["Home", "Insert", "Streams", "Objects", "View"] as const;
type Tab = (typeof TABS)[number];

const isStream = (group: ActionGroup) => group.label.startsWith("Stream");

function tabGroups(tab: Tab, g: Groups): ActionGroup[] {
  switch (tab) {
    case "Home":
      return [g.draw, g.edit];
    case "Insert":
      return [g.draw, ...g.shapes.filter((s) => !isStream(s))];
    case "Streams":
      return g.shapes.filter(isStream);
    case "Objects":
      return [g.objects, g.data];
    case "View":
      return [g.view];
  }
}

function pick(group: ActionGroup, ...ids: string[]): UiAction[] {
  return group.actions.filter((a) => ids.includes(a.id));
}

export function Ribbon({ groups, title }: { groups: Groups; title: string }) {
  const [tab, setTab] = useState<Tab>("Home");
  return (
    <header className="shrink-0 border-b bg-background">
      <div className="flex h-9 items-center gap-1 border-b px-2">
        <span className="mr-2 text-xs font-semibold">FireCanvas</span>
        {groups.file.actions.map((a) => (
          <IconButton key={a.id} action={a} />
        ))}
        <span className="min-w-0 flex-1 truncate px-3 text-center font-mono text-[11px] text-muted-foreground">
          {title}
        </span>
        {pick(groups.view, "view.theme", "ui.commandPanel").map((a) => (
          <IconButton key={a.id} action={a} />
        ))}
      </div>
      <nav className="flex gap-0.5 px-2 pt-1" role="tablist">
        {TABS.map((t) => (
          <button
            key={t}
            type="button"
            role="tab"
            aria-selected={tab === t}
            onClick={() => setTab(t)}
            className={cn(
              "rounded-t-md px-3 py-1 text-xs",
              tab === t ? "bg-muted font-medium" : "text-muted-foreground hover:text-foreground",
            )}
          >
            {t}
          </button>
        ))}
      </nav>
      <div
        className="flex h-[84px] items-stretch overflow-x-auto overflow-y-hidden bg-muted/40 px-1 [scrollbar-width:thin]"
        // long strips scroll horizontally with the ordinary mouse wheel
        onWheel={(ev) => (ev.currentTarget.scrollLeft += ev.deltaY)}
      >
        {tabGroups(tab, groups).map((group) => (
          <div key={group.id} className="flex shrink-0 flex-col justify-between border-r px-1.5 py-1 last:border-r-0">
            <div className="flex gap-0.5">
              {group.actions.map((a) => (
                <RibbonButton key={a.id} action={a} />
              ))}
            </div>
            <span className="whitespace-nowrap text-center text-[10px] text-muted-foreground">{group.label}</span>
          </div>
        ))}
      </div>
    </header>
  );
}

function RibbonButton({ action }: { action: UiAction }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={action.label}
          aria-pressed={action.active}
          aria-disabled={action.disabled}
          onClick={() => !action.disabled && action.run()}
          className={cn(
            "flex h-12 min-w-14 flex-col items-center justify-center gap-0.5 rounded-md px-1.5",
            action.disabled ? "opacity-40" : "hover:bg-accent",
            action.active && "bg-accent ring-1 ring-ring/60",
          )}
        >
          <Icon name={action.icon} size={18} />
          <span className="max-w-24 truncate text-[11px] leading-tight">{action.label}</span>
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom">{action.title}</TooltipContent>
    </Tooltip>
  );
}

function IconButton({ action }: { action: UiAction }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={action.label}
          aria-disabled={action.disabled}
          onClick={() => !action.disabled && action.run()}
          className={cn("rounded-md p-1.5", action.disabled ? "opacity-40" : "hover:bg-accent")}
        >
          <Icon name={action.icon} size={15} />
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom">{action.title}</TooltipContent>
    </Tooltip>
  );
}
