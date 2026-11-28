/**
 * Right inspector (M5.10): full per-entity property editors writing through
 * the `entity.update` registry command (DESIGN.md §8.1 — thin dispatch, no
 * bespoke backend calls), plus the component-UI demo tab proving the
 * D-014/D-015 uirender pipeline.
 *
 * Editors: anchor x/y, size w/h, rotation, fill + stroke (color with a None
 * toggle — `entity.update` accepts explicit `null` to clear), stroke width,
 * opacity slider, and for text entities: content, font size, font weight.
 *
 * Known backend gap (reported for the coordinator): `EntityPatch`
 * (src-tauri/src/state.rs) has no `font_weight`/`text_color` fields — the
 * font-weight editor is rendered disabled until the backend grows them.
 */

import { useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { PrototypeBrowser } from "@/components/PrototypeBrowser";
import { PrototypeProperties } from "@/components/PrototypeProperties";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Slider } from "@/components/ui/slider";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { runCommand, scriptUiEvent } from "@/ipc";
import type { Entity, InstanceNode, Rgba, Snapshot } from "@/types";
import type { PrototypesState } from "@/prototypes/api";
import type { PrototypeSummary } from "@/types";
import { UiTreeRenderer } from "@/uirender/Renderer";
import { DEMO_UI_TREE } from "@/uirender/demo";
import type { UiEvent } from "@/uirender/types";
import type { ScriptFrameState } from "@/types";
import { InstanceEditor } from "@/components/InstanceEditor";

interface InspectorProps {
  snapshot: Snapshot | null;
  /** Prototype registry state (App-owned hook; shared with the canvas). */
  prototypes: PrototypesState;
  /** World point where new instances are placed (viewport center). */
  placement: { x: number; y: number };
  /** Open the prototype editor (14.5). */
  onEditPrototype: (prototype: PrototypeSummary) => void;
  /** M16 (16.4): double-click a browser row → insert-placement mode. */
  onInsertPlacement?: (prototype: PrototypeSummary) => void;
  /** M16 (16.5): selected instance ids (the §5.4 SelectionTarget instance half). */
  selectedInstances?: number[];
  /** M16 (16.5): document root instances (`document.instances`). */
  instances?: InstanceNode[] | null;
  /** M16 (16.5): active edit context (prototype id or null). */
  editContextId?: number | null;
  /** M16 (16.5): enter in-place editing (double-click instance parity). */
  onEnterEditContext?: (prototypeId: number) => void;
  /** M16 (16.5): instance selection changed (clearing after delete/explode). */
  onInstanceSelectionChange?: (ids: number[]) => void;
  onCommandRun: () => void;
}

export function Inspector({
  snapshot,
  prototypes,
  placement,
  onEditPrototype,
  onInsertPlacement,
  onCommandRun,
  selectedInstances,
  instances,
  editContextId,
  onEnterEditContext,
  onInstanceSelectionChange,
}: InspectorProps) {
  const selected = (snapshot?.document.entities ?? []).filter((e) =>
    (snapshot?.selection ?? []).includes(e.id),
  );
  // M16 (16.5): instance targets of the selection (§5.4 SelectionTarget) —
  // searched over document roots AND definition-owned children.
  const instanceRoots = [...(instances ?? []), ...prototypes.prototypes.flatMap((p) => p.children ?? [])];
  const selectedInstanceNodes = (selectedInstances ?? [])
    .map((id) => findInstanceNode(instanceRoots, id))
    .filter((n): n is InstanceNode => n != null);

  // §5.4 inspector distinction: edited prototype / root scene context line
  const editContextPrototype =
    editContextId != null ? prototypes.prototypes.find((p) => p.id === editContextId) ?? null : null;

  return (
    <div className="flex h-full flex-col bg-background">
      <Tabs defaultValue="properties" className="flex h-full flex-col gap-0">
        <TabsList className="mx-2 mt-2">
          <TabsTrigger value="properties">Properties</TabsTrigger>
          <TabsTrigger value="component-ui">Component UI</TabsTrigger>
          <TabsTrigger value="prototypes">Prototypes</TabsTrigger>
        </TabsList>

        <TabsContent value="properties" className="min-h-0 flex-1">
          <ScrollArea className="h-full">
            <div className="flex flex-col gap-3 p-3">
              {editContextPrototype && (
                <div className="flex items-center gap-1.5 rounded-md bg-muted/50 px-2 py-1 text-[11px] text-muted-foreground">
                  <Icon name="prototype" size={12} />
                  editing <span className="font-medium text-foreground">{editContextPrototype.name}</span> in place
                </div>
              )}
              {!editContextPrototype && (selected.length > 0 || selectedInstanceNodes.length > 0) && (
                <div className="flex items-center gap-1.5 rounded-md bg-muted/50 px-2 py-1 text-[11px] text-muted-foreground">
                  <Icon name="cursor" size={12} />
                  root scene
                </div>
              )}
              {selected.length === 0 && selectedInstanceNodes.length === 0 && (
                <EmptyHint
                  icon="cursor"
                  text="Nothing selected. Click an entity or instance to select, drag empty space for marquee (shift adds), middle-drag or space+drag to pan. Double-click an instance to edit its prototype in place."
                />
              )}
              {selectedInstanceNodes.map((n) => (
                <InstanceEditor
                  key={`instance-${n.id}`}
                  instance={n}
                  prototype={prototypes.prototypes.find((p) => p.id === n.prototype)}
                  editContextId={editContextId}
                  onEnterEditContext={onEnterEditContext}
                  onCommandRun={onCommandRun}
                  onInstanceSelectionChange={onInstanceSelectionChange}
                />
              ))}
              {selected.map((e) => (
                <EntityEditor
                  key={e.id}
                  entity={e}
                  frame={(snapshot?.script_frames ?? []).find((f) => f.entity_id === e.id)}
                  prototypes={prototypes}
                  entities={snapshot?.document.entities ?? []}
                  onCommandRun={onCommandRun}
                />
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
                shadcn/ui components (D-014/D-015). Live scripted-entity
                panels render per entity in the Properties tab (M6.12).
              </p>
              <ComponentUiDemo />
            </div>
          </ScrollArea>
        </TabsContent>

        <TabsContent value="prototypes" className="min-h-0 flex-1">
          <PrototypeBrowser
            state={prototypes}
            placement={placement}
            onEdit={onEditPrototype}
            onInsertPlacement={onInsertPlacement}
            onCommandRun={onCommandRun}
          />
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

/** Depth-first instance-node lookup (document roots + definition children). */
function findInstanceNode(nodes: InstanceNode[], id: number): InstanceNode | null {
  for (const n of nodes) {
    if (n.id === id) return n;
    const inChild = findInstanceNode(n.children ?? [], id);
    if (inChild) return inChild;
  }
  return null;
}

// -------------------------------------------------------------- color utils

/** `[r,g,b,a]` → `#rrggbb` (alpha preserved separately on write-back). */
function rgbaToHex(c: Rgba): string {
  const hex = (v: number) => v.toString(16).padStart(2, "0");
  return `#${hex(c[0])}${hex(c[1])}${hex(c[2])}`;
}

/** `#rrggbb` (or 3-digit) → `[r,g,b,a]`, keeping `alpha` from the old color. */
function hexToRgba(hex: string, alpha: number): Rgba | null {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return null;
  let h = m[1];
  if (h.length === 3) h = h.split("").map((c) => c + c).join("");
  return [
    parseInt(h.slice(0, 2), 16),
    parseInt(h.slice(2, 4), 16),
    parseInt(h.slice(4, 6), 16),
    alpha,
  ];
}

// ------------------------------------------------------------ field widgets

/** Number field: local string draft, commit on blur/Enter, revert on junk. */
function NumberField({
  label,
  value,
  onCommit,
  step = 1,
  min,
  max,
  disabled,
}: {
  label: string;
  value: number;
  onCommit: (v: number) => void;
  step?: number;
  min?: number;
  max?: number;
  disabled?: boolean;
}) {
  const [text, setText] = useState(String(round2(value)));
  useEffect(() => setText(String(round2(value))), [value]);

  const commit = () => {
    const v = Number(text);
    if (text.trim() === "" || !Number.isFinite(v)) {
      setText(String(round2(value)));
      return;
    }
    const clamped = Math.min(max ?? Infinity, Math.max(min ?? -Infinity, v));
    setText(String(round2(clamped)));
    onCommit(clamped);
  };

  return (
    <label className="flex items-center gap-1.5">
      <span className="w-9 text-xs text-muted-foreground">{label}</span>
      <Input
        className="h-7 flex-1 px-2 font-mono text-xs"
        type="number"
        step={step}
        min={min}
        max={max}
        disabled={disabled}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
    </label>
  );
}

function round2(v: number): number {
  return Math.round(v * 100) / 100;
}

/**
 * Color field: native color input + a None toggle (entity.update accepts
 * explicit `null` to clear fill/stroke). Alpha of an existing color is kept.
 */
function ColorField({
  label,
  color,
  onCommit,
}: {
  label: string;
  color: Rgba | null;
  onCommit: (next: Rgba | null) => void;
}) {
  const hex = color ? rgbaToHex(color) : "#ffffff";
  return (
    <div className="flex items-center gap-1.5">
      <span className="w-9 text-xs text-muted-foreground">{label}</span>
      <label
        className="relative h-7 w-9 shrink-0 cursor-pointer overflow-hidden rounded-md border"
        title={color ? rgbaToHex(color) : "none"}
      >
        <input
          type="color"
          className="absolute -inset-2 h-[calc(100%+16px)] w-[calc(100%+16px)] cursor-pointer"
          value={hex}
          onChange={(e) => onCommit(hexToRgba(e.target.value, color?.[3] ?? 255))}
        />
      </label>
      <Button
        variant={color == null ? "secondary" : "ghost"}
        size="sm"
        className="h-7 px-2 text-xs"
        onClick={() => onCommit(color == null ? hexToRgba(hex, 255) : null)}
        title={color == null ? "Set a color" : "Clear (writes fill/stroke: null through entity.update)"}
      >
        {color == null ? "none" : "clear"}
      </Button>
    </div>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <div className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">{title}</div>
      {children}
    </div>
  );
}

// ------------------------------------------------------------ entity editor

/** Patch via the registry; errors surface in the console (badge UI later). */
async function patchEntity(id: number, patch: Record<string, unknown>, onCommandRun: () => void) {
  try {
    await runCommand("entity.update", { id, ...patch });
    onCommandRun();
  } catch (err) {
    console.error("entity.update failed:", err);
  }
}

function EntityEditor({
  entity,
  frame,
  prototypes,
  entities,
  onCommandRun,
}: {
  entity: Entity;
  /** This entity's latest script-host output (null when none yet). */
  frame: ScriptFrameState | null | undefined;
  prototypes: PrototypesState;
  entities: Entity[];
  onCommandRun: () => void;
}) {
  const commit = (patch: Record<string, unknown>) => void patchEntity(entity.id, patch, onCommandRun);
  const remove = async () => {
    try {
      await runCommand("entity.delete", { id: entity.id });
      onCommandRun();
    } catch (err) {
      console.error("entity.delete failed:", err);
    }
  };

  const isText = entity.kind === "Text" || entity.text != null;
  const geoDisabled = entity.kind === "Line" || entity.kind === "Ink"; // points-driven

  return (
    <div className="flex flex-col gap-3 rounded-lg border bg-card p-3">
      <div className="flex items-center justify-between">
        <span className="flex items-center gap-1.5 text-xs font-medium">
          {entity.kind} <span className="font-mono text-muted-foreground">#{entity.id}</span>
          {frame?.error && (
            <Tooltip>
              <TooltipTrigger asChild>
                <span
                  role="status"
                  className="inline-flex items-center gap-1 rounded bg-destructive/15 px-1.5 py-0.5 text-[10px] font-medium text-destructive"
                >
                  <Icon name="script" size={10} />
                  script error
                </span>
              </TooltipTrigger>
              <TooltipContent side="left" className="max-w-72">
                <span className="font-mono text-[10px]">{frame.error.kind}</span>:
                {frame.error.message}
                {frame.error.detail ? ` — ${frame.error.detail}` : ""}
              </TooltipContent>
            </Tooltip>
          )}
        </span>
        <Button variant="ghost" size="icon-xs" aria-label="Delete entity" onClick={() => void remove()}>
          <Icon name="trash" size={13} />
        </Button>
      </div>

      {/* ---- live script panel (M6.12): error detail + component UI tree ---- */}
      {frame && (
        <ScriptPanel frame={frame} onCommandRun={onCommandRun} />
      )}

      {/* ---- prototype properties (14.6) for scripted instances ---- */}
      {entity.kind === "Scripted" && (
        <PrototypeProperties
          entity={entity}
          prototypes={prototypes.prototypes}
          entities={entities}
          onCommandRun={onCommandRun}
        />
      )}

      <Section title={geoDisabled ? "Geometry (points-driven)" : "Geometry"}>
        <div className="grid grid-cols-2 gap-x-2">
          <NumberField label="x" value={entity.anchor.x} step={1} onCommit={(v) => commit({ x: v })} />
          <NumberField label="y" value={entity.anchor.y} step={1} onCommit={(v) => commit({ y: v })} />
          <NumberField
            label="w"
            value={entity.size.width}
            step={1}
            min={1}
            disabled={geoDisabled}
            onCommit={(v) => commit({ w: v })}
          />
          <NumberField
            label="h"
            value={entity.size.height}
            step={1}
            min={1}
            disabled={geoDisabled}
            onCommit={(v) => commit({ h: v })}
          />
          <NumberField
            label="rot"
            value={entity.rotation_deg}
            step={1}
            min={-180}
            max={180}
            onCommit={(v) => commit({ rotation_deg: v })}
          />
        </div>
      </Section>

      <Section title="Appearance">
        <ColorField label="fill" color={entity.style.fill} onCommit={(c) => commit({ fill: c })} />
        <ColorField label="stroke" color={entity.style.stroke} onCommit={(c) => commit({ stroke: c })} />
        <NumberField
          label="width"
          value={entity.style.stroke_width}
          step={0.5}
          min={0}
          onCommit={(v) => commit({ stroke_width: v })}
        />
        <div className="flex items-center gap-2">
          <span className="w-9 shrink-0 text-xs text-muted-foreground">opac</span>
          <Slider
            className="flex-1"
            min={0}
            max={100}
            step={1}
            value={[Math.round(entity.style.opacity * 100)]}
            onValueCommit={([v]) => commit({ opacity: v / 100 })}
          />
          <span className="w-8 text-right font-mono text-[11px] text-muted-foreground">
            {Math.round(entity.style.opacity * 100)}%
          </span>
        </div>
      </Section>

      {isText && (
        <Section title="Text">
          <Input
            className="h-7 px-2 text-xs"
            defaultValue={entity.text?.content ?? ""}
            placeholder="Text content"
            onBlur={(e) => {
              if (e.target.value !== (entity.text?.content ?? "")) commit({ text: e.target.value });
            }}
            onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
          />
          <NumberField
            label="size"
            value={entity.style.font_size}
            step={1}
            min={1}
            onCommit={(v) => commit({ font_size: v })}
          />
          {/* Backend gap: EntityPatch has no font_weight field yet (reported).
              Rendered disabled rather than silently dropping the edit. */}
          <Tooltip>
            <TooltipTrigger asChild>
              <div>
                <NumberField
                  label="weight"
                  value={entity.style.font_weight}
                  step={100}
                  min={100}
                  max={900}
                  disabled
                  onCommit={() => {}}
                />
              </div>
            </TooltipTrigger>
            <TooltipContent side="left">
              font_weight editing waits on the backend EntityPatch field
              (reported to the coordinator)
            </TooltipContent>
          </Tooltip>
        </Section>
      )}
    </div>
  );
}

/**
 * Live script panel (M6.12): the per-entity error badge detail (kind +
 * message) and — when the script's `onUiInit`/`onUiChanged` hooks returned a
 * UiTree — the component-UI panel rendered through `ui/src/uirender`
 * (registry-reconciled, props schema-validated). Control events travel the
 * §5.1 round trip: `scriptUiEvent` → backend → worker → `onUiChanged`.
 */
function ScriptPanel({ frame, onCommandRun }: { frame: ScriptFrameState; onCommandRun: () => void }) {
  const onUiEvent = (ev: UiEvent) => {
    void scriptUiEvent(frame.script_id, ev.key, ev.component, ev.value)
      .then(onCommandRun)
      .catch((err) => console.error("script_ui_event failed:", err));
  };

  return (
    <div className="flex flex-col gap-2 rounded-lg border bg-card p-3">
      <div className="flex items-center gap-1.5 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
        <Icon name="script" size={12} />
        Component UI
        <span className="ml-auto font-mono normal-case">
          {frame.placement} · rev {frame.ui_revision}
        </span>
      </div>

      {frame.error && (
        <div
          role="alert"
          className="rounded-md border border-destructive/50 bg-destructive/10 px-2.5 py-2 text-[11px] text-destructive"
        >
          <span className="font-mono">{frame.error.kind}</span>: {frame.error.message}
          {frame.error.detail && (
            <div className="mt-1 max-h-24 overflow-auto whitespace-pre-wrap font-mono text-[10px] opacity-80">
              {frame.error.detail}
            </div>
          )}
        </div>
      )}

      {frame.ui ? (
        <UiTreeRenderer nodes={[frame.ui]} onUiEvent={onUiEvent} />
      ) : (
        !frame.error && (
          <div className="text-[11px] text-muted-foreground">
            No UI tree yet — this script has not returned one from{" "}
            <code className="font-mono">onUiInit</code>/
            <code className="font-mono">onUiChanged</code>.
          </div>
        )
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
