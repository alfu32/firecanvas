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

import { useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PropEditor } from "@/components/PrototypeProperties";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  explodeInstance,
  instanceDelete,
  instanceTransform,
  setInstanceProperty,
  setProperty,
} from "@/prototypes/api";
import { placementSimilarity, placementOf } from "@/canvas/instances";
import type { InstanceNode, PrototypeProperty, PrototypeSummary } from "@/types";

export interface InstanceEditorProps {
  /** The selected instance node (from the document payload / tree). */
  instance: InstanceNode;
  /** Its prototype definition (may be missing until the backend lands). */
  prototype?: PrototypeSummary;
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
                <Icon name="pencil" size={13} />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="left">Edit this prototype's definition in place</TooltipContent>
          </Tooltip>
          <Tooltip>
            <TooltipTrigger asChild>
              <Button variant="ghost" size="icon-xs" aria-label="Explode instance" onClick={explode}>
                <Icon name="layers" size={13} />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="left">
              Explode — resolved content becomes ordinary entities in the parent context (prototype.explode)
            </TooltipContent>
          </Tooltip>
          <Tooltip>
            <TooltipTrigger asChild>
              <Button variant="ghost" size="icon-xs" aria-label="Delete instance" onClick={remove}>
                <Icon name="trash" size={13} />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="left">Delete this placement (instance.delete)</TooltipContent>
          </Tooltip>
        </div>
      </div>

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

      {prototype && <InstanceProperties instance={instance} prototype={prototype} onCommandRun={onCommandRun} />}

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
  onCommandRun,
}: {
  instance: InstanceNode;
  prototype: PrototypeSummary;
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
        const commit = (v: unknown) => {
          const op = isPrototypeScope
            ? setProperty("Prototype", prototype.id, prop.key, v)
            : setInstanceProperty(instance.id, prop.key, v);
          void op.then(onCommandRun).catch((err) => console.error("property.set failed (m16-backend lane?):", err));
        };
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
            <PropEditor prop={prop} value={value} onCommit={commit} />
          </div>
        );
      })}
    </div>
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
