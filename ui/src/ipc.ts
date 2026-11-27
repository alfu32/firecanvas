/**
 * Tauri IPC wrappers. Typed commands for state reads/canvas sync;
 * `runCommand` for every user action — the registry is the only dispatch
 * path for buttons (DESIGN.md §8.1).
 */

import { invoke } from "@tauri-apps/api/core";
import type { Camera, CommandInfo, Snapshot, ViewportSize } from "./types";

/** Full snapshot of the open document (paint input). */
export function fetchSnapshot(): Promise<Snapshot> {
  return invoke("document_get");
}

/** Dispatch a registry command; args are validated backend-side. */
export function runCommand(id: string, args?: unknown): Promise<unknown> {
  return invoke("commands_run", { id, args: args ?? null });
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
