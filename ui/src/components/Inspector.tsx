/**
 * Right inspector (M5 shell): selection properties (geometry via
 * `entity.update` through the registry), and the component-UI demo tab that
 * proves the D-014/D-015 uirender pipeline. Connection manager, script
 * editor integration etc. land in later milestones.
 */

import { useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { runCommand } from "@/ipc";
import type { Entity, Snapshot } from "@/types";
import { UiTreeRenderer } from "@/uirender/Renderer";
import { DEMO_UI_TREE } from "@/uirender/demo";
import type { UiEvent } from "@/uirender/types";

interface InspectorProps {
  snapshot: Snapshot | null;
  onCommandRun: () => void;
}

export function Inspector({ snapshot, onCommandRun }: InspectorProps) {
  const selected = (snapshot?.document.entities ?? []).filter((e) =>
    (snapshot?.selection ?? []).includes(e.id),
  );

  return (
    <div className="flex h-full flex-col bg-background">
      <Tabs defaultValue="properties" className="flex h-full flex-col gap-0">
        <TabsList className="mx-2 mt-2">
          <TabsTrigger value="properties">Properties</TabsTrigger>
          <TabsTrigger value="component-ui">Component UI</TabsTrigger>
        </TabsList>

        <TabsContent value="properties" className="min-h-0 flex-1">
          <ScrollArea className="h-full">
            <div className="flex flex-col gap-3 p-3">
              {selected.length === 0 && (
                <EmptyHint
                  icon="cursor"
                  text="Nothing selected. Click an entity on the canvas (drag empty space to pan, wheel to zoom)."
                />
              )}
              {selected.map((e) => (
                <EntityCard key={e.id} entity={e} onCommandRun={onCommandRun} />
              ))}
            </div>
          </ScrollArea>
        </TabsContent>

        <TabsContent value="component-ui" className="min-h-0 flex-1">
          <ScrollArea className="h-full">
            <div className="flex flex-col gap-3 p-3">
              <p className="text-xs text-muted-foreground">
                Demo of <code className="font-mono">ui/src/uirender</code>: a
                serialized <code className="font-mono">UiNode</code> tree
                reconciled against the ComponentRegistry into the app's real
                shadcn/ui components (D-014/D-015). In M6 this tree arrives
                from script JSX hooks.
              </p>
              <ComponentUiDemo />
            </div>
          </ScrollArea>
        </TabsContent>
      </Tabs>
    </div>
  );
}

function EmptyHint({ icon, text }: { icon: "cursor"; text: string }) {
  return (
    <div className="flex flex-col items-center gap-2 rounded-lg border border-dashed p-6 text-center">
      <Icon name={icon} size={20} className="text-muted-foreground" />
      <span className="text-xs text-muted-foreground">{text}</span>
    </div>
  );
}

function EntityCard({ entity, onCommandRun }: { entity: Entity; onCommandRun: () => void }) {
  // Local editable mirror; commits via entity.update (registry command).
  const [draft, setDraft] = useState({
    x: entity.anchor.x,
    y: entity.anchor.y,
    w: entity.size.width,
    h: entity.size.height,
  });

  const commit = async () => {
    try {
      await runCommand("entity.update", { id: entity.id, ...draft });
      onCommandRun();
    } catch (err) {
      console.error("entity.update failed:", err);
    }
  };

  const remove = async () => {
    try {
      await runCommand("entity.delete", { id: entity.id });
      onCommandRun();
    } catch (err) {
      console.error("entity.delete failed:", err);
    }
  };

  const field = (label: string, key: keyof typeof draft) => (
    <label className="flex items-center gap-1.5">
      <span className="w-4 text-xs text-muted-foreground">{label}</span>
      <Input
        className="h-7 flex-1 px-2 font-mono text-xs"
        type="number"
        value={Number(draft[key].toFixed(2))}
        onChange={(e) => setDraft((d) => ({ ...d, [key]: Number(e.target.value) }))}
        onBlur={() => void commit()}
        onKeyDown={(e) => e.key === "Enter" && void commit()}
      />
    </label>
  );

  return (
    <div className="flex flex-col gap-2.5 rounded-lg border bg-card p-3">
      <div className="flex items-center justify-between">
        <span className="text-xs font-medium">
          {entity.kind} <span className="font-mono text-muted-foreground">#{entity.id}</span>
        </span>
        <Button variant="ghost" size="icon-xs" aria-label="Delete entity" onClick={() => void remove()}>
          <Icon name="trash" size={13} />
        </Button>
      </div>
      <div className="grid grid-cols-2 gap-2">
        {field("x", "x")}
        {field("y", "y")}
        {field("w", "w")}
        {field("h", "h")}
      </div>
      {entity.text && (
        <div className="truncate font-mono text-[11px] text-muted-foreground">
          “{entity.text.content}”
        </div>
      )}
    </div>
  );
}

/** Renders the demo UiNode tree; events are echoed into a log list. */
function ComponentUiDemo() {
  const [events, setEvents] = useState<string[]>([]);
  const onUiEvent = (ev: UiEvent) => {
    setEvents((prev) =>
      [`${ev.component}(${ev.key}) → ${JSON.stringify(ev.value)}`, ...prev].slice(0, 8),
    );
  };
  return (
    <div className="flex flex-col gap-3">
      <UiTreeRenderer nodes={DEMO_UI_TREE} onUiEvent={onUiEvent} />
      {events.length > 0 && (
        <div className="rounded-lg border bg-card p-3">
          <div className="mb-1.5 text-xs font-medium uppercase tracking-wide text-muted-foreground">
            UiEvent log (→ backend → script in M6)
          </div>
          <ul className="flex flex-col gap-1 font-mono text-[11px] text-muted-foreground">
            {events.map((line, i) => (
              <li key={i}>{line}</li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
