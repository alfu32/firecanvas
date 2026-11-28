/**
 * Prototype properties panel (TASKS 14.6, DESIGN §5.3): when a selected
 * scripted instance's prototype declares properties, render one editor per
 * `PrototypeProperty` under a "Prototype properties" section.
 *
 * Scope behavior (D-019):
 * - `scope: Instance`   → writes the instance's `property_values` via
 *   `property.set { entityId, key, value }` (only this instance);
 * - `scope: Prototype`  → writes the prototype's shared default via
 *   `property.set { prototypeId, key, value }` and propagates to every
 *   instance — labeled inline as "affects all N instances".
 *
 * Editors are shadcn inputs per PropKind (number/text/boolean/color/enum).
 * The instance's resolved value = instance value over prototype default.
 */

import { useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { setProperty } from "@/prototypes/api";
import type { Entity, PrototypeProperty, PrototypeSummary } from "@/types";

export interface PrototypePropertiesProps {
  /** The selected Scripted entity (with its `PrototypeRef`). */
  entity: Entity;
  /** Prototype registry (from `prototype.list` / snapshot). */
  prototypes: PrototypeSummary[];
  /** All entities — used to count instances for the Prototype-scope label. */
  entities: Entity[];
  onCommandRun: () => void;
}

export function PrototypeProperties({ entity, prototypes, entities, onCommandRun }: PrototypePropertiesProps) {
  const ref = entity.prototype;
  const proto = ref ? prototypes.find((p) => p.id === ref.prototype) : undefined;

  // proto-core lane has not landed (no PrototypeRef on the entity / no
  // prototype.list result): explain instead of rendering an empty section.
  if (!ref || !proto) {
    return (
      <div className="rounded-lg border border-dashed p-3 text-xs text-muted-foreground">
        <span className="font-medium">Prototype properties</span> — this
        instance's prototype data is not available yet (the{" "}
        <code className="font-mono text-[10px]">proto-core</code> backend lane
        owns <code className="font-mono text-[10px]">PrototypeRef</code> and{" "}
        <code className="font-mono text-[10px]">prototype.list</code>).
      </div>
    );
  }

  const properties = proto.properties ?? [];
  const instanceCount = entities.filter((e) => e.prototype?.prototype === proto.id).length;

  if (properties.length === 0) {
    return (
      <div className="rounded-lg border border-dashed p-3 text-xs text-muted-foreground">
        <span className="font-medium">{proto.name}</span> declares no
        properties (none are instance-editable).
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-1.5 rounded-lg border bg-card p-3">
      <div className="flex items-center gap-1.5 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
        <Icon name="prototype" size={12} />
        Prototype properties
        <span className="ml-auto normal-case">· {proto.name}</span>
      </div>
      {properties.map((prop) => (
        <PropertyRow
          key={prop.key}
          prop={prop}
          value={resolvedValue(ref.property_values, prop)}
          entityId={entity.id}
          protoId={proto.id}
          instanceCount={instanceCount}
          onCommandRun={onCommandRun}
        />
      ))}
    </div>
  );
}

/** Resolved value: instance value over prototype default (§5.3). */
function resolvedValue(
  values: Record<string, unknown> | undefined,
  prop: PrototypeProperty,
): unknown {
  const v = values?.[prop.key];
  return v !== undefined ? v : prop.default;
}

// ------------------------------------------------------------- editor row

function PropertyRow({
  prop,
  value,
  entityId,
  protoId,
  instanceCount,
  onCommandRun,
}: {
  prop: PrototypeProperty;
  value: unknown;
  /** The selected instance's entity id (Instance-scope target). */
  entityId: number;
  /** The owning prototype's id (Prototype-scope target). */
  protoId: number;
  instanceCount: number;
  onCommandRun: () => void;
}) {
  const isPrototypeScope = prop.scope === "Prototype";

  const commit = (value: unknown) => {
    const scope = isPrototypeScope ? "Prototype" : "Instance";
    const target = isPrototypeScope ? protoId : entityId;
    void setProperty(scope, target, prop.key, value)
      .then(onCommandRun)
      .catch((err) => console.error("property.set failed (proto-core lane?):", err));
  };

  return (
    <div className="flex flex-col gap-0.5">
      <div className="flex items-center gap-1.5">
        <span className="text-xs">{prop.label || prop.key}</span>
        <span className="font-mono text-[10px] text-muted-foreground">{prop.key}</span>
        {isPrototypeScope && (
          <span
            className="ml-auto rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-600 dark:text-amber-400"
            title="Prototype-scope property: writes the shared default; every instance re-runs its script"
          >
            affects all {instanceCount} instance{instanceCount === 1 ? "" : "s"}
          </span>
        )}
      </div>
      <PropEditor prop={prop} value={value} onCommit={commit} />
    </div>
  );
}

/** Per-kind editor; `onCommit` receives the new value. (Exported for the
 * M16 instance editor, which addresses `prototype.property.set` by
 * `instanceId` — same editors, different §5.4 target.) */
export function PropEditor({
  prop,
  value,
  onCommit,
}: {
  prop: PrototypeProperty;
  value: unknown;
  onCommit: (v: unknown) => void;
}) {
  switch (prop.kind) {
    case "number":
      return <NumberProp value={numOf(value)} onCommit={(v) => onCommit(v)} />;
    case "boolean":
      return <BooleanProp value={value === true} onCommit={(v) => onCommit(v)} />;
    case "color":
      return <ColorProp value={value} onCommit={(v) => onCommit(v)} />;
    case "enum": {
      const options = (prop.options ?? []).filter((o): o is string => typeof o === "string");
      return (
        <Select
          value={typeof value === "string" ? value : undefined}
          onValueChange={(v) => onCommit(v)}
        >
          <SelectTrigger className="h-7 w-full text-xs">
            <SelectValue placeholder="Choose…" />
          </SelectTrigger>
          <SelectContent>
            {options.map((o) => (
              <SelectItem key={o} value={o}>
                {o}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      );
    }
    default:
      // text + unknown kinds: single-line input
      return <TextProp value={value} onCommit={(v) => onCommit(v)} />;
  }
}

export function numOf(v: unknown): number {
  return typeof v === "number" && Number.isFinite(v) ? v : 0;
}

/** Local-draft number field (commit on blur/Enter — same UX as geometry). */
function NumberProp({ value, onCommit }: { value: number; onCommit: (v: number) => void }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = () => {
    const n = Number(text);
    if (text.trim() === "" || !Number.isFinite(n)) {
      setText(String(value));
      return;
    }
    onCommit(n);
  };
  return (
    <Input
      className="h-7 px-2 font-mono text-xs"
      type="number"
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
    />
  );
}

function TextProp({ value, onCommit }: { value: unknown; onCommit: (v: string) => void }) {
  const [text, setText] = useState(typeof value === "string" ? value : "");
  useEffect(() => setText(typeof value === "string" ? value : ""), [value]);
  return (
    <Input
      className="h-7 px-2 text-xs"
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => text !== value && onCommit(text)}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
    />
  );
}

function BooleanProp({ value, onCommit }: { value: boolean; onCommit: (v: boolean) => void }) {
  return (
    <label className="flex h-7 items-center gap-2 text-xs">
      <input
        type="checkbox"
        className="h-3.5 w-3.5 accent-[var(--primary)]"
        checked={value}
        onChange={(e) => onCommit(e.target.checked)}
      />
      <span className="text-muted-foreground">{value ? "on" : "off"}</span>
    </label>
  );
}

/** Color properties are strings on the wire: `#rrggbb` or `#rrggbbaa`. */
function ColorProp({ value, onCommit }: { value: unknown; onCommit: (v: string) => void }) {
  const m = typeof value === "string" ? /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(value) : null;
  const hex = m ? `#${m[1].toLowerCase()}` : "#ffffff";
  const alpha = m?.[2] ?? "ff";
  const [draft, setDraft] = useState(hex);
  useEffect(() => setDraft(hex), [hex]);
  return (
    <div className="flex h-7 items-center gap-1.5">
      <label className="relative h-7 w-9 shrink-0 cursor-pointer overflow-hidden rounded-md border" title={m ? hex : "none"}>
        <input
          type="color"
          className="absolute -inset-2 h-[calc(100%+16px)] w-[calc(100%+16px)] cursor-pointer"
          value={draft}
          // preview while picking; commit once when the picker closes
          onChange={(e) => setDraft(e.target.value)}
          onBlur={() => draft !== hex && onCommit(`${draft}${alpha}`)}
        />
      </label>
      <Input
        className="h-7 w-28 px-1.5 font-mono text-xs"
        aria-label="Color value"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
        onBlur={() => {
          if (/^#[0-9a-f]{6}$/i.test(draft)) {
            if (draft.toLowerCase() !== hex) onCommit(`${draft}${alpha}`);
          } else if (/^#[0-9a-f]{8}$/i.test(draft)) onCommit(draft);
          else setDraft(hex);
        }}
      />
    </div>
  );
}
