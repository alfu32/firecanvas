/**
 * The title-bar run controls (#139): one Play and one Stop button whose
 * behaviour follows the selection and what is busy. Pure, so it is tested
 * without a window; the buttons only dispatch registry commands.
 */

export interface RunControlInput {
  /** Boxes that have a run action (a `run` button property). */
  runnable: ReadonlySet<string>;
  /** Boxes selected on the canvas. */
  selected: ReadonlySet<string>;
  /** Boxes with a call in flight. */
  busy: ReadonlySet<string>;
}

export interface RunControl {
  play: { command: "instance.run_selected" | "instance.run_all"; disabled: boolean; title: string };
  stop: { command: "instance.stop" | "instance.stop_all"; disabled: boolean; title: string };
}

const UNDO_NOTE = "Calls already finished and messages already sent cannot be undone.";

export function runControl({ runnable, selected, busy }: RunControlInput): RunControl {
  const selectedRunnable = [...selected].filter((id) => runnable.has(id)).length;
  const play =
    selectedRunnable > 0
      ? { command: "instance.run_selected" as const, disabled: false, title: `Run the ${selectedRunnable} selected object${selectedRunnable === 1 ? "" : "s"} that can run` }
      : runnable.size > 0
        ? { command: "instance.run_all" as const, disabled: false, title: `Run all ${runnable.size} object${runnable.size === 1 ? "" : "s"} that can run` }
        : { command: "instance.run_all" as const, disabled: true, title: "Nothing here can run: no object has a run action" };
  const selectedBusy = [...selected].some((id) => busy.has(id));
  const stop =
    busy.size === 0
      ? { command: "instance.stop_all" as const, disabled: true, title: "Nothing is running" }
      : selectedBusy
        ? { command: "instance.stop" as const, disabled: false, title: `Stop the selected objects' running calls. ${UNDO_NOTE}` }
        : { command: "instance.stop_all" as const, disabled: false, title: `Stop all running calls (${busy.size} object${busy.size === 1 ? "" : "s"}). ${UNDO_NOTE}` };
  return { play, stop };
}
