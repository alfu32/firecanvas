/**
 * FireCanvas app shell (M5): toolbar (registry-dispatched), resizable
 * canvas/inspector split (D-015; sizes persisted via autoSaveId), snapshot
 * state synced over Tauri events. Tool state lives here — the select tool is
 * the default (DESIGN.md §4 interaction contract).
 */

import { useCallback, useEffect, useState } from "react";

import { CanvasView } from "@/canvas/CanvasView";
import { CommandPanelDialog, listenForCommandPanel } from "@/components/CommandPanelDialog";
import { DEFAULT_TOOL, type Tool, Toolbar } from "@/components/Toolbar";
import { Inspector } from "@/components/Inspector";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { TooltipProvider } from "@/components/ui/tooltip";
import { fetchSnapshot, onDocumentChanged } from "@/ipc";
import type { Snapshot } from "@/types";
import { applyTheme, loadTheme, saveTheme, type AppTheme } from "@/theme";

/** localStorage id the resizable layout persists under. */
const LAYOUT_ID = "firecanvas-main-layout";

export function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [tool, setTool] = useState<Tool>(DEFAULT_TOOL);
  const [theme, setTheme] = useState<AppTheme>(loadTheme);

  // app theme (dark/light/system); the CANVAS is always white (CanvasView)
  useEffect(() => {
    saveTheme(theme);
    return applyTheme(theme);
  }, [theme]);

  const reload = useCallback(() => {
    void fetchSnapshot()
      .then(setSnapshot)
      .catch((err) => console.error("document_get failed:", err));
  }, []);

  // initial load + keep in sync with backend mutations
  useEffect(() => {
    reload();
    let unlisten: (() => void) | undefined;
    void onDocumentChanged(reload).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, [reload]);

  // ⌘/Ctrl+Shift+P opens the command panel; Escape returns to the select tool
  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if ((ev.metaKey || ev.ctrlKey) && ev.shiftKey && ev.key.toLowerCase() === "p") {
        ev.preventDefault();
        setPaletteOpen(true);
      } else if (ev.key === "Escape") {
        setTool(DEFAULT_TOOL);
      }
    };
    window.addEventListener("keydown", onKey);
    const stopListening = listenForCommandPanel(() => setPaletteOpen(true));
    return () => {
      window.removeEventListener("keydown", onKey);
      stopListening();
    };
  }, []);

  return (
    <TooltipProvider delayDuration={200}>
      <div className="flex h-screen flex-col">
        <Toolbar
          snapshot={snapshot}
          tool={tool}
          onToolChange={setTool}
          onCommandRun={reload}
          theme={theme}
          onThemeChange={setTheme}
        />
        <div className="min-h-0 flex-1">
          <ResizablePanelGroup direction="horizontal" autoSaveId={LAYOUT_ID}>
            <ResizablePanel defaultSize={76} minSize={30}>
              <CanvasView snapshot={snapshot} tool={tool} onCommandRun={reload} />
            </ResizablePanel>
            <ResizableHandle withHandle />
            <ResizablePanel defaultSize={24} minSize={14} maxSize={45}>
              <Inspector snapshot={snapshot} onCommandRun={reload} />
            </ResizablePanel>
          </ResizablePanelGroup>
        </div>
        <StatusBar snapshot={snapshot} />
        <CommandPanelDialog
          openState={paletteOpen}
          onOpenChange={setPaletteOpen}
          onCommandRun={reload}
        />
      </div>
    </TooltipProvider>
  );
}

function StatusBar({ snapshot }: { snapshot: Snapshot | null }) {
  return (
    <div className="flex h-7 items-center gap-4 border-t bg-background px-3 font-mono text-[11px] text-muted-foreground">
      <span className="font-semibold text-foreground">FireCanvas</span>
      <span>{snapshot?.path ?? "untitled"}</span>
      <span className="ml-auto">
        {snapshot?.document.entities.length ?? 0} entities ·{" "}
        {snapshot?.selection.length ?? 0} selected
      </span>
    </div>
  );
}
