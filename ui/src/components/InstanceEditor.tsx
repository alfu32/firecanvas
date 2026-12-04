/**
 * Instance editor (M16, TASKS 16.5 — DESIGN §5.4): the inspector panel for a
 * selected INSTANCE (a §5.4 `SelectionTarget {type:"instance"}`), as opposed
 * to the entity editor (ordinary selected entities) and the prototype
 * editor dialog (definitions).
 *
 * Sections:
 * - **Placement** — origin x/y editors (commit `instance.transform
 *   {instanceId, origin}`); rotation + uniform scale are DERIVED from the
 *   basis axes (`Placement::similarity`) and rendered read-only — sheared
 *   axes show "sheared" instead of a scale (axis editing is a backend/16.6
 *   follow-up; §5.4 pins the wire, the UI keeps it minimal).
 * - **Declared properties** — one editor per prototype property; Instance
 *   scope writes `prototype.property.set {instanceId, key, value}`, Prototype
 *   scope writes the shared default (affects every placement).
 * - **Actions** — Edit definition in place (double-click parity), Explode
 *   (`prototype.explode`), Delete (`instance.delete`).
 *
 * All dispatch goes through the registry (§8.1) with graceful unavailability:
 * failures are logged, never thrown into the UI.
 */

import { runCommand } from "@/ipc";
import { UPDATE_TITLE } from "@/components/LibraryBar";
import { latestValue } from "@/canvas/ports";
import { useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PropEditor } from "@/components/PropEditor";
import { columnsOf } from "@/components/reference";
import { isJsonEditor, JsonProp } from "@/components/json/JsonProp";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  createLink,
  deleteLink,
  setSlotValue,
  explodeInstance,
  instanceDelete,
  instanceTransform,
  setInstanceProperty,
  setProperty,
} from "@/prototypes/api";
import { placementSimilarity, placementOf } from "@/canvas/instances";
import type { InstanceNode, PrototypeProperty, PrototypeSummary, Snapshot } from "@/types";
import { slotsFor } from "@/canvas/slots";

/** How many slots of one object the panel lists. */
const LISTED = 64;

export interface InstanceEditorProps {
  /** The selected instance node (from the document payload / tree). */
  instance: InstanceNode;
  /** Its prototype definition (may be missing until the backend lands). */
  prototype?: PrototypeSummary;
  /** Document + slot values, for the inputs / outputs section. */
  snapshot: Snapshot | null;
  /** The prototype registry (link sources). */
  prototypes: PrototypeSummary[];
  /** Active edit context — owning definition, for the "owned by" line. */
  editContextId?: number | null;
  onEnterEditContext?: (prototypeId: number) => void;
  /** Called after ANY mutation (snapshot reload). */
  onCommandRun: () => void;
  /** Clear the instance selection (after delete/explode). */
  onInstanceSelectionChange?: (ids: number[]) => void;
}

export function InstanceEditor({
  instance,
  prototype,
  snapshot,
  prototypes,
  editContextId,
  onEnterEditContext,
  onCommandRun,
  onInstanceSelectionChange,
}: InstanceEditorProps) {
  const placement = placementOf(instance);
  const sim = placementSimilarity(placement);

  const transform = (patch: { origin?: [number, number] }) => {
    void instanceTransform({ instanceId: instance.id, ...patch })
      .then(onCommandRun)
      .catch((err) => console.error("instance.transform failed (m16-backend lane?):", err));
  };

  const remove = () => {
    void instanceDelete(instance.id)
      .then(() => {
        onInstanceSelectionChange?.([]);
        onCommandRun();
      })
      .catch((err) => console.error("instance.delete failed (m16-backend lane?):", err));
  };

  const explode = () => {
    void explodeInstance(instance.id)
      .then(() => {
        onInstanceSelectionChange?.([]);
        onCommandRun();
      })
      .catch((err) => console.error("prototype.explode failed (m16-backend lane?):", err));
  };

  return (
    <div className="flex flex-col gap-3 rounded-lg border bg-card p-3">
      <div className="flex items-center justify-between">
        <span className="flex items-center gap-1.5 text-xs font-medium">
          <Icon name="prototype" size={13} className="text-muted-foreground" />
          Instance <span className="font-mono text-muted-foreground">#{instance.id}</span>
          <span className="text-muted-foreground">· {prototype?.name ?? `prototype ${instance.prototype}`}</span>
        </span>
        <div className="flex items-center gap-0.5">
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label="Edit definition in place"
                disabled={!onEnterEditContext}
                onClick={() => onEnterEditContext?.(instance.prototype)}
              >
                <Icon name="edit-in-place" size={13} />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="left">Edit this prototype's definition in place</TooltipContent>
          </Tooltip>
          <Tooltip>
            <TooltipTrigger asChild>
              <Button variant="ghost" size="icon-xs" aria-label="Explode instance" onClick={explode}>
                <Icon name="explode" size={13} />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="left">
              Explode — resolved content becomes ordinary entities in the parent context (prototype.explode)
            </TooltipContent>
          </Tooltip>
          <Tooltip>
            <TooltipTrigger asChild>
              <Button variant="ghost" size="icon-xs" aria-label="Delete instance" onClick={remove}>
                <Icon name="delete-object" size={13} />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="left">Delete this placement (instance.delete)</TooltipContent>
          </Tooltip>
        </div>
      </div>

      {snapshot?.library?.edited.some((c) => c.id === instance.prototype) && (
        <div className="flex items-center justify-between gap-2 rounded-md border bg-muted/40 px-2 py-1.5 text-xs">
          <span className="text-muted-foreground">Changed copy of a library box</span>
          <Button
            variant="outline"
            size="sm"
            className="h-7 text-xs"
            title={UPDATE_TITLE}
            onClick={() =>
              void runCommand("prototype.library.update", { id: instance.prototype })
                .then(onCommandRun)
                .catch((err) => console.error("prototype.library.update failed:", err))
            }
          >
            <Icon name="refresh" size={13} /> Update to latest
          </Button>
        </div>
      )}

      {prototype?.snapshot && (
        <div className="flex items-center justify-between gap-2 rounded-md border bg-muted/40 px-2 py-1.5 text-xs">
          <span className="text-muted-foreground">
            {instance.captured ? `Snapshot of ${new Date(instance.captured.at).toLocaleString()}` : "Taking the snapshot…"}
          </span>
          <Button
            variant="outline"
            size="sm"
            className="h-7 text-xs"
            disabled={!instance.captured}
            onClick={() =>
              void runCommand("instance.recapture", { instanceId: instance.id })
                .then(onCommandRun)
                .catch((err) => console.error("instance.recapture failed:", err))
            }
          >
            <Icon name="recapture" size={13} /> Capture again
          </Button>
        </div>
      )}

      <Section title="Placement">
        <div className="grid grid-cols-2 gap-x-2">
          <NumberField
            label="x"
            value={placement.origin[0]}
            onCommit={(v) => transform({ origin: [v, placement.origin[1]] })}
          />
          <NumberField
            label="y"
            value={placement.origin[1]}
            onCommit={(v) => transform({ origin: [placement.origin[0], v] })}
          />
          <ReadOnlyField
            label="rot"
            value={sim ? `${Math.round(sim.rotationDeg * 100) / 100}°` : "—"}
            hint="Derived from the basis axes (axisU/axisV) — not directly editable yet"
          />
          <ReadOnlyField
            label="scale"
            value={sim ? String(Math.round(sim.scale * 1000) / 1000) : "sheared"}
            hint={sim ? "Uniform scale derived from the basis axes" : "Sheared axes (no similarity) — axis editing is a follow-up"}
          />
        </div>
      </Section>

      {prototype && (
        <InstanceProperties
          instance={instance}
          prototype={prototype}
          columns={columnsOf(snapshot?.slot_values?.[String(instance.id)]?.outputs)}
          inputs={snapshot?.slot_values?.[String(instance.id)]?.inputs}
          onCommandRun={onCommandRun}
        />
      )}

      {prototype && (prototype.slots?.length ?? 0) > 0 && (
        <InstanceSlots
          instance={instance}
          prototype={prototype}
          prototypes={prototypes}
          snapshot={snapshot}
          onCommandRun={onCommandRun}
        />
      )}

      {editContextId != null && (
        <div className="text-[10px] text-muted-foreground">
          owned by the definition being edited in place
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------- declared properties

/**
 * One editor per declared property, §5.4-addressed: Instance scope →
 * `prototype.property.set {instanceId, key, value}` (this placement only);
 * Prototype scope → the shared default (propagates to every placement).
 */
function InstanceProperties({
  instance,
  prototype,
  columns,
  inputs,
  onCommandRun,
}: {
  instance: InstanceNode;
  prototype: PrototypeSummary;
  columns: string[];
  inputs: Record<string, unknown> | undefined;
  onCommandRun: () => void;
}) {
  const properties = (prototype.properties ?? []) as PrototypeProperty[];
  if (properties.length === 0) {
    return (
      <div className="rounded-lg border border-dashed p-3 text-xs text-muted-foreground">
        <span className="font-medium">{prototype.name}</span> declares no
        properties (none are instance-editable).
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-1.5">
      <div className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
        Declared properties · {prototype.name}
      </div>
      {properties.map((prop) => {
        const stored = instance.propertyValues?.[prop.key];
        const value = stored !== undefined ? stored : prop.default;
        const isPrototypeScope = prop.scope === "Prototype";
        const commitOf = (key: string, v: unknown) => {
          const shared = properties.find((p) => p.key === key)?.scope === "Prototype";
          const op = shared
            ? setProperty("Prototype", prototype.id, key, v)
            : setInstanceProperty(instance.id, key, v);
          void op.then(onCommandRun).catch((err) => console.error("property.set failed (m16-backend lane?):", err));
        };
        const commit = (v: unknown) => commitOf(prop.key, v);
        return (
          <div key={prop.key} className="flex flex-col gap-0.5">
            <div className="flex items-center gap-1.5">
              <span className="text-xs">{prop.label || prop.key}</span>
              <span className="font-mono text-[10px] text-muted-foreground">{prop.key}</span>
              {isPrototypeScope && (
                <span
                  className="ml-auto rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-600 dark:text-amber-400"
                  title="Prototype-scope property: writes the shared default; every placement re-runs its script"
                >
                  affects all placements
                </span>
              )}
            </div>
            {isJsonEditor(prop.reference) ? (
              <JsonProp key={instance.id} prop={prop} instance={instance} prototype={prototype} inputs={inputs} onCommit={commitOf} />
            ) : (
              <PropEditor prop={prop} value={value} onCommit={commit} columns={columns} />
            )}
          </div>
        );
      })}
    </div>
  );
}

// ------------------------------------------------------------ slots & links

/** Text typed into an input → its value: JSON when it parses, else the text. */
export function parseSlotText(text: string): unknown {
  if (text.trim() === "") return null;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

const showValue = (v: unknown) =>
  v === null || v === undefined ? "" : typeof v === "string" ? v : JSON.stringify(v);

/**
 * Inputs and outputs of the selected object. An input is either linked (choose
 * or remove its source here, or drag between ports on the canvas) or typed.
 */
function InstanceSlots({
  instance,
  prototype,
  prototypes,
  snapshot,
  onCommandRun,
}: {
  instance: InstanceNode;
  prototype: PrototypeSummary;
  prototypes: PrototypeSummary[];
  snapshot: Snapshot | null;
  onCommandRun: () => void;
}) {
  const nodes = snapshot?.document.instances ?? [];
  const protoOf = new Map(prototypes.map((p) => [p.id, p]));
  const values = snapshot?.slot_values?.[String(instance.id)];
  const run = (op: Promise<void>) =>
    void op.then(onCommandRun).catch((err) => console.error("slot command failed:", err));

  /** Outputs of every other object, as link sources. */
  const sources = nodes
    .filter((n) => n.id !== instance.id)
    .flatMap((n) =>
      slotsFor(protoOf.get(n.prototype), n, snapshot?.document.links)
        .filter((s) => s.direction === "output")
        // a box may have thousands: list the first ones and the linked ones
        .filter((s, i) => i < LISTED || snapshot?.document.links?.some((l) => l.from.instance === n.id && l.from.slot === s.key))
        .map((s) => ({ instance: n.id, slot: s.key, name: `#${n.id} ${protoOf.get(n.prototype)?.name} · ${s.label || s.key}` })),
    );
  const linkInto = (key: string, shared: boolean) =>
    (snapshot?.document.links ?? []).find(
      (l) =>
        l.to.slot === key &&
        (l.to.instance === instance.id ||
          (shared && nodes.find((n) => n.id === l.to.instance)?.prototype === instance.prototype)),
    );

  const badge = (
    <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-600 dark:text-amber-400">
      shared by all
    </span>
  );

  return (
    <>
      {(["input", "output"] as const).map((direction) => {
        const all = slotsFor(prototype, instance, snapshot?.document.links).filter((s) => s.direction === direction);
        const slots = all.slice(0, LISTED);
        if (slots.length === 0) return null;
        return (
          <Section key={direction} title={direction === "input" ? "Inputs" : "Outputs"}>
            {slots.map((slot) => {
              const shared = slot.scope === "Prototype";
              const link = direction === "input" ? linkInto(slot.key, shared) : undefined;
              const value = latestValue(values?.[direction === "input" ? "inputs" : "outputs"]?.[slot.key]);
              const targets = (snapshot?.document.links ?? []).filter(
                (l) => l.from.instance === instance.id && l.from.slot === slot.key,
              );
              return (
                <div key={slot.key} className="flex flex-col gap-0.5">
                  <div className="flex items-center gap-1.5">
                    <span className="text-xs">{slot.label || slot.key}</span>
                    <span className="font-mono text-[10px] text-muted-foreground">{slot.key}</span>
                    {shared && <span className="ml-auto">{badge}</span>}
                  </div>
                  {direction === "input" ? (
                    <>
                      <SlotInput value={value} disabled={!!link} onCommit={(v) => run(setSlotValue(instance.id, slot.key, v))} />
                      <select
                        className="h-7 appearance-none rounded border bg-background px-2 text-xs text-foreground"
                        aria-label={`Source of ${slot.key}`}
                        value={link ? `${link.from.instance}:${link.from.slot}` : ""}
                        onChange={(e) => {
                          const source = sources.find((s) => `${s.instance}:${s.slot}` === e.target.value);
                          if (source) run(createLink({ instance: source.instance, slot: source.slot }, { instance: instance.id, slot: slot.key }));
                          else if (link) run(deleteLink(link.id));
                        }}
                      >
                        <option value="">not linked</option>
                        {sources.map((s) => (
                          <option key={`${s.instance}:${s.slot}`} value={`${s.instance}:${s.slot}`}>
                            {s.name}
                          </option>
                        ))}
                      </select>
                    </>
                  ) : (
                    <>
                      {/* w-0 + min-w-full: a long value must not widen the panel */}
                      <div className="w-0 min-w-full truncate rounded border bg-muted/40 px-2 py-1 font-mono text-[11px]" title={showValue(value).slice(0, 2000)}>
                        {showValue(value) || "—"}
                      </div>
                      {targets.map((l) => (
                        <div key={l.id} className="flex items-center gap-1 text-[11px] text-muted-foreground">
                          <span className="flex-1">→ #{l.to.instance} · {l.to.slot}</span>
                          <Button variant="ghost" size="icon-xs" aria-label="Remove link" onClick={() => run(deleteLink(l.id))}>
                            <Icon name="unlink" size={12} />
                          </Button>
                        </div>
                      ))}
                    </>
                  )}
                </div>
              );
            })}
            {all.length > slots.length && (
              <div className="text-[10px] text-muted-foreground">
                {all.length - slots.length} more not listed here: link them on the canvas
              </div>
            )}
          </Section>
        );
      })}
    </>
  );
}

function SlotInput({ value, disabled, onCommit }: { value: unknown; disabled: boolean; onCommit: (v: unknown) => void }) {
  const [text, setText] = useState(showValue(value));
  useEffect(() => setText(showValue(value)), [showValue(value)]);
  return (
    <Input
      className="h-7 px-2 font-mono text-xs"
      aria-label="Input value"
      placeholder={disabled ? "from the link" : "value (text or JSON)"}
      disabled={disabled}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => text !== showValue(value) && onCommit(parseSlotText(text))}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
    />
  );
}

// ------------------------------------------------------------- mini widgets

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <div className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">{title}</div>
      {children}
    </div>
  );
}

function round2(v: number): number {
  return Math.round(v * 100) / 100;
}

function NumberField({
  label,
  value,
  onCommit,
}: {
  label: string;
  value: number;
  onCommit: (v: number) => void;
}) {
  const [text, setText] = useState(String(round2(value)));
  useEffect(() => setText(String(round2(value))), [value]);

  const commit = () => {
    const v = Number(text);
    if (text.trim() === "" || !Number.isFinite(v)) {
      setText(String(round2(value)));
      return;
    }
    setText(String(round2(v)));
    onCommit(v);
  };

  return (
    <label className="flex items-center gap-1.5">
      <span className="w-9 text-xs text-muted-foreground">{label}</span>
      <Input
        className="h-7 flex-1 px-2 font-mono text-xs"
        type="number"
        step={1}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
    </label>
  );
}

function ReadOnlyField({ label, value, hint }: { label: string; value: string; hint?: string }) {
  return (
    <label className="flex items-center gap-1.5" title={hint}>
      <span className="w-9 text-xs text-muted-foreground">{label}</span>
      <Input
        className="h-7 flex-1 px-2 font-mono text-xs"
        value={value}
        readOnly
        disabled
      />
    </label>
  );
}
