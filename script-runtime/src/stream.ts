//! Packets over slots (D-036). A slot holds a value; a *stream* is a slot
//! value carrying its recent emissions, numbered, so that a receiver sees each
//! one in order — also two equal ones, and several that arrived between two of
//! its runs.

export interface Stream {
  /** Which emitter run this is: numbering starts again with a new one. */
  $stream: string;
  packets: [number, unknown][];
}

/** Packets kept for receivers that run less often than the emitter. */
export const BUFFER = 64;

export function isStream(value: unknown): value is Stream {
  const v = value as Stream | null;
  return typeof v?.$stream === "string" && Array.isArray(v.packets);
}

/** What the slot looks like as a plain value: the newest packet. */
export function latest(value: unknown): unknown {
  return isStream(value) ? (value.packets.at(-1)?.[1] ?? null) : value;
}

/** The stream with one more packet. `previous` is the slot's value so far. */
export function emit(previous: unknown, epoch: string, value: unknown): Stream {
  const mine = isStream(previous) && previous.$stream === epoch ? previous.packets : [];
  const seq = (mine.at(-1)?.[0] ?? 0) + 1;
  return { $stream: epoch, packets: [...mine, [seq, value === undefined ? null : value] as [number, unknown]].slice(-BUFFER) };
}

/** What a receiver has seen of one input. */
export interface Cursor {
  stream?: string;
  seq?: number;
  plain?: string;
}

/**
 * The packets of an input not yet received, updating `cursor`. A value that is
 * not a stream counts as one packet each time it changes.
 */
export function receive(cursor: Cursor, value: unknown): unknown[] {
  if (isStream(value)) {
    const seen = cursor.stream === value.$stream ? (cursor.seq ?? 0) : 0;
    const fresh = value.packets.filter(([seq]) => seq > seen);
    cursor.stream = value.$stream;
    cursor.seq = value.packets.at(-1)?.[0] ?? 0;
    return fresh.map(([, v]) => v);
  }
  if (value === null || value === undefined) return [];
  const text = JSON.stringify(value);
  if (cursor.plain === text) return [];
  cursor.plain = text;
  return [value];
}
