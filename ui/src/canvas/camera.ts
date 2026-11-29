/**
 * The canvas owns pan and zoom; the snapshot only mirrors them. A snapshot
 * that still holds an older camera would make the view jump back to it.
 */

import type { Camera, Snapshot } from "@/types";

/** The last camera stored, and the last fetch that was started before it. */
export interface SentCamera {
  camera: Camera;
  fetchSeq: number;
}

export function withCamera(snapshot: Snapshot, camera: Camera): Snapshot {
  return { ...snapshot, document: { ...snapshot.document, camera } };
}

/** A fetched snapshot, with the camera corrected if it predates `sent`. */
export function currentCamera(fetched: Snapshot, fetchSeq: number, sent: SentCamera | null): Snapshot {
  return sent && fetchSeq <= sent.fetchSeq ? withCamera(fetched, sent.camera) : fetched;
}
