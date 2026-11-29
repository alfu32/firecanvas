/** The documents opened or saved lately, newest first (kept in the webview). */

export interface RecentFile {
  path: string;
  /** Milliseconds since the epoch. */
  at: number;
}

const KEY = "firecanvas-recent";
const LIMIT = 10;

export function loadRecent(): RecentFile[] {
  try {
    const list = JSON.parse(globalThis.localStorage?.getItem(KEY) ?? "[]") as RecentFile[];
    return Array.isArray(list) ? list.filter((f) => typeof f?.path === "string") : [];
  } catch {
    return [];
  }
}

function store(list: RecentFile[]): RecentFile[] {
  try {
    globalThis.localStorage?.setItem(KEY, JSON.stringify(list));
  } catch {
    // the list still holds for this session
  }
  return list;
}

export function remember(list: RecentFile[], path: string, at = Date.now()): RecentFile[] {
  return store([{ path, at }, ...list.filter((f) => f.path !== path)].slice(0, LIMIT));
}

export function forget(list: RecentFile[], path: string): RecentFile[] {
  return store(list.filter((f) => f.path !== path));
}

/** "Just now", "5 min ago", "3 h ago" or the date. */
export function age(at: number, now = Date.now()): string {
  const minutes = Math.floor((now - at) / 60_000);
  if (minutes < 1) return "Just now";
  if (minutes < 60) return `${minutes} min ago`;
  if (minutes < 24 * 60) return `${Math.floor(minutes / 60)} h ago`;
  return new Date(at).toLocaleDateString();
}
