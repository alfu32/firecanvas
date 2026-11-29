/**
 * The pen tool and the node editor of Bézier paths, as one canvas gesture
 * layer: the canvas offers it every pointer event first.
 *
 * Pen: click adds a node, dragging gives it a curve, clicking the first node
 * closes the path; Enter, double-click or leaving the tool finishes it.
 * Nodes (double-click a path): drag nodes and control points (Ctrl moves one
 * side only); double-click a segment adds a node, a node toggles corner /
 * smooth; Delete removes the picked node; Escape leaves.
 */

import { useCallback, useEffect, useRef, useState } from "react";

import type { Tool } from "@/actions";
import { runCommand } from "@/ipc";
import type { Entity, PathData } from "@/types";
import type { Cam } from "./editing";
import { entityCenter, rotateAround } from "./hittest";
import {
  mapPath,
  moveHandle,
  moveNode,
  nearestSegment,
  pathOf,
  removeNode,
  type Side,
  splitSegment,
  toggleSmooth,
  tracePath,
  type XY,
} from "./path";

/** Grab radius of nodes and control points, screen px. */
const GRAB = 8;

interface Draft {
  path: PathData;
  /** Where the pointer is, for the segment still to be placed. */
  cursor: XY;
  /** The node being given a curve by dragging. */
  dragging: boolean;
}

interface Editing {
  id: number;
  path: PathData;
  active: number | null;
  drag: { index: number; side: Side | null; moved: boolean } | null;
}

/** A path with its rotation baked into the nodes, which is how it is edited. */
function unrotated(e: Entity): PathData | null {
  const path = pathOf(e);
  if (!path || !e.rotation_deg) return path;
  const c = entityCenter(e);
  return mapPath(path, ([x, y]) => {
    const r = rotateAround({ x, y }, c, e.rotation_deg);
    return [r.x, r.y];
  });
}

const near = (a: XY, b: XY, cam: Cam) => Math.hypot(a[0] - b[0], a[1] - b[1]) * cam.zoom <= GRAB;

export function usePathTools({
  tool,
  entities,
  onCreated,
  onCommandRun,
}: {
  tool: Tool;
  entities: Entity[];
  onCreated: (id: number) => void;
  onCommandRun: () => void;
}) {
  const draft = useRef<Draft | null>(null);
  const editing = useRef<Editing | null>(null);
  /** Bumped on every change, so that the canvas repaints. */
  const [version, setVersion] = useState(0);
  const changed = useCallback(() => setVersion((v) => v + 1), []);

  const finish = useCallback(
    (closed = false) => {
      const d = draft.current;
      draft.current = null;
      changed();
      if (!d || d.path.nodes.length < 2) return;
      void runCommand("entity.create.path", { nodes: d.path.nodes, closed })
        .then((out) => {
          onCreated((out as { id: number }).id);
          onCommandRun();
        })
        .catch((err) => console.error("entity.create.path failed:", err));
    },
    [changed, onCreated, onCommandRun],
  );

  const commit = useCallback(() => {
    const ed = editing.current;
    if (!ed) return;
    void runCommand("entity.update", { id: ed.id, nodes: ed.path.nodes, closed: ed.path.closed, rotation_deg: 0 })
      .then(onCommandRun)
      .catch((err) => console.error("entity.update (path) failed:", err));
  }, [onCommandRun]);

  const stopEditing = useCallback(() => {
    if (!editing.current) return;
    editing.current = null;
    changed();
  }, [changed]);

  // leaving the pen keeps what was drawn; other tools end node editing
  useEffect(() => {
    if (tool !== "path") finish();
    if (tool !== "select") stopEditing();
  }, [tool, finish, stopEditing]);

  // undo, deletion and other changes from outside
  useEffect(() => {
    const ed = editing.current;
    if (!ed || ed.drag) return;
    const e = entities.find((x) => x.id === ed.id);
    const path = e && unrotated(e);
    if (!path) return stopEditing();
    ed.path = path;
    if (ed.active != null && ed.active >= path.nodes.length) ed.active = null;
    changed();
  }, [entities, stopEditing, changed]);

  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      const ed = editing.current;
      if (draft.current && ev.key === "Enter") finish();
      else if (ed && ev.key === "Escape") stopEditing();
      else if (ed && ed.active != null && (ev.key === "Delete" || ev.key === "Backspace")) {
        ed.path = removeNode(ed.path, ed.active);
        ed.active = null;
        changed();
        commit();
      } else return;
      // the key was for the path, not for the entity or the application
      ev.preventDefault();
      ev.stopImmediatePropagation();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [finish, stopEditing, changed, commit]);

  /** Whether the press was used. `at` is `world` snapped to the grid, if on. */
  const pointerDown = (world: XY, at: XY, cam: Cam): boolean => {
    if (tool === "path") {
      const d = draft.current;
      if (!d) {
        draft.current = { path: { nodes: [{ p: at }], closed: false }, cursor: at, dragging: true };
      } else if (d.path.nodes.length > 1 && near(world, d.path.nodes[0].p, cam)) {
        finish(true);
        return true;
      } else if (!near(at, d.path.nodes[d.path.nodes.length - 1].p, cam)) {
        d.path = { closed: false, nodes: [...d.path.nodes, { p: at }] };
        d.dragging = true;
      }
      changed();
      return true;
    }
    const ed = editing.current;
    if (!ed || tool !== "select") return false;
    // control points first: they may sit on top of their node
    for (const [index, node] of ed.path.nodes.entries()) {
      for (const side of ["in", "out"] as const) {
        if (node[side] && near(world, node[side]!, cam) && !near(node[side]!, node.p, cam)) {
          ed.drag = { index, side, moved: false };
          ed.active = index;
          changed();
          return true;
        }
      }
    }
    const index = ed.path.nodes.findIndex((n) => near(world, n.p, cam));
    if (index >= 0) {
      ed.drag = { index, side: null, moved: false };
      ed.active = index;
      changed();
      return true;
    }
    const hit = nearestSegment(ed.path, world);
    if (hit && hit.distance * cam.zoom <= GRAB) return true; // a double-click adds a node here
    stopEditing();
    return false;
  };

  const pointerMove = (world: XY, at: XY, cam: Cam, independent: boolean): boolean => {
    const d = draft.current;
    if (tool === "path") {
      if (!d) return false;
      d.cursor = at;
      if (d.dragging) {
        const last = d.path.nodes[d.path.nodes.length - 1];
        // a drag pulls out a pair of control points
        const curved = !near(world, last.p, cam);
        const mirrored: XY = [2 * last.p[0] - world[0], 2 * last.p[1] - world[1]];
        const node = curved ? { p: last.p, in: mirrored, out: world } : { p: last.p };
        d.path = { closed: false, nodes: [...d.path.nodes.slice(0, -1), node] };
      }
      changed();
      return true;
    }
    const ed = editing.current;
    if (!ed?.drag) return false;
    const { index, side } = ed.drag;
    ed.path = side ? moveHandle(ed.path, index, side, world, independent) : moveNode(ed.path, index, at);
    ed.drag.moved = true;
    changed();
    return true;
  };

  const pointerUp = (): boolean => {
    if (tool === "path") {
      if (draft.current) draft.current.dragging = false;
      return true;
    }
    const ed = editing.current;
    if (!ed?.drag) return false;
    const { moved } = ed.drag;
    ed.drag = null;
    if (moved) commit();
    return true;
  };

  const doubleClick = (world: XY, hit: Entity | null, cam: Cam): boolean => {
    if (tool === "path") {
      finish();
      return true;
    }
    if (tool !== "select") return false;
    const ed = editing.current;
    if (!ed) {
      const path = hit && unrotated(hit);
      if (!hit || !path) return false;
      editing.current = { id: hit.id, path, active: null, drag: null };
      changed();
      return true;
    }
    const index = ed.path.nodes.findIndex((n) => near(world, n.p, cam));
    if (index >= 0) {
      ed.path = toggleSmooth(ed.path, index);
      ed.active = index;
    } else {
      const on = nearestSegment(ed.path, world);
      if (!on || on.distance * cam.zoom > GRAB) return true;
      const [segment, t] = [on.segment, on.t];
      ed.path = splitSegment(ed.path, segment, t);
      ed.active = segment + 1;
    }
    changed();
    commit();
    return true;
  };

  /** The entity as it looks while its nodes are edited. */
  const preview = (e: Entity): Entity => {
    const ed = editing.current;
    return ed && ed.id === e.id ? { ...e, rotation_deg: 0, data: ed.path } : e;
  };

  /** The unfinished path, or the nodes being edited. */
  const draw = (ctx: CanvasRenderingContext2D, cam: Cam) => {
    const screen = ([x, y]: XY): XY => [(x + cam.pan_x) * cam.zoom, (y + cam.pan_y) * cam.zoom];
    const d = draft.current;
    const ed = editing.current;
    const path = d ? d.path : ed?.path;
    if (!path) return;
    ctx.save();
    ctx.strokeStyle = "#1f6feb";
    ctx.lineWidth = 1.25;
    ctx.beginPath();
    const shown = d && !d.dragging ? { closed: false, nodes: [...path.nodes, { p: d.cursor }] } : path;
    tracePath(ctx, shown, screen);
    ctx.stroke();
    path.nodes.forEach((node, i) => {
      const [x, y] = screen(node.p);
      for (const handle of [node.in, node.out]) {
        if (!handle) continue;
        const [hx, hy] = screen(handle);
        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.lineTo(hx, hy);
        ctx.stroke();
        ctx.beginPath();
        ctx.arc(hx, hy, 3.5, 0, Math.PI * 2);
        ctx.fillStyle = "#ffffff";
        ctx.fill();
        ctx.stroke();
      }
      ctx.fillStyle = ed?.active === i || (d && i === 0) ? "#1f6feb" : "#ffffff";
      ctx.fillRect(x - 4, y - 4, 8, 8);
      ctx.strokeRect(x - 4, y - 4, 8, 8);
    });
    ctx.restore();
  };

  const hint =
    tool === "path"
      ? "Path — click to add points, drag for curves · click the first point to close · Enter finishes"
      : editing.current
        ? "Nodes — drag to shape · double-click adds or smooths · Delete removes · Esc leaves"
        : null;

  return { pointerDown, pointerMove, pointerUp, doubleClick, preview, draw, hint, editingId: editing.current?.id ?? null, version };
}
