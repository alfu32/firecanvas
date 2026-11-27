/**
 * ComponentRegistry (D-014, D-015): maps UiNode `type` names → the app's
 * *real* components. The built-in kinds (`panel`, `select`, `slider`,
 * `button`, `text-input`) are just the first entries — they are the same
 * shadcn/ui components the application UI uses, so script-authored panels
 * look and behave exactly like app-authored ones. Adding a component here
 * automatically makes it scriptable.
 *
 * Every entry declares a props JSON Schema; the renderer validates serialized
 * props against it before mounting (boundary safety, D-014).
 */

import type { ComponentType } from "react";

import { Button } from "@/components/ui/button";
import { Icon } from "@/components/Icon";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Slider } from "@/components/ui/slider";

import { UiEditor } from "./UiEditor";
import type { UiEvent } from "./types";

/** Props JSON Schema + the real component. */
export interface RegistryEntry {
  /** Human-readable description (shown for rejected/unknown types). */
  description: string;
  /** JSON Schema for serialized props (validated at the boundary). */
  schema: Record<string, unknown>;
  /** The app's actual component. */
  component: ComponentType<Record<string, unknown>>;
  /** Whether this entry is app-privileged (e.g. Monaco editor). */
  privileged?: boolean;
}

/** Standard onChange contract every registry component obeys. */
export type UiEventSink = (ev: UiEvent) => void;

// ------------------------------------------------------------ built-ins

/** `panel` — container for other nodes (flex column card). */
function Panel(props: {
  title?: unknown;
  children?: React.ReactNode;
}) {
  return (
    <div className="flex flex-col gap-3 rounded-lg border bg-card p-3 text-card-foreground">
      {typeof props.title === "string" && props.title.length > 0 && (
        <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
          {props.title}
        </div>
      )}
      {props.children}
    </div>
  );
}

/** `button` — shadcn Button; emits `{ key, component: "button", value: label }`. */
function RegistryButton(props: {
  label?: unknown;
  icon?: unknown;
  variant?: unknown;
  onClick?: () => void;
}) {
  return (
    <Button
      variant={
        typeof props.variant === "string"
          ? (props.variant as "default" | "outline" | "secondary" | "ghost" | "destructive" | "link")
          : "outline"
      }
      onClick={props.onClick}
    >
      {typeof props.icon === "string" && <Icon name={props.icon as never} size={14} />}
      {typeof props.label === "string" ? props.label : "Button"}
    </Button>
  );
}

/** `select` — shadcn Select; emits the chosen option string. */
function RegistrySelect(props: {
  key?: string;
  label?: unknown;
  options?: unknown;
  value?: unknown;
  onChange?: (value: string) => void;
}) {
  const options = Array.isArray(props.options)
    ? props.options.filter((o): o is string => typeof o === "string")
    : [];
  return (
    <label className="flex flex-col gap-1.5">
      {typeof props.label === "string" && (
        <span className="text-xs text-muted-foreground">{props.label}</span>
      )}
      <Select value={typeof props.value === "string" ? props.value : undefined} onValueChange={props.onChange}>
        <SelectTrigger className="w-full">
          <SelectValue placeholder="Select…" />
        </SelectTrigger>
        <SelectContent>
          {options.map((o) => (
            <SelectItem key={o} value={o}>
              {o}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </label>
  );
}

/** `slider` — shadcn Slider; emits the number. */
function RegistrySlider(props: {
  min?: unknown;
  max?: unknown;
  step?: unknown;
  value?: unknown;
  onChange?: (value: number) => void;
}) {
  const min = typeof props.min === "number" ? props.min : 0;
  const max = typeof props.max === "number" ? props.max : 100;
  const value = typeof props.value === "number" ? props.value : min;
  return (
    <Slider
      min={min}
      max={max}
      step={typeof props.step === "number" ? props.step : 1}
      value={[value]}
      onValueChange={(v) => props.onChange?.(v[0])}
    />
  );
}

/** `text-input` — shadcn Input; emits the string. */
function RegistryTextInput(props: {
  label?: unknown;
  value?: unknown;
  placeholder?: unknown;
  onChange?: (value: string) => void;
}) {
  return (
    <label className="flex flex-col gap-1.5">
      {typeof props.label === "string" && (
        <span className="text-xs text-muted-foreground">{props.label}</span>
      )}
      <Input
        defaultValue={typeof props.value === "string" ? props.value : ""}
        placeholder={typeof props.placeholder === "string" ? props.placeholder : ""}
        onChange={(e) => props.onChange?.(e.target.value)}
      />
    </label>
  );
}

// ------------------------------------------------------------- registry

const obj = (properties: Record<string, unknown>, required: string[] = []) =>
  required.length > 0
    ? { type: "object", properties, required }
    : { type: "object", properties };

const REGISTRY: Record<string, RegistryEntry> = {
  panel: {
    description: "Container card for other component-UI nodes.",
    schema: obj({ title: { type: "string" } }),
    component: Panel as ComponentType<Record<string, unknown>>,
  },
  button: {
    description: "Push button (shadcn Button).",
    schema: obj({
      label: { type: "string" },
      icon: { type: "string" },
      variant: { type: "string", enum: ["default", "outline", "secondary", "ghost", "destructive"] },
    }),
    component: RegistryButton as ComponentType<Record<string, unknown>>,
  },
  select: {
    description: "Dropdown select (shadcn Select).",
    schema: obj({
      label: { type: "string" },
      options: { type: "array", items: { type: "string" } },
      value: { type: "string" },
    }),
    component: RegistrySelect as ComponentType<Record<string, unknown>>,
  },
  slider: {
    description: "Numeric slider (shadcn Slider).",
    schema: obj({
      min: { type: "number" },
      max: { type: "number" },
      step: { type: "number" },
      value: { type: "number" },
    }),
    component: RegistrySlider as ComponentType<Record<string, unknown>>,
  },
  "text-input": {
    description: "Single-line text input (shadcn Input).",
    schema: obj({
      label: { type: "string" },
      value: { type: "string" },
      placeholder: { type: "string" },
    }),
    component: RegistryTextInput as ComponentType<Record<string, unknown>>,
  },
  editor: {
    description:
      "Privileged: the Monaco script editor. Registered by the app itself (D-014).",
    schema: obj({
      value: { type: "string" },
      language: { type: "string" },
      height: { type: "number" },
      readOnly: { type: "boolean" },
    }),
    component: UiEditor as unknown as ComponentType<Record<string, unknown>>,
    privileged: true,
  },
};

export function getRegistryEntry(type: string): RegistryEntry | undefined {
  return REGISTRY[type];
}

export function registryTypes(): string[] {
  return Object.keys(REGISTRY);
}

export { Panel, RegistryButton, RegistrySelect, RegistrySlider, RegistryTextInput };
