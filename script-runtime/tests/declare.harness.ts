// Shared driver for host-level tests: collects outbound messages and can
// answer host calls like the backend would.

import { ScriptHost } from "../src/host.ts";
import type { DrawCmd, HostMessage } from "../src/protocol.ts";

interface Answer {
  delayMs?: number;
  result?: unknown;
}

export class Collector {
  all: Array<Record<string, any>> = [];
  messages(type: string, id: string) {
    return this.all.filter((m) => m.type === type && m.scriptId === id);
  }
  last(type: string, id: string) {
    return this.messages(type, id).at(-1)!;
  }
  frames(id: string) {
    return this.messages("draw_list_frame", id);
  }
  async until(done: () => boolean, ms = 3000): Promise<void> {
    const end = Date.now() + ms;
    while (!done()) {
      if (Date.now() > end) throw new Error(`timed out; got ${JSON.stringify(this.all).slice(0, 600)}`);
      await Bun.sleep(10);
    }
  }
  async draw(id: string): Promise<DrawCmd[]> {
    await this.until(() => this.frames(id).length > 0);
    return this.frames(id)[0]!.frame as DrawCmd[];
  }
  async error(id: string): Promise<{ message: string }> {
    await this.until(() => this.all.some((m) => m.type === "error"));
    const found = this.all.find((m) => m.type === "error") as { message: string };
    this.all = this.all.filter((m) => m.type !== "error");
    return found;
  }
}

export function boot(opts: { budgetMs?: number; answer?: Answer } = {}): { host: ScriptHost; col: Collector } {
  const col = new Collector();
  const host: ScriptHost = new ScriptHost({
    budgetMs: opts.budgetMs ?? 1000,
    send: (m: HostMessage) => {
      col.all.push(m as unknown as Record<string, any>);
      if (m.type === "host_call" && opts.answer) {
        setTimeout(() => {
          host.handleMessage({ type: "host_call_result", id: m.id, ok: true, result: opts.answer!.result });
        }, opts.answer.delayMs ?? 0);
      }
    },
  });
  return { host, col };
}

export function run(host: ScriptHost, scriptId: string, source: string, extra: Record<string, unknown> = {}): void {
  host.handleMessage({
    type: "run_script",
    scriptId,
    classKey: `class-${Bun.hash(source)}`,
    source,
    width: 100,
    height: 100,
    data: null,
    init: null,
    self: null,
    ...extra,
  });
}
