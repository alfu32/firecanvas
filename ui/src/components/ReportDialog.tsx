/**
 * Print or export a report (D-050): the selected elements from top to bottom,
 * or the whole drawing branch by branch.
 */

import { save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { runCommand } from "@/ipc";
import { buildReport, printReport, type Format, type ReportSource } from "@/report/render";

const FORMATS: Array<[Format, string]> = [
  ["pdf", "PDF"],
  ["png", "PNG picture"],
  ["md", "Markdown"],
];

const base64 = (bytes: Uint8Array) => {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
};

export function ReportDialog({
  open,
  onOpenChange,
  source,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Read when a button is pressed. */
  source: () => ReportSource | null;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const count = open ? (source()?.selected.length ?? 0) : 0;

  const run = async (work: (from: ReportSource) => Promise<boolean>) => {
    const from = source();
    if (!from) return;
    setBusy(true);
    setError("");
    try {
      // a moment for the button to show it is busy
      await new Promise((r) => setTimeout(r, 30));
      if (await work(from)) onOpenChange(false);
    } catch (e) {
      setError(String((e as Error).message ?? e));
    } finally {
      setBusy(false);
    }
  };

  const exportAs = (format: Format) =>
    run(async (from) => {
      const path = await saveFileDialog({
        filters: [{ name: format.toUpperCase(), extensions: [format] }],
        defaultPath: `${from.title}-report.${format}`,
      });
      if (!path) return false;
      await runCommand("report.export", { path, b64: base64(buildReport(from, format).data) });
      return true;
    });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Report</DialogTitle>
          <DialogDescription>
            {count
              ? `The ${count} selected element${count === 1 ? "" : "s"}, from top to bottom.`
              : "The whole drawing, following each branch of the links to its end, indented. Select elements to report only those."}
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-wrap gap-2">
          {FORMATS.map(([format, label], i) => (
            <Button key={format} size="sm" variant={i === 0 ? "default" : "outline"} disabled={busy} onClick={() => void exportAs(format)}>
              Save {label}…
            </Button>
          ))}
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() =>
              void run(async (from) => {
                await printReport(from);
                return true;
              })
            }
          >
            Print…
          </Button>
        </div>
        {busy && <p className="text-xs text-muted-foreground">Preparing…</p>}
        {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
      </DialogContent>
    </Dialog>
  );
}
