// Ambient declarations for the Bun runtime + test APIs, so `tsc --noEmit`
// passes with ZERO npm dependencies (project rule). These are deliberately
// minimal — the authoritative behavior lives in Bun's own types; if this
// package ever takes on dev dependencies, replace this file with
// `@types/bun` + `@types/node` and delete it.

// Bun globals used by the host/worker.
declare const Bun: {
  /** wyhash of a string (deterministic within a process). */
  hash(input: string): number;
  /** Write text to a file (creates parent directories). */
  write(path: string, data: string): Promise<number>;
  /** TS/TSX/JS transpiler (used to pre-transpile user scripts, D-011). */
  Transpiler: new (opts?: { loader?: string; [k: string]: unknown }) => {
    transformSync(code: string): string;
  };
  /** stdin as an async byte stream (host entry reads JSON lines). */
  stdin: { stream(): AsyncIterable<unknown> };
  sleep(ms: number): Promise<void>;
};

declare const process: {
  stdout: { write(s: string): boolean };
  stderr: { write(s: string): boolean };
  env: Record<string, string | undefined>;
  execPath: string;
  exit(code?: number): never;
  on(event: string, listener: (...args: unknown[]) => void): void;
};

declare interface ImportMeta {
  main: boolean;
  dir: string;
  url: string;
}

// Workers (parent side) and worker globals.
declare const Worker: {
  new (url: string | URL, opts?: { name?: string; [k: string]: unknown }): {
    postMessage(m: unknown): void;
    terminate(): void;
    addEventListener(type: string, cb: (ev: never) => void): void;
  };
};

declare const self: {
  postMessage(m: unknown): void;
  onmessage: ((ev: MessageEvent<unknown>) => void) | null;
};

declare interface MessageEvent<T> {
  data: T;
}

declare interface ErrorEvent {
  message: string;
  filename?: string;
  lineno?: number;
}

// Timers (not part of lib.es2022).
declare function setTimeout(cb: (...args: unknown[]) => void, ms?: number): unknown;
declare function clearTimeout(t: unknown): void;
declare function setInterval(cb: (...args: unknown[]) => void, ms?: number): unknown;
declare function clearInterval(t: unknown): void;

// Node built-ins used by the host (minimal surface).
declare module "node:url" {
  export function pathToFileURL(p: string): URL;
}
declare module "node:path" {
  export function dirname(p: string): string;
}
declare module "node:async_hooks" {
  export class AsyncLocalStorage<T> {
    getStore(): T | undefined;
    run<R>(store: T, fn: () => R): R;
  }
}
declare module "node:fs/promises" {
  export function readFile(path: string | URL, enc?: string): Promise<string>;
}

// bun:test (minimal; loose on purpose — matcher behavior is Bun's business).
type Matchers = {
  toBe(expected: unknown): void;
  toEqual(expected: unknown): void;
  toThrow(pattern?: RegExp | string | (new (...args: never[]) => Error)): void;
  toBeDefined(): void;
  toBeUndefined(): void;
  toBeNull(): void;
  toMatchObject(expected: unknown): void;
  toHaveProperty(key: string): void;
  toBeGreaterThanOrEqual(n: number): void;
  toBeLessThanOrEqual(n: number): void;
  toBeLessThan(n: number): void;
  toBeGreaterThan(n: number): void;
  toContain(v: unknown): void;
  toHaveLength(n: number): void;
};

declare module "bun:test" {
  export function describe(name: string, fn: () => void): void;
  export function test(
    name: string,
    fn: () => void | Promise<void>,
    timeoutMs?: number,
  ): void;
  export function expect(actual: unknown, message?: string): Matchers & { not: Matchers };
}

// Open JSX element names (D-014): any lowercase tag is an intrinsic element
// resolved by the webview ComponentRegistry at runtime; typed checking of
// registry component props lands with ui/src/uirender (M6.7).
// (This file is a global script — no `declare global` needed.)
namespace JSX {
  interface Element {}
  interface ElementChildrenAttribute {
    children: {};
  }
  interface IntrinsicElements {
    [elemName: string]: Record<string, unknown>;
  }
}
