/**
 * Tauri IPC wrappers. Typed commands for state reads/canvas sync;
 * `runCommand` for every user action — the registry is the only dispatch
 * path for buttons (DESIGN.md §8.1).
 */

import { invoke } from "@tauri-apps/api/core";
import type { Camera, CommandInfo, ScriptFrameState, SelectionTarget, Snapshot, ViewportSize } from "./types";

/** Full snapshot of the open document (paint input). */
export function fetchSnapshot(): Promise<Snapshot> {
  return invoke<RawSnapshot>("document_get").then(normalizeSnapshot);
}

/** Wire snapshot: `selection` is a §5.4 target list (M16). */
type RawSnapshot = Omit<Snapshot, "selection" | "selectionTargets"> & {
  selection: Array<SelectionTarget | number>;
};

/**
 * The backend selection is a `SelectionTarget[]`; the UI addresses entity ids
 * through `snapshot.selection` (number[]) and keeps the raw list in
 * `selectionTargets`. Tolerates the legacy number[] wire shape.
 */
export function normalizeSnapshot(raw: RawSnapshot): Snapshot {
  const targets: SelectionTarget[] = (raw.selection ?? []).map((t) =>
    typeof t === "number" ? { type: "entity", id: t } : t,
  );
  return {
    ...raw,
    selection: targets.filter((t) => t.type === "entity").map((t) => t.id),
    selectionTargets: targets,
  };
}

/** Dispatch a registry command; args are validated backend-side. */
export function runCommand(id: string, args?: unknown): Promise<unknown> {
  return invoke("commands_run", { id, args: args ?? null });
}

/**
 * Run a gesture made of several commands as one undo step. Always closes the
 * group, whether `work` succeeds or not.
 */
export async function undoGroup<T>(work: () => Promise<T>): Promise<T> {
  await runCommand("history.begin");
  try {
    return await work();
  } finally {
    await runCommand("history.end");
  }
}

/** All registered commands (for the command panel). */
export function fetchCommands(): Promise<CommandInfo[]> {
  return invoke("commands_list");
}

/**
 * Sync the front-end camera after a local pan/zoom gesture (optimistic —
 * the canvas already repainted; this keeps backend state coherent).
 */
export function cameraSet(
  camera: Camera,
  viewport?: ViewportSize,
): Promise<void> {
  return invoke("camera_set", { camera, viewport: viewport ?? null });
}

/** Listen for backend-side document changes (re-fetch + repaint). */
export async function onDocumentChanged(cb: () => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen("document-changed", cb);
  return unlisten;
}

/**
 * Live script-host output (M6.12): the backend emits `script-frames` with one
 * `ScriptFrameState` payload whenever a scripted entity's draw surface, UI
 * tree or error state updates. Payload is a single frame — merge by
 * `script_id` (see App.tsx).
 */
export async function onScriptFrames(
  cb: (frame: ScriptFrameState) => void,
): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  const unlisten = await listen<ScriptFrameState>("script-frames", (ev) => cb(ev.payload));
  return unlisten;
}

/** A script asked for a permission it does not have. */
export async function onPermissionsChanged(cb: () => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen("permissions-changed", cb);
}

/** A script published new output slot values. */
export async function onSlotValues(cb: () => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen("slot-values", cb);
}

/**
 * Forward a component-UI control event to the script host (PROTOCOL §2.9):
 * UI → backend → `UiEvent` → worker → `onUiChanged`. This is the transport
 * for the §5.1 round trip, deliberately NOT a registry command.
 */
export function scriptUiEvent(
  scriptId: string,
  key: string,
  component: string,
  value: unknown,
): Promise<void> {
  return invoke("script_ui_event", {
    scriptId,
    key,
    component,
    value: value ?? null,
    ui: null,
  });
}

/** A report object's request, answered with `answerReport`. */
export interface ReportRequest {
  request: number;
  format: "pdf" | "png" | "md";
  title: string;
  objects: number[];
  asker: number;
}

export async function onReportRequest(cb: (request: ReportRequest) => void): Promise<() => void> {
  const { listen } = await import("@tauri-apps/api/event");
  return listen<ReportRequest>("report-request", (event) => cb(event.payload));
}

export function answerReport(request: number, file: object | null, error?: string): Promise<void> {
  return invoke("report_answer", { request, file, error: error ?? null });
}
