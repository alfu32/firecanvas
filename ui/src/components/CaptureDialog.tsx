/**
 * The window picker (D-048): the open windows with a small picture and title;
 * the chosen one is put on the canvas. Under Wayland the system dialog takes
 * the picture.
 */

import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";

interface WindowInfo {
  id: number;
  title: string;
  app: string;
  width: number;
  height: number;
}

interface Windows {
  windows: WindowInfo[];
  system: boolean;
  note: string;
}

export interface Picture {
  name: string;
  b64: string;
  width: number;
  height: number;
}

function Thumbnail({ id, round }: { id: number; round: number }) {
  const [source, setSource] = useState("");
  const [failed, setFailed] = useState("");
  useEffect(() => {
    let live = true;
    setFailed("");
    invoke<Picture>("capture_thumbnail", { id })
      .then((p) => live && setSource(`data:image/png;base64,${p.b64}`))
      .catch((e) => live && setFailed(String(e)));
    return () => {
      live = false;
    };
  }, [id, round]);
  return (
    <div className="flex h-24 items-center justify-center overflow-hidden rounded bg-muted" title={failed}>
      {source ? <img src={source} alt="" className="max-h-full max-w-full" /> : <span className="text-[10px] text-muted-foreground">{failed ? "no preview" : "…"}</span>}
    </div>
  );
}

export function CaptureDialog({
  open,
  onOpenChange,
  onPicture,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onPicture: (picture: Picture) => Promise<unknown>;
}) {
  const [found, setFound] = useState<Windows | null>(null);
  const [grid, setGrid] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [round, setRound] = useState(0);

  const reload = useCallback(() => {
    setRound((r) => r + 1);
    void invoke<Windows>("capture_windows")
      .then(setFound)
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    if (!open) return;
    setError("");
    setFound(null);
    reload();
  }, [open, reload]);

  const take = (command: string, args?: Record<string, unknown>) => {
    setBusy(true);
    setError("");
    invoke<Picture>(command, args)
      .then(onPicture)
      .then(() => onOpenChange(false))
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-3xl grid-cols-[minmax(0,1fr)] sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle>Screenshot of a window</DialogTitle>
          <DialogDescription>
            Pick a window to put its picture on the canvas. The picture is saved with the document.
          </DialogDescription>
        </DialogHeader>
        <div className="flex items-center gap-2">
          <Button size="sm" variant={grid ? "default" : "outline"} onClick={() => setGrid(true)}>Grid</Button>
          <Button size="sm" variant={grid ? "outline" : "default"} onClick={() => setGrid(false)}>List</Button>
          <Button size="sm" variant="ghost" onClick={reload}>Refresh</Button>
          <span className="flex-1" />
          {found?.system && (
            <Button size="sm" variant="outline" disabled={busy} onClick={() => take("capture_system")}>
              Use the system dialog…
            </Button>
          )}
        </div>
        {found?.note && <p className="text-xs text-muted-foreground">{found.note}</p>}
        <div className={grid ? "grid max-h-[50vh] grid-cols-3 gap-2 overflow-auto" : "flex max-h-[50vh] flex-col gap-1 overflow-auto"}>
          {found?.windows.map((w) => (
            <button
              key={w.id}
              type="button"
              disabled={busy}
              onClick={() => take("capture_window", { id: w.id })}
              className="min-w-0 rounded-md border p-2 text-left text-xs hover:bg-muted disabled:opacity-60"
            >
              {grid && <Thumbnail id={w.id} round={round} />}
              <div className="mt-1 truncate font-medium" title={w.title}>{w.title}</div>
              <div className="truncate text-muted-foreground">
                {w.app} · {w.width} × {w.height}
              </div>
            </button>
          ))}
        </div>
        {!found && !error && <p className="text-xs text-muted-foreground">Looking for windows…</p>}
        {found && found.windows.length === 0 && <p className="text-xs text-muted-foreground">No window to list.</p>}
        {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
      </DialogContent>
    </Dialog>
  );
}
