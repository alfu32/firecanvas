/**
 * The outside world of an exported web app: web requests, an AI service with
 * the visitor's own key, CSV and HTML tables, and what the browser keeps.
 * Keys are typed by the visitor and never part of the page.
 */

import type { Services } from "./engine";

export interface ApiKey {
  host: string;
  header: string;
  key: string;
}

export interface Credentials {
  ai: { provider: "anthropic" | "openai" | "openai-compatible"; address: string; key: string; model: string };
  keys: Record<string, ApiKey>;
}

export const NO_CREDENTIALS: Credentials = { ai: { provider: "anthropic", address: "", key: "", model: "" }, keys: {} };

const CLAUDE_DEFAULT = "claude-opus-5-5";

/** `host:port` of an address. */
export function hostOf(address: string): string {
  const url = new URL(address.includes("://") ? address : `https://${address}`);
  return `${url.hostname}:${url.port || (url.protocol === "http:" ? 80 : 443)}`;
}

const local = (url: URL) => ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);

const toBase64 = (bytes: Uint8Array) => {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
};

export async function webFetch(
  url: string,
  init: Record<string, unknown> = {},
  credentials: () => Credentials,
  allow: (what: string) => boolean,
): Promise<unknown> {
  const target = new URL(url);
  if (!["http:", "https:"].includes(target.protocol)) throw new Error("only http and https addresses can be fetched");
  const headers = new Headers((init.headers ?? {}) as Record<string, string>);
  if (typeof init.apiKey === "string") {
    const name = init.apiKey;
    const host = hostOf(url);
    const keys = credentials().keys;
    const found = name ? keys[name] : Object.values(keys).find((k) => hostOf(k.host) === host);
    if (!found?.key) throw new Error(`no API key ${name ? `named '${name}'` : `for ${host}`} (enter it under Keys)`);
    if (hostOf(found.host) !== host) throw new Error(`the API key is for ${found.host}, not for ${host}`);
    if (target.protocol !== "https:" && !local(target)) throw new Error("an API key is only sent over https");
    if (!allow(`use your API key for ${host}`)) throw new Error("permission required: not allowed");
    headers.set(found.header, found.key);
  }
  let response: Response;
  try {
    response = await fetch(url, {
      method: String(init.method ?? "GET"),
      headers,
      body: typeof init.body === "string" ? init.body : undefined,
      // a key must not follow a redirect elsewhere
      redirect: typeof init.apiKey === "string" ? "error" : "follow",
    });
  } catch (e) {
    throw new Error(`the browser could not fetch ${target.host} (it may refuse pages from elsewhere): ${(e as Error).message}`);
  }
  const body =
    init.encoding === "base64" ? toBase64(new Uint8Array(await response.arrayBuffer())) : await response.text();
  return {
    ok: response.ok,
    status: response.status,
    statusText: response.statusText,
    headers: Object.fromEntries(response.headers),
    text: async () => body,
    json: async () => JSON.parse(body),
  };
}

interface Block {
  type: string;
  text?: string;
  citations?: Array<{ url?: string; title?: string }>;
}

/** The answer after the model's last search, with the pages it cites. */
export function claudeText(blocks: Block[]): string {
  let from = 0;
  blocks.forEach((b, i) => {
    if (b.type === "server_tool_use" || b.type.endsWith("_tool_result")) from = i + 1;
  });
  const answer = blocks.slice(from).filter((b) => b.type === "text");
  const sources = [
    ...new Set(
      answer.flatMap((b) => (b.citations ?? []).filter((c) => c.url).map((c) => `- ${c.title ?? "page"}: ${c.url}`)),
    ),
  ];
  return answer.map((b) => b.text ?? "").join("") + (sources.length ? `\n\nSources:\n${sources.join("\n")}` : "");
}

export async function webAi(
  request: Record<string, unknown>,
  credentials: () => Credentials,
  allow: (what: string) => boolean,
): Promise<unknown> {
  const { provider, address, key, model: chosen } = credentials().ai;
  const claude = provider === "anthropic";
  const base = (address || (claude ? "https://api.anthropic.com" : "https://api.openai.com")).replace(/\/+$/, "").replace(/\/v1$/, "");
  const target = new URL(base);
  if (!key && provider !== "openai-compatible") throw new Error("name an AI account: enter your AI key under Keys");
  if (target.protocol !== "https:" && !local(target)) throw new Error("an AI key is only sent over https");
  const model = String(request.model || chosen || (claude ? CLAUDE_DEFAULT : ""));
  if (!model) throw new Error("set the model in the box's properties or under Keys");
  const system = String(request.system ?? "");
  const prompt = String(request.prompt ?? "");
  const search = request.search === true;
  if (search && !claude) throw new Error("web search works with Anthropic (Claude) only: switch it off");
  if (!allow(`send requests to ${target.host} with your AI key (they may be billed to you)`))
    throw new Error("permission required: not allowed");

  const headers: Record<string, string> = { "content-type": "application/json" };
  const body: Record<string, unknown> = claude
    ? { model, max_tokens: 16000, messages: [{ role: "user", content: prompt }], ...(system ? { system } : {}) }
    : { model, messages: [...(system ? [{ role: "system", content: system }] : []), { role: "user", content: prompt }] };
  if (claude) {
    headers["x-api-key"] = key;
    headers["anthropic-version"] = "2023-06-01";
    // the key is the visitor's own, in their own browser
    headers["anthropic-dangerous-direct-browser-access"] = "true";
    if (search) {
      const filters = /^claude-(fable-5|opus-5|sonnet-5|opus-4-[678]|sonnet-4-6)/.test(model);
      body.tools = [{ type: filters ? "web_search_20260209" : "web_search_20250305", name: "web_search", max_uses: 8 }];
    }
  } else if (key) headers.authorization = `Bearer ${key}`;

  const said: Block[] = [];
  for (let turn = 0; turn < 6; turn++) {
    const response = await fetch(`${base}${claude ? "/v1/messages" : "/v1/chat/completions"}`, {
      method: "POST",
      headers,
      body: JSON.stringify(body),
      redirect: "error",
    });
    const answer = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(`the provider answered ${response.status}: ${answer.error?.message ?? "no details"}`);
    if (!claude) {
      const text = answer.choices?.[0]?.message?.content;
      if (typeof text !== "string") throw new Error("the answer has no text");
      return { text, model: answer.model ?? model, stopReason: answer.choices[0].finish_reason ?? "" };
    }
    if (answer.stop_reason === "refusal") throw new Error("the model declined this request");
    said.push(...((answer.content ?? []) as Block[]));
    if (answer.stop_reason !== "pause_turn") return { text: claudeText(said), model: answer.model ?? model, stopReason: answer.stop_reason ?? "" };
    body.messages = [{ role: "user", content: prompt }, { role: "assistant", content: said }];
  }
  throw new Error("the web search did not finish: ask something narrower");
}

/** A cell of text as a number, boolean or text (as the desktop app does). */
function typed(text: string): unknown {
  const s = text.trim();
  if (!s) return null;
  if (/^(true|false)$/i.test(s)) return s.toLowerCase() === "true";
  const digits = s.replace(/^-/, "");
  const numeric = /^(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?$/.test(digits);
  if (numeric && digits.split(/[eE]/)[0].replace(".", "").length <= 15) return Number(s);
  return text;
}

export function csvRows(text: string, delimiter?: string): unknown[][] {
  const source = text.replace(/^﻿/, "").replace(/^[\r\n]+/, "");
  const first = source.split("\n")[0] ?? "";
  const sep =
    delimiter ||
    [",", ";", "\t", "|"].map((d) => [d, first.split(d).length - 1] as const).sort((a, b) => b[1] - a[1])[0][0];
  const out: unknown[][] = [];
  let row: unknown[] = [], cell = "", quoted = false;
  for (let i = 0; i < source.length; i++) {
    const c = source[i];
    if (quoted) {
      if (c === '"' && source[i + 1] === '"') cell += source[++i];
      else if (c === '"') quoted = false;
      else cell += c;
    } else if (c === '"' && cell === "") quoted = true;
    else if (c === sep) {
      row.push(typed(cell));
      cell = "";
    } else if (c === "\n") {
      row.push(typed(cell.replace(/\r$/, "")));
      out.push(row);
      row = [];
      cell = "";
    } else cell += c;
  }
  if (cell !== "" || row.length) out.push([...row, typed(cell.replace(/\r$/, ""))]);
  while (out.length && out[out.length - 1].every((v) => v === null)) out.pop();
  return out;
}

export function shapeTable(grid: unknown[][], header: boolean, format: string, sheet = "", sheets: string[] = []) {
  const width = Math.max(0, ...grid.map((r) => r.length));
  const first = header ? (grid[0] ?? []) : [];
  const columns: string[] = [];
  for (let i = 0; i < width; i++) {
    const base = String(first[i] ?? "").trim() || `column ${i + 1}`;
    let name = base;
    for (let n = 2; columns.includes(name); n++) name = `${base} ${n}`;
    columns.push(name);
  }
  const body = grid.slice(header ? 1 : 0);
  const rows = body.slice(0, 10000).map((r) => Object.fromEntries(columns.map((c, i) => [c, r[i] ?? null])));
  return { columns, rows, format, sheet, sheets, truncated: body.length > 10000 };
}

/** Markup that holds a table, as the desktop app tells it. */
export const looksLikeHtml = (text: string) => {
  const start = text.trimStart().slice(0, 65536).toLowerCase();
  return start.startsWith("<") && ["<table", "<!doctype html", "<html"].some((mark) => start.includes(mark));
};

export async function webTable(data: unknown, options: Record<string, unknown> = {}): Promise<unknown> {
  if (typeof data !== "string") throw new Error("the web app reads CSV and HTML text only");
  const format = String(options.format || "auto");
  if (/^(xlsx|xls|ods)$/.test(format) || /^(UEsDB|0M8R4KGx)/.test(data))
    throw new Error("spreadsheet files are not read by the web app yet");
  const header = options.header !== false;
  if (format === "html" || (format === "auto" && looksLikeHtml(data))) {
    const tables = [...new DOMParser().parseFromString(data, "text/html").querySelectorAll("table")];
    const names = tables.map((t, i) => t.caption?.textContent?.trim() || t.id || `table ${i + 1}`);
    const wanted = String(options.sheet ?? "").trim().toLowerCase();
    const index = !wanted ? 0 : Math.max(names.findIndex((n) => n.toLowerCase() === wanted), Number(wanted) - 1);
    if (!tables[index]) throw new Error(tables.length ? `no table '${wanted}'` : "there is no table");
    const grid = [...tables[index].rows].map((r) => [...r.cells].map((c) => typed((c.textContent ?? "").replace(/\s+/g, " ").trim())));
    return shapeTable(grid, header, "html", names[index], names);
  }
  const delimiter = String(options.delimiter ?? "");
  return shapeTable(csvRows(data, delimiter === "tab" || format === "tsv" ? "\t" : delimiter), header, format === "tsv" ? "tsv" : "csv");
}

/** Browser storage that is allowed to be absent (private windows). */
export function browserStore(id: string) {
  const memory = new Map<string, string>();
  const name = (key: string) => `firecanvas:${id}:${key}`;
  return {
    load(key: string): unknown {
      let text = memory.get(key);
      try {
        text = localStorage.getItem(name(key)) ?? text;
      } catch {
        /* storage refused */
      }
      return text === undefined ? undefined : JSON.parse(text);
    },
    save(key: string, value: unknown): void {
      const text = JSON.stringify(value ?? null);
      memory.set(key, text);
      try {
        localStorage.setItem(name(key), text);
      } catch {
        /* kept for this visit only */
      }
    },
  };
}

export function services(id: string, credentials: () => Credentials, allow: (what: string) => boolean): Services {
  const store = browserStore(id);
  return {
    fetch: (url, init) => webFetch(url, init, credentials, allow),
    ai: (request) => webAi(request, credentials, allow),
    parseTable: webTable,
    load: store.load,
    save: store.save,
  };
}
