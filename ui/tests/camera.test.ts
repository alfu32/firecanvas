import { expect, test } from "bun:test";

import { currentCamera } from "../src/canvas/camera";
import type { Snapshot } from "../src/types";

const old = { pan_x: 0, pan_y: 0, zoom: 1 };
const zoomed = { pan_x: 10, pan_y: 20, zoom: 0.4 };
const snapshot = { document: { camera: old } } as unknown as Snapshot;

test("a fetch started before the camera was stored does not bring the old one back", () => {
  const sent = { camera: zoomed, fetchSeq: 3 };
  expect(currentCamera(snapshot, 3, sent).document.camera).toEqual(zoomed);
  // later fetches are authoritative (zoom commands, opening a document)
  expect(currentCamera(snapshot, 4, sent).document.camera).toEqual(old);
  expect(currentCamera(snapshot, 1, null)).toBe(snapshot);
});
