/**
 * Prototype editor (TASKS 14.5, DESIGN §5.3 / D-019): a large dialog with
 * the three contract panels —
 *
 * 1. **code** — Monaco (the app's bundled `UiEditor`, the privileged
 *    registry `editor` component) editing the prototype's script source;
 * 2. **preview** — a live local render of the prototype's drawing entities
 *    + hotspot points as a sample instance would show them (no backend
 *    preview command exists in §5.3, so the render uses the same canvas draw
 *    code as the main viewport);
 * 3. **drawing canvas** — interactive editing of the BASE drawing: drag
 *    entities to move them, place/move hotspot REFERENCE points (reference
 *    points are prototype-local, movable ONLY here, §5.3).
 *
 * The editor works on a **local copy**; "Save" dispatches `prototype.update`
 * through the registry (thin dispatch, §8.1) and reports back to the caller.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { drawDrawCmds, drawEntity, drawHotspotHandle, CANVAS_BG } from "@/canvas/draw";
import { drawCmdsBBox } from "@/canvas/instances";
import { pickEntity } from "@/canvas/hittest";
import { PATH_TARGETS, PATHS, pathOf } from "@/components/paths";
import { PathProp } from "@/components/PathProp";
import { REFERENCES, REFERENCE_TARGETS, referenceOf } from "@/components/reference";
import { ReferenceProp } from "@/components/ReferenceProp";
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
import { updatePrototype } from "@/prototypes/api";
import type { DrawCmd, Entity, HotspotDef, PrototypeProperty, PrototypeSummary, ScriptFrameState, SlotDef } from "@/types";
import { parseSlotText } from "@/components/InstanceEditor";
import { problemOf } from "@/uirender/problem";
import { UiEditor } from "@/uirender/UiEditor";

export interface PrototypeEditorProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The prototype being edited (browser passes the current list entry). */
  prototype: PrototypeSummary | null;
  /** Latest script output of one placement of this prototype, if any. */
  frame?: ScriptFrameState;
  /** Called after a successful save (App refreshes the prototype list). */
  onSaved: () => void;
}

/** Working copy — the shape actually edited and saved. */
interface WorkingCopy {
  name: string;
  source: string;
  drawing: Entity[];
  hotspots: HotspotDef[];
  properties: PrototypeProperty[];
  slots: SlotDef[];
}

/** Reset the working copy whenever a (different) prototype is opened. */
function copyOf(p: PrototypeSummary): WorkingCopy {
  return {
    name: p.name,
    source: p.source,
    drawing: (p.drawing ?? []).map((e) => ({ ...e })),
    hotspots: (p.hotspots ?? []).map((h) => ({ ...h })),
    properties: (p.properties ?? []).map((q) => ({ ...q })),
    slots: (p.slots ?? []).map((q) => ({ ...q })),
  };
}

export function PrototypeEditorDialog({ open, onOpenChange, prototype, frame, onSaved }: PrototypeEditorProps) {
  const [work, setWork] = useState<WorkingCopy | null>(null);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [unavailable, setUnavailable] = useState(false);

  useEffect(() => {
    if (open && prototype) {
      setWork(copyOf(prototype));
      setDirty(false);
      setError(null);
      setUnavailable(false);
    }
    // keyed on the id: a list refresh must not discard edits in progress
  }, [open, prototype?.id]);

  // without unsaved edits, follow the prototype (a saved script re-declares
  // its interface a moment later)
  useEffect(() => {
    if (open && prototype && !dirty) setWork(copyOf(prototype));
  }, [prototype]);

  const patch = (p: Partial<WorkingCopy>) => {
    setWork((w) => (w ? { ...w, ...p } : w));
    setDirty(true);
  };

  const save = async () => {
    if (!work || !prototype) return;
    setSaving(true);
    setError(null);
    try {
      await updatePrototype(prototype.id, {
        name: work.name,
        source: work.source,
        drawing: work.drawing,
        hotspots: work.hotspots,
        properties: work.properties,
        slots: work.slots,
      });
      setDirty(false);
      onSaved();
      onOpenChange(false);
    } catch (err) {
      // proto-core lane not landed / shape drift — surface, keep editing.
      setUnavailable(true);
      setError(String(err));
      console.error("prototype.update failed:", err);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        className="w-[95vw] max-w-[95vw] gap-2 p-0 sm:max-w-[95vw]"
        // Escape belongs to the editor (closing suggestions, hovers, search)
        // while it has focus; unsaved edits are not thrown away by it either
        onEscapeKeyDown={(ev) => {
          if (dirty || (ev.target as HTMLElement | null)?.closest?.(".monaco-editor")) ev.preventDefault();
        }}
        onInteractOutside={(ev) => dirty && ev.preventDefault()}
      >
        <DialogHeader className="px-4 pt-4">
          <DialogTitle className="flex items-center gap-2">
            <Icon name="prototype" size={16} />
            Prototype editor
            {work && (
              <span className="font-mono text-xs text-muted-foreground">#{prototype?.id}</span>
            )}
            {dirty && <span className="text-[10px] font-medium text-amber-500">• unsaved</span>}
          </DialogTitle>
          <DialogDescription>
            The script draws every placement of this object. Declared properties
            appear in the Properties panel and reach the script as{" "}
            <code className="font-mono text-[10px]">args.properties</code>.
          </DialogDescription>
        </DialogHeader>

        {unavailable && error && (
          <div
            role="alert"
            className="mx-4 rounded-md border border-destructive/50 bg-destructive/10 px-3 py-2 text-xs text-destructive"
          >
            Save failed; your edits are kept in this dialog. {error}
          </div>
        )}

        {work && (
          <div className="flex h-[72vh] min-h-0 flex-col gap-3 px-4 pb-4">
            {/* name row */}
            <div className="flex items-center gap-2">
              <span className="w-12 text-xs text-muted-foreground">Name</span>
              <Input
                className="h-7 max-w-xs font-mono text-xs"
                value={work.name}
                onChange={(e) => patch({ name: e.target.value })}
              />
              <div className="ml-auto flex items-center gap-1.5">
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    setWork(copyOf(prototype!));
                    setDirty(false);
                  }}
                  disabled={!dirty || saving}
                >
                  <Icon name="revert" size={13} /> Revert
                </Button>
                <Button size="sm" onClick={() => void save()} disabled={saving}>
                  <Icon name="save" size={13} /> {saving ? "Saving…" : "Save"}
                </Button>
              </div>
            </div>

            <div className="grid min-h-0 flex-1 grid-cols-[1.5fr_1fr] grid-rows-[1fr_1.8fr_1fr] gap-3">
              {/* ---- 1. code (Monaco), spans all rows on the left ---- */}
              <div className="row-span-3 flex min-h-0 min-w-0 flex-col rounded-lg border bg-card p-2">
                <PanelLabel icon="script">Script</PanelLabel>
                <div className="min-h-0 flex-1">
                  <UiEditor
                    value={work.source}
                    height="100%"
                    declares={work}
                    onChange={(v) => patch({ source: v })}
                    // the error belongs to the saved source
                    problem={work.source === prototype?.source ? problemOf(frame?.error) : null}
                  />
                </div>
              </div>

              {/* ---- 2. preview: base drawing + latest script output ---- */}
              <div className="flex min-h-0 flex-col rounded-lg border bg-card p-2">
                <PanelLabel icon="eye">
                  Preview
                  <span className="ml-1 font-normal normal-case text-muted-foreground">
                    {frame ? "(script output as of the last save)" : "(place it on the canvas to see script output)"}
                  </span>
                </PanelLabel>
                {frame?.error && (
                  <div role="alert" className="mb-1 max-h-16 overflow-auto font-mono text-[10px] text-destructive">
                    {frame.error.message.split("\n")[0]}
                    {problemOf(frame.error) && ` (line ${problemOf(frame.error)!.line})`}
                  </div>
                )}
                <PreviewCanvas drawing={work.drawing} hotspots={work.hotspots} cmds={frame?.draw ?? []} />
              </div>

              {/* ---- 3. declared properties (the object's interface) ---- */}
              <div className="flex min-h-0 flex-col rounded-lg border bg-card p-2">
                <PanelLabel icon="command">Interface</PanelLabel>
                <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto">
                  <PropertyTable properties={work.properties} onChange={(properties) => patch({ properties })} />
                  <SlotTable slots={work.slots} onChange={(slots) => patch({ slots })} />
                  <HotspotTable hotspots={work.hotspots} onChange={(hotspots) => patch({ hotspots })} />
                </div>
              </div>

              {/* ---- 4. drawing canvas: base drawing + reference points ---- */}
              <div className="flex min-h-0 flex-col rounded-lg border bg-card p-2">
                <PanelLabel icon="pencil">
                  Base drawing
                  <span className="ml-1 font-normal normal-case text-muted-foreground">
                    (drag entities and hotspot points)
                  </span>
                </PanelLabel>
                <DrawingCanvas
                  work={work}
                  onChange={(drawing, hotspots) => patch({ ...(drawing ? { drawing } : {}), ...(hotspots ? { hotspots } : {}) })}
                />
              </div>
            </div>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}

function PanelLabel({ icon, children }: { icon: "script" | "eye" | "pencil" | "command"; children: React.ReactNode }) {
  return (
    <div className="mb-1.5 flex items-center gap-1.5 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
      <Icon name={icon} size={12} />
      {children}
    </div>
  );
}

// ------------------------------------------------------------ interface

const cell =
  "h-6 min-w-0 appearance-none rounded border bg-background px-1 font-mono text-[11px] text-foreground disabled:opacity-60";

const FROM_SCRIPT = "Declared by the script: change it there (a default may be edited here)";

function TableTitle({ children }: { children: React.ReactNode }) {
  return <div className="text-[10px] font-semibold text-muted-foreground">{children}</div>;
}

/** Instance = a value per object (field); Prototype = shared by all (static). */
function ScopeSelect({ value, disabled, onChange }: { value: string; disabled?: boolean; onChange: (v: string) => void }) {
  return (
    <select
      className={cell}
      aria-label="Scope"
      title="Instance: a value per object. Shared: one value for all objects of this prototype."
      disabled={disabled}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    >
      <option value="Instance">instance</option>
      <option value="Prototype">shared</option>
    </select>
  );
}

function RemoveButton({ declared, name, onClick }: { declared?: boolean; name: string; onClick: () => void }) {
  return (
    <Button variant="ghost" size="icon-xs" aria-label={`Remove ${name}`} disabled={declared} onClick={onClick}>
      <Icon name={declared ? "script" : "trash"} size={12} />
    </Button>
  );
}

/** The first unused `prefixN` key. */
function freeKey(prefix: string, taken: { key: string }[]): string {
  let n = 1;
  while (taken.some((t) => t.key === `${prefix}${n}`)) n++;
  return `${prefix}${n}`;
}

function SlotTable({ slots, onChange }: { slots: SlotDef[]; onChange: (slots: SlotDef[]) => void }) {
  const update = (i: number, p: Partial<SlotDef>) => onChange(slots.map((q, j) => (j === i ? { ...q, ...p } : q)));
  const add = (direction: "input" | "output") => {
    const key = freeKey(direction, slots);
    onChange([...slots, { key, label: key, direction, scope: "Instance", default: null }]);
  };
  return (
    <div className="flex flex-col gap-1">
      <TableTitle>Slots (read args.inputs, assign args.outputs)</TableTitle>
      {slots.map((s, i) => (
        <div key={i} title={s.declared ? FROM_SCRIPT : undefined} className="grid grid-cols-[1fr_1fr_5rem_1fr_5.5rem_auto] gap-1">
          <input className={cell} aria-label="Slot key" disabled={s.declared} value={s.key} onChange={(e) => update(i, { key: e.target.value })} />
          <input className={cell} aria-label="Slot label" disabled={s.declared} value={s.label} onChange={(e) => update(i, { label: e.target.value })} />
          <span className="self-center font-mono text-[11px] text-muted-foreground">{s.direction}</span>
          <input
            className={cell}
            aria-label="Default value"
            title="Default value (text or JSON)"
            value={s.default === null || s.default === undefined ? "" : typeof s.default === "string" ? s.default : JSON.stringify(s.default)}
            onChange={(e) => update(i, { default: parseSlotText(e.target.value) })}
          />
          <ScopeSelect disabled={s.declared} value={s.scope} onChange={(scope) => update(i, { scope })} />
          <RemoveButton declared={s.declared} name={s.key} onClick={() => onChange(slots.filter((_, j) => j !== i))} />
        </div>
      ))}
      <div className="flex gap-1">
        <Button variant="outline" size="sm" className="h-6 text-xs" onClick={() => add("input")}>
          <Icon name="input" size={12} /> Add input
        </Button>
        <Button variant="outline" size="sm" className="h-6 text-xs" onClick={() => add("output")}>
          <Icon name="output" size={12} /> Add output
        </Button>
      </div>
    </div>
  );
}

const SHAPES = ["circle", "square", "diamond", "triangleUp", "triangleDown"];
const OPERATIONS = ["move", "scale", "rotate", "stretch"];

/** Hotspots: new ones are placed on the drawing canvas below. */
function HotspotTable({ hotspots, onChange }: { hotspots: HotspotDef[]; onChange: (hotspots: HotspotDef[]) => void }) {
  const update = (i: number, p: Partial<HotspotDef>) => onChange(hotspots.map((q, j) => (j === i ? { ...q, ...p } : q)));
  const add = () => {
    const key = freeKey("hotspot", hotspots);
    onChange([...hotspots, { key, label: key, reference: [0, 0], mode: "Instance", shape: "circle", operation: "move" }]);
  };
  return (
    <div className="flex flex-col gap-1">
      <TableTitle>Hotspots (read args.hotspots)</TableTitle>
      {hotspots.map((h, i) => (
        <div key={i} title={h.declared ? FROM_SCRIPT : undefined} className="grid grid-cols-[1fr_1fr_3.5rem_3.5rem_5rem_5rem_5.5rem_auto] gap-1">
          <input className={cell} aria-label="Hotspot key" disabled={h.declared} value={h.key} onChange={(e) => update(i, { key: e.target.value })} />
          <input className={cell} aria-label="Hotspot label" disabled={h.declared} value={h.label} onChange={(e) => update(i, { label: e.target.value })} />
          {([0, 1] as const).map((axis) => (
            <input
              key={axis}
              type="number"
              className={cell}
              aria-label={axis === 0 ? "Hotspot x" : "Hotspot y"}
              disabled={h.declared}
              value={h.reference?.[axis] ?? 0}
              onChange={(e) => {
                const reference: [number, number] = [h.reference?.[0] ?? 0, h.reference?.[1] ?? 0];
                reference[axis] = Number(e.target.value) || 0;
                update(i, { reference });
              }}
            />
          ))}
          <select className={cell} aria-label="Shape" disabled={h.declared} value={h.shape ?? "square"} onChange={(e) => update(i, { shape: e.target.value })}>
            {SHAPES.map((s) => (
              <option key={s}>{s}</option>
            ))}
          </select>
          <select
            className={cell}
            aria-label="Operation on attached geometry"
            title="What dragging does to the base-drawing entities attached to it"
            disabled={h.declared}
            value={String(h.operation ?? "move").toLowerCase()}
            onChange={(e) => update(i, { operation: e.target.value })}
          >
            {OPERATIONS.map((o) => (
              <option key={o}>{o}</option>
            ))}
          </select>
          <ScopeSelect disabled={h.declared} value={h.mode} onChange={(mode) => update(i, { mode })} />
          <RemoveButton declared={h.declared} name={h.key} onClick={() => onChange(hotspots.filter((_, j) => j !== i))} />
        </div>
      ))}
      <Button variant="outline" size="sm" className="h-6 self-start text-xs" onClick={add}>
        <Icon name="hotspot" size={12} /> Add hotspot
      </Button>
    </div>
  );
}

// ------------------------------------------------------------ properties

const KINDS = ["number", "text", "multiline", "boolean", "color", "enum", "location", "button"];
/** Select values of the reference types: `ref:<target>`. */
const REF = "ref:";

/** A valid starting default for each value type. */
function defaultFor(kind: string, options: string[]): unknown {
  if (kind === "number") return 0;
  if (kind === "boolean") return false;
  if (kind === "color") return "#93c5fdff";
  if (kind === "enum") return options[0] ?? "";
  return "";
}

/** Typed text → the property's wire value. */
function parseDefault(kind: string, text: string): unknown {
  if (kind === "number") return Number(text) || 0;
  if (kind === "boolean") return text === "true";
  return text;
}

function PropertyTable({
  properties,
  onChange,
}: {
  properties: PrototypeProperty[];
  onChange: (properties: PrototypeProperty[]) => void;
}) {
  const update = (i: number, p: Partial<PrototypeProperty>) =>
    onChange(properties.map((q, j) => (j === i ? { ...q, ...p } : q)));
  const add = () => {
    let n = properties.length + 1;
    while (properties.some((p) => p.key === `property${n}`)) n++;
    onChange([...properties, { key: `property${n}`, label: `Property ${n}`, kind: "number", default: 0, scope: "Instance" }]);
  };
  return (
    <div className="flex flex-col gap-1">
      <TableTitle>Properties</TableTitle>
      {properties.map((p, i) => (
        <div
          key={i}
          title={p.declared ? FROM_SCRIPT : undefined}
          className="grid grid-cols-[1fr_1fr_5.5rem_1fr_5.5rem_auto] gap-1"
        >
          <input className={cell} aria-label="Property key" disabled={p.declared} value={p.key} onChange={(e) => update(i, { key: e.target.value })} />
          <input className={cell} aria-label="Property label" disabled={p.declared} value={p.label} onChange={(e) => update(i, { label: e.target.value })} />
          <select
            className={cell}
            aria-label="Property type"
            disabled={p.declared}
            value={p.reference && p.kind === "text" ? `${REF}${p.reference}` : p.kind}
            onChange={(e) => {
              const kind = e.target.value;
              if (kind.startsWith(REF)) {
                return update(i, { kind: "text", reference: kind.slice(REF.length), extensions: undefined, options: undefined, default: "" });
              }
              const options = kind === "enum" ? (p.options ?? ["a", "b"]) : undefined;
              update(i, { kind, reference: undefined, extensions: undefined, options, default: defaultFor(kind, options ?? []) });
            }}
          >
            {KINDS.map((k) => (
              <option key={k}>{k}</option>
            ))}
            {REFERENCE_TARGETS.map((t) => (
              <option key={t} value={`${REF}${t}`}>
                {REFERENCES[t].noun}
              </option>
            ))}
            <option value={`${REF}column`}>column names</option>
            {PATH_TARGETS.map((t) => (
              <option key={t} value={`${REF}${t}`}>
                {PATHS[t].noun}
              </option>
            ))}
          </select>
          {referenceOf(p) && !p.declared ? (
            <ReferenceProp
              target={referenceOf(p)!}
              label={`Default of ${p.key}`}
              value={p.default}
              onCommit={(v) => update(i, { default: v })}
            />
          ) : pathOf(p) && !p.declared ? (
            <PathProp {...pathOf(p)!} label={`Default of ${p.key}`} value={p.default} onCommit={(v) => update(i, { default: v })} />
          ) : (
          <input
            className={cell}
            aria-label={p.kind === "enum" ? "Options, comma separated" : "Default value"}
            title={p.kind === "enum" ? "Options, comma separated (the first is the default)" : "Default value"}
            value={p.kind === "enum" ? (p.options ?? []).join(",") : String(p.default ?? "")}
            onChange={(e) => {
              if (p.kind !== "enum") return update(i, { default: parseDefault(p.kind, e.target.value) });
              const options = e.target.value.split(",");
              update(i, { options, default: options[0] });
            }}
            disabled={!!referenceOf(p) || !!pathOf(p)}
          />
          )}
          <ScopeSelect disabled={p.declared} value={p.scope} onChange={(scope) => update(i, { scope })} />
          <RemoveButton declared={p.declared} name={p.key} onClick={() => onChange(properties.filter((_, j) => j !== i))} />
        </div>
      ))}
      <Button variant="outline" size="sm" className="h-6 self-start text-xs" onClick={add}>
        <Icon name="property-add" size={12} /> Add property
      </Button>
    </div>
  );
}

// ------------------------------------------------------------ shared camera

/** Fit-camera for the mini canvases: world → screen inside a padded box. */
interface MiniCam {
  pan_x: number;
  pan_y: number;
  zoom: number;
}

function fitCamera(nodes: { anchor: { x: number; y: number }; size: { width: number; height: number } }[], hotspots: HotspotDef[], w: number, h: number): MiniCam {
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  const grow = (x: number, y: number) => {
    minX = Math.min(minX, x); minY = Math.min(minY, y);
    maxX = Math.max(maxX, x); maxY = Math.max(maxY, y);
  };
  for (const n of nodes) {
    grow(n.anchor.x, n.anchor.y);
    grow(n.anchor.x + n.size.width, n.anchor.y + n.size.height);
  }
  for (const hs of hotspots) grow(hs.reference?.[0] ?? 0, hs.reference?.[1] ?? 0);
  if (!Number.isFinite(minX)) { minX = 0; minY = 0; maxX = 100; maxY = 100; }
  const pad = 24;
  const zoom = Math.min(1, Math.min((w - pad * 2) / Math.max(1, maxX - minX), (h - pad * 2) / Math.max(1, maxY - minY)));
  // center the content: screen = (world + pan) * zoom
  return {
    zoom,
    pan_x: (w / zoom - (minX + maxX)) / 2,
    pan_y: (h / zoom - (minY + maxY)) / 2,
  };
}

/** ResizeObserver-measured size hook for the mini canvases. */
function useElementSize(): [React.RefObject<HTMLDivElement | null>, { width: number; height: number }] {
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ width: el.clientWidth, height: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, size];
}

function paintScene(
  ctx: CanvasRenderingContext2D,
  drawing: Entity[],
  hotspots: HotspotDef[],
  cam: MiniCam,
  w: number,
  h: number,
  dpr: number,
) {
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = CANVAS_BG; // canvas surface always white (DESIGN §4)
  ctx.fillRect(0, 0, w, h);
  for (const e of drawing) drawEntity(ctx, e, cam);
  for (const hs of hotspots) {
    drawHotspotHandle(
      ctx,
      { key: hs.key, label: hs.label || hs.key, mode: hs.mode, point: { x: hs.reference?.[0] ?? 0, y: hs.reference?.[1] ?? 0 } },
      { x: 0, y: 0 }, // prototype-local: the "anchor" is the drawing origin
      cam,
      { active: true },
    );
  }
}

// ------------------------------------------------------------------ preview

/** Read-only preview: base drawing, script output and hotspots, fit to the box. */
function PreviewCanvas({ drawing, hotspots, cmds }: { drawing: Entity[]; hotspots: HotspotDef[]; cmds: DrawCmd[] }) {
  const [boxRef, size] = useElementSize();
  const canvasRef = useRef<HTMLCanvasElement>(null);

  const cam = useMemo(
    () => {
      const box = drawCmdsBBox(cmds);
      const nodes = box ? [...drawing, { anchor: { x: box.x, y: box.y }, size: { width: box.w, height: box.h } }] : drawing;
      return fitCamera(nodes, hotspots, Math.max(80, size.width), Math.max(60, size.height));
    },
    [drawing, hotspots, cmds, size],
  );

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || size.width === 0) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const dpr = window.devicePixelRatio || 1;
    if (canvas.width !== size.width * dpr || canvas.height !== size.height * dpr) {
      canvas.width = size.width * dpr;
      canvas.height = size.height * dpr;
    }
    paintScene(ctx, drawing, hotspots, cam, size.width, size.height, dpr);
    drawDrawCmds(ctx, cmds, { x: 0, y: 0 }, cam);
  }, [drawing, hotspots, cmds, cam, size]);

  return (
    <div ref={boxRef} className="min-h-0 flex-1 overflow-hidden rounded-md border bg-white">
      <canvas ref={canvasRef} className="h-full w-full" style={{ width: "100%", height: "100%" }} />
    </div>
  );
}

// ----------------------------------------------------------- drawing canvas

/**
 * Interactive base-drawing editor: entity moves + hotspot reference
 * placement/moves, applied to the working copy (saved only on "Save").
 */
function DrawingCanvas({
  work,
  onChange,
}: {
  work: WorkingCopy;
  onChange: (drawing: Entity[] | null, hotspots: HotspotDef[] | null) => void;
}) {
  const [boxRef, size] = useElementSize();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [placeArmed, setPlaceArmed] = useState(false);
  const [cursor, setCursor] = useState("default");

  const cam = useMemo(
    () => fitCamera(work.drawing, work.hotspots, Math.max(80, size.width), Math.max(60, size.height)),
    [work.drawing, work.hotspots, size],
  );

  const dragRef = useRef<
    | { kind: "entity"; index: number; startWorld: { x: number; y: number }; startAnchor: { x: number; y: number } }
    | { kind: "hotspot"; index: number }
    | null
  >(null);

  const screenToWorld = useCallback(
    (clientX: number, clientY: number) => {
      const rect = canvasRef.current?.getBoundingClientRect();
      const sx = clientX - (rect?.left ?? 0);
      const sy = clientY - (rect?.top ?? 0);
      return { x: sx / cam.zoom - cam.pan_x, y: sy / cam.zoom - cam.pan_y };
    },
    [cam],
  );

  const hitHotspotRef = useCallback(
    (world: { x: number; y: number }): number => {
      const r = 10 / cam.zoom;
      for (let i = work.hotspots.length - 1; i >= 0; i--) {
        const p = work.hotspots[i].reference ?? [0, 0];
        if (Math.hypot(world.x - p[0], world.y - p[1]) <= r) return i;
      }
      return -1;
    },
    [work.hotspots, cam.zoom],
  );

  const onPointerDown = (ev: React.PointerEvent) => {
    const world = screenToWorld(ev.clientX, ev.clientY);
    (ev.target as HTMLElement).setPointerCapture(ev.pointerId);

    // armed placement: drop a NEW hotspot reference point here (§5.3)
    if (placeArmed) {
      const key = `hotspot_${work.hotspots.length + 1}`;
      onChange(null, [...work.hotspots, { key, label: key, reference: [round2(world.x), round2(world.y)], mode: "Instance", shape: "circle" }]);
      setPlaceArmed(false);
      return;
    }

    const hsIndex = hitHotspotRef(world);
    if (hsIndex >= 0) {
      dragRef.current = { kind: "hotspot", index: hsIndex };
      return;
    }
    const hit = pickEntity(work.drawing, world, 4 / cam.zoom);
    if (hit) {
      const index = work.drawing.findIndex((e) => e.id === hit.id);
      dragRef.current = {
        kind: "entity",
        index,
        startWorld: world,
        startAnchor: { ...work.drawing[index].anchor },
      };
    }
  };

  const onPointerMove = (ev: React.PointerEvent) => {
    const drag = dragRef.current;
    const world = screenToWorld(ev.clientX, ev.clientY);
    if (!drag) {
      setCursor(placeArmed ? "crosshair" : hitHotspotRef(world) >= 0 || pickEntity(work.drawing, world, 4 / cam.zoom) ? "move" : "default");
      return;
    }
    if (drag.kind === "hotspot") {
      const hotspots = work.hotspots.map((h, i) =>
        i === drag.index ? { ...h, reference: [round2(world.x), round2(world.y)] as [number, number] } : h,
      );
      onChange(null, hotspots);
    } else {
      const drawing = work.drawing.map((e, i) =>
        i === drag.index
          ? {
              ...e,
              anchor: {
                x: round2(drag.startAnchor.x + (world.x - drag.startWorld.x)),
                y: round2(drag.startAnchor.y + (world.y - drag.startWorld.y)),
              },
            }
          : e,
      );
      onChange(drawing, null);
    }
  };

  const onPointerUp = () => {
    dragRef.current = null;
  };

  // remove a hotspot
  const removeHotspot = (key: string) =>
    onChange(null, work.hotspots.filter((h) => h.key !== key));

  const drawing = work.drawing;
  const hotspots = work.hotspots;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || size.width === 0) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const dpr = window.devicePixelRatio || 1;
    if (canvas.width !== size.width * dpr || canvas.height !== size.height * dpr) {
      canvas.width = size.width * dpr;
      canvas.height = size.height * dpr;
    }
    paintScene(ctx, drawing, hotspots, cam, size.width, size.height, dpr);
  }, [drawing, hotspots, cam, size]);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-1.5">
      <div className="flex items-center gap-1.5">
        <Button
          variant={placeArmed ? "secondary" : "outline"}
          size="sm"
          className="h-6 gap-1 px-2 text-[11px]"
          onClick={() => setPlaceArmed((v) => !v)}
          title="Place a new hotspot reference point (click the canvas)"
        >
          <Icon name="hotspot" size={12} /> {placeArmed ? "Click to place…" : "Add hotspot"}
        </Button>
        <div className="ml-auto flex flex-wrap items-center justify-end gap-1">
          {hotspots.map((h) => (
            <span
              key={h.key}
              className="inline-flex items-center gap-1 rounded border bg-muted/50 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground"
              title={`${h.label || h.key} — reference (${h.reference?.[0] ?? 0}, ${h.reference?.[1] ?? 0}), mode ${h.mode}`}
            >
              <Icon name="hotspot" size={10} />
              {h.key}
              <button
                className="ml-0.5 text-muted-foreground hover:text-destructive"
                aria-label={`Remove hotspot ${h.key}`}
                onClick={() => removeHotspot(h.key)}
              >
                ×
              </button>
            </span>
          ))}
        </div>
      </div>
      <div ref={boxRef} className="min-h-0 flex-1 overflow-hidden rounded-md border bg-white">
        <canvas
          ref={canvasRef}
          className="h-full w-full touch-none"
          style={{ width: "100%", height: "100%", cursor }}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
        />
      </div>
    </div>
  );
}

function round2(v: number): number {
  return Math.round(v * 100) / 100;
}
