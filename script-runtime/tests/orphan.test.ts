import { expect, test } from "bun:test";
import { join } from "node:path";

test("the host exits when its input pipe closes (the app was killed, #148)", async () => {
  const host = Bun.spawn([process.execPath, join(import.meta.dir, "..", "src", "host.ts")], {
    stdin: "pipe",
    stdout: "pipe",
    stderr: "ignore",
  });
  // a running object with a timer must not keep the process alive
  const source = `export const refreshMs = 50;\nexport function onCreate() { return []; }`;
  host.stdin.write(JSON.stringify({ type: "run_script", scriptId: "1", classKey: "c", source, args: {} }) + "\n");
  await host.stdin.flush();
  await Bun.sleep(300);
  host.stdin.end();
  const code = await Promise.race([host.exited, Bun.sleep(3000).then(() => "still running")]);
  host.kill();
  expect(code).toBe(0);
});
