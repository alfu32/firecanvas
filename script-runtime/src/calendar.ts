//! `calendar.ics` — events as an iCalendar file (RFC 5545) that calendar
//! applications import. Times are local ("floating"): 08:00 is 08:00 wherever
//! the calendar is.

export interface CalendarEvent {
  /** `2026-12-07T08:00` (local time), or `2026-12-07` for the whole day. */
  start: string;
  /** Length; 60 when absent. */
  minutes?: number;
  title: string;
  description?: string;
}

const WHEN = /^(\d{4})-(\d\d)-(\d\d)(?:[T ](\d\d):(\d\d))?$/;

const stamp = (d: Date, time: boolean) => d.toISOString().replace(/[-:]/g, "").slice(0, time ? 15 : 8);

/** Text values: backslashes, separators and line ends are escaped. */
const escape = (text: string) => text.replace(/\\/g, "\\\\").replace(/;/g, "\;").replace(/,/g, "\\,").replace(/\r?\n/g, "\\n");

/** Lines are at most 75 octets; longer ones go on after a space. */
function fold(line: string): string {
  const out: string[] = [];
  let part = "", size = 0;
  for (const char of line) {
    const bytes = new TextEncoder().encode(char).length;
    if (size + bytes > (out.length ? 74 : 75)) {
      out.push(part);
      part = "";
      size = 0;
    }
    part += char;
    size += bytes;
  }
  out.push(part);
  return out.join("\r\n ");
}

/** FNV-1a: the same event keeps its identity, so importing again updates it. */
const identity = (text: string) => {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193) >>> 0;
  return h.toString(16).padStart(8, "0");
};

/** One calendar with the events; throws on an unreadable start. */
export function ics(events: CalendarEvent[], now = new Date()): string {
  const lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//K3D0//FireCanvas//EN", "CALSCALE:GREGORIAN"];
  for (const event of events) {
    const m = WHEN.exec(String(event.start ?? ""));
    if (!m) throw new Error(`calendar: '${event.start}' is not a date such as 2026-12-07T08:00`);
    const [, y, mo, d, h, min] = m;
    const start = new Date(Date.UTC(+y!, +mo! - 1, +d!, +(h ?? 0), +(min ?? 0)));
    const timed = h !== undefined;
    const end = new Date(start.getTime() + (timed ? (event.minutes ?? 60) * 60_000 : 86_400_000));
    const kind = timed ? "" : ";VALUE=DATE";
    // one meal per time: the same slot sent again replaces the old entry
    lines.push(
      "BEGIN:VEVENT",
      `UID:${stamp(start, timed)}-${identity(String(event.title).split(":")[0]!)}@firecanvas`,
      `DTSTAMP:${stamp(now, true)}Z`,
      `DTSTART${kind}:${stamp(start, timed)}`,
      `DTEND${kind}:${stamp(end, timed)}`,
      `SUMMARY:${escape(String(event.title))}`,
      ...(event.description ? [`DESCRIPTION:${escape(String(event.description))}`] : []),
      "END:VEVENT",
    );
  }
  lines.push("END:VCALENDAR");
  return lines.map(fold).join("\r\n") + "\r\n";
}

export const calendar = { ics } as const;
