//! Worker-side host-bridge stubs (DESIGN.md §5, "Host-bridged capabilities").
//!
//! Workers never touch the network, the DB or the raw filesystem: every
//! capability call is forwarded as an RPC `host_call` message to the Rust
//! backend (via the host process) and resolved by a `host_call_result`
//! reply. Capability gating, logging and path-jailing happen Rust-side
//! (D-005 consequence); the webview surfaces per-connection permission
//! prompts (M8).
//!
//! The Rust implementations arrive in M8 (http/fs) and M9 (db); these typed
//! stubs define the exact call surface scripts and `firecanvas.d.ts` (M7)
//! will see. The `model` capability (DESIGN.md §5.2, D-018) is implemented
//! in `src/model.ts` on top of the same bridge.

type PostMessage = (msg: unknown) => void;

let post: PostMessage = () => {
  throw new Error("host bridge not initialized");
};

let seqCounter = 0;

interface Pending {
  resolve: (v: unknown) => void;
  reject: (e: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

const pending = new Map<string, Pending>();

/** Called by the worker entry for every `host_call_result` from the parent. */
export function resolveHostCall(id: string, ok: boolean, result: unknown, error?: string): void {
  const p = pending.get(id);
  if (!p) return;
  pending.delete(id);
  clearTimeout(p.timer);
  if (ok) p.resolve(result);
  else p.reject(new Error(error ?? "host call failed"));
}

/**
 * Forward a capability call to the backend and await its result.
 * Throws when the backend rejects (capability denied, driver error, …).
 *
 * `capability` ∈ `"http" | "db" | "fs" | "model"`. `model` is the document
 * model access API (DESIGN.md §5.2, D-018): `method` carries the op
 * (`get/query/selection/update/create/delete`), `params` the op payload —
 * typed surface in `src/model.ts`.
 */
export async function hostCall(
  capability: "http" | "db" | "fs" | "table" | "memory" | "report" | "ai" | "mail" | "model",
  method: string,
  params: Record<string, unknown>,
  timeoutMs = 30_000,
): Promise<unknown> {
  const id = `hc-${++seqCounter}-${Math.random().toString(36).slice(2, 8)}`;
  const promise = new Promise<unknown>((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`host call timeout: ${capability}.${method}`));
    }, timeoutMs);
    pending.set(id, { resolve, reject, timer });
  });
  post({ kind: "host_call", id, capability, method, params });
  return promise;
}

/** Wire the bridge to the worker's parent port. Called once by the worker entry. */
export function initBridge(send: PostMessage): void {
  post = send;
}

// ---------------------------------------------------------------------------
// http — logged and capability-gated Rust-side; workers get no raw network.
// ---------------------------------------------------------------------------

export interface FetchInit {
  /** A key of Data ▸ API keys, added to the request by the application; `""` = the only one for the host. */
  apiKey?: string;
  /** `base64` returns a binary body as base64. */
  encoding?: "base64";
  method?: string;
  headers?: Record<string, string>;
  body?: string;
}

/** Response-like value returned by `http.fetch` (body delivered as text). */
export interface FetchResponse {
  ok: boolean;
  status: number;
  statusText: string;
  headers: Record<string, string>;
  text(): Promise<string>;
  json(): Promise<unknown>;
}

/**
 * `http.fetch(url, init)` — bridged to the Rust client so requests are
 * logged and capability-gated. Shape mirrors the platform `fetch` Response.
 */
export async function fetch(url: string, init: FetchInit = {}): Promise<FetchResponse> {
  const raw = (await hostCall("http", "fetch", { url, init })) as {
    status: number;
    statusText?: string;
    headers?: Record<string, string>;
    body?: string;
  };
  const body = raw.body ?? "";
  return {
    ok: raw.status >= 200 && raw.status < 300,
    status: raw.status,
    statusText: raw.statusText ?? "",
    headers: raw.headers ?? {},
    text: async () => body,
    json: async () => JSON.parse(body),
  };
}

export const http = { fetch } as const;

// ---------------------------------------------------------------------------
// db — proxied to firecanvas-db (M9); columnar JSON result.
// ---------------------------------------------------------------------------

export interface DbResult {
  columns: string[];
  rows: Array<Record<string, unknown>>;
}

/** `db.query(connection, sql, params)` — read query, `{columns, rows}`. */
export function query(connection: string, sql: string, params: unknown[] = []): Promise<DbResult> {
  return hostCall("db", "query", { connection, sql, params }) as Promise<DbResult>;
}

/** `db.exec(connection, sql, params)` — mutating statement, `{ affected }`. */
export function exec(connection: string, sql: string, params: unknown[] = []): Promise<{ affected: number }> {
  return hostCall("db", "exec", { connection, sql, params }) as Promise<{ affected: number }>;
}

export const db = { query, exec } as const;

// ---------------------------------------------------------------------------
// mail — read only; the backend holds the passwords.
// ---------------------------------------------------------------------------

export interface MailFilter {
  /** An account of Objects ▸ Mail accounts; the only one when omitted. */
  account?: string;
  folder?: string;
  from?: string;
  subject?: string;
  /** Words in the text. */
  contains?: string;
  unread?: boolean;
  /** Received in the last this many days. */
  days?: number;
  limit?: number;
}

export interface MailMessage {
  uid: number | string;
  from: string;
  to: string;
  subject: string;
  date: string | null;
  unread: boolean;
  text: string;
}

export interface OutgoingMail {
  /** An account of Objects ▸ Mail accounts; the only one when omitted. */
  account?: string;
  /** Addresses, separated by commas, or a list. */
  to: string | string[];
  subject: string;
  text: string;
  attachments?: Array<{ name: string; type?: string; content?: string; base64?: string }>;
}

export const mail = {
  /** Send a message through an account's sending server. */
  send: (message: OutgoingMail) => hostCall("mail", "send", { ...message }, 90_000) as Promise<{ to: string[] }>,
  /** Matching messages, newest first. */
  search: (filter: MailFilter = {}) =>
    hostCall("mail", "search", { ...filter }, 90_000) as Promise<{ messages: MailMessage[] }>,
} as const;

// ---------------------------------------------------------------------------
// ai — the backend holds the user's keys; scripts name an account.
// ---------------------------------------------------------------------------

export interface AiRequest {
  prompt: string;
  /** The task and instructions. */
  system?: string;
  /** Let the model search the web (Claude accounts only). */
  search?: boolean;
  /** An account of Data ▸ AI accounts; the only one when omitted. */
  account?: string;
  model?: string;
}

export const ai = {
  complete: (request: AiRequest) =>
    hostCall("ai", "complete", { ...request }, 600_000) as Promise<{ text: string; model: string; stopReason: string }>,
} as const;

// ---------------------------------------------------------------------------
// memory — what an object keeps in the document between runs.
// ---------------------------------------------------------------------------

export const memory = {
  /** The saved value, `null` when there is none. */
  load: <T = unknown>() => hostCall("memory", "load", {}) as Promise<T | null>,
  /** Keep a JSON value (at most 1 MB) with this object; `null` forgets. */
  save: (value: unknown) => hostCall("memory", "save", { value }) as Promise<void>,
} as const;

// ---------------------------------------------------------------------------
// report — drawn by the application window.
// ---------------------------------------------------------------------------

/** A file a script can attach or send on. */
export interface FileValue {
  name: string;
  type: string;
  base64: string;
}

export const report = {
  /** A report of the objects linked into this one (the whole drawing when none). */
  make: (request: { format?: "pdf" | "png" | "md"; title?: string; upstream?: boolean } = {}) =>
    hostCall("report", "make", { ...request }, 70_000) as Promise<FileValue>,
} as const;

// ---------------------------------------------------------------------------
// fs — jailed to configured workspace roots Rust-side.
// ---------------------------------------------------------------------------

/** `fs.readFile(path)` — text of a jailed path, or its bytes as base64. */
export function readFile(path: string, encoding: "utf8" | "base64" = "utf8"): Promise<string> {
  return hostCall("fs", "readFile", { path, encoding }) as Promise<string>;
}

/** `fs.writeFile(path, content)` — write inside a jailed root. */
export function writeFile(path: string, content: string): Promise<void> {
  return hostCall("fs", "writeFile", { path, content, encoding: "utf8" }) as Promise<void>;
}

/** `fs.list(path)` — directory listing inside a jailed root. */
export function list(path: string): Promise<string[]> {
  return hostCall("fs", "list", { path }) as Promise<string[]>;
}

/** `fs.exists(path)` — existence check inside a jailed root. */
export function exists(path: string): Promise<boolean> {
  return hostCall("fs", "exists", { path }) as Promise<boolean>;
}

export const fs = { readFile, writeFile, list, exists } as const;

export { xml } from "./xml.ts";
