//! Structural (deep, order-sensitive) diff of returned frames — D-010.
//!
//! The host diffs each hook's returned draw frame / UI tree against the
//! previous one. Identical output ⇒ skip repaint and mark the entity clean;
//! changes drive dirty flags, `.fcx` snapshotting and export refreshes.
//!
//! Semantics:
//!  - arrays are order-sensitive (`[a,b]` ≠ `[b,a]`);
//!  - objects are key-order-INsensitive (JSON maps, not shapes);
//!  - numbers compare exactly (`Object.is` except `0`/`-0`, which render
//!    identically and compare equal; NaN equals NaN);
//!  - `null` vs absent keys are different (matches serde round-trips).

/** Deep structural equality: `true` ⇒ no repaint needed. */
export function framesEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a === "number" && typeof b === "number") {
    return Number.isNaN(a) && Number.isNaN(b) ? true : a === b;
  }
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") {
    return false;
  }
  const arrA = Array.isArray(a);
  const arrB = Array.isArray(b);
  if (arrA !== arrB) return false;
  if (arrA) {
    const va = a as unknown[];
    const vb = b as unknown[];
    if (va.length !== vb.length) return false;
    for (let i = 0; i < va.length; i++) {
      if (!framesEqual(va[i], vb[i])) return false;
    }
    return true;
  }
  const oa = a as Record<string, unknown>;
  const ob = b as Record<string, unknown>;
  const ka = Object.keys(oa);
  const kb = Object.keys(ob);
  if (ka.length !== kb.length) return false;
  for (const k of ka) {
    if (!Object.prototype.hasOwnProperty.call(ob, k)) return false;
    if (!framesEqual(oa[k], ob[k])) return false;
  }
  return true;
}

/** Verdict of a diff: whether to emit a frame and how to label it. */
export interface DiffVerdict<T> {
  /** The frame to emit (null = no update; e.g. hook returned canvas.done()). */
  next: T | null;
  /** true when `next` differs from `prev` (or there is no previous frame). */
  changed: boolean;
  /** true when the outgoing message should be sent at all. */
  emit: boolean;
}

/**
 * Diff `next` against `prev` and decide emission (D-010):
 *  - `next === null` (nothing returned) → nothing is emitted;
 *  - first frame (prev === undefined) → emitted, `changed: false` counts as
 *    the initial state (the backend stores it; there is nothing to repaint);
 *  - structurally equal → not emitted, entity stays clean;
 *  - different → emitted with `changed: true`.
 */
export function diffFrame<T>(prev: T | undefined, next: T | null): DiffVerdict<T> {
  if (next === null) return { next, changed: false, emit: false };
  if (prev === undefined) return { next, changed: false, emit: true };
  if (framesEqual(prev, next)) return { next, changed: false, emit: false };
  return { next, changed: true, emit: true };
}
