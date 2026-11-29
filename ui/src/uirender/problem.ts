import type { ScriptErrorState } from "@/types";

/** A script error placed in its source. */
export interface ScriptProblem {
  line: number;
  column: number;
  message: string;
}

/** The place of an error, when the script host located it (`at line:column`). */
export function problemOf(error: ScriptErrorState | null | undefined): ScriptProblem | null {
  const at = /^at (\d+):(\d+)$/.exec(error?.detail ?? "");
  // the message's first line; the rest is a stack through the host's files
  return at ? { line: Number(at[1]), column: Number(at[2]), message: error!.message.split("\n")[0]! } : null;
}
