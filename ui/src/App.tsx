/**
 * FireCanvas app shell (M5): toolbar (registry-dispatched), resizable
 * canvas/inspector split (D-015; sizes persisted via autoSaveId), snapshot
 * state synced over Tauri events. Tool state + snap toggle live here — the
 * select tool is the default (DESIGN.md §4 interaction contract).
 *
 * All key handling goes through the single keybinding table
 * (`ui/src/keybindings.ts`, 5.11) — no bespoke hot-path handlers.
 */

import { useCallback, useEffect, useState } from "react";

import { CanvasView } from "@/canvas/CanvasView";
import { CommandPanelDialog, listenForCommandPanel } from "@/components/CommandPanelDialog";
import { DEFAULT_TOOL, type Tool, Toolbar } from "@/components/Toolbar";
import { Inspector } from "@/components/Inspector";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { TooltipProvider } from "@/components/ui/tooltip";
import { fetchSnapshot, onDocumentChanged, runCommand } from "@/ipc";
import { handleKeybinding } from "@/keybindings";
import type { Snapshot } from "@/types";
import { applyTheme, loadTheme, saveTheme, type AppTheme } from "@/theme";

/** localStorage id the resizable layout persists under. */
const LAYOUT_ID = "firecanvas-main-layout";
/** localStorage key of the snap-to-grid toggle (25-unit grid, default on). */
const SNAP_KEY = "firecanvas-snap";

function loadSnap(): boolean {
  return localStorage.getItem(SNAP_KEY) !== "off";
}

export function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [tool, setTool] = useState<Tool>(DEFAULT_TOOL);
  const [theme, setTheme] = useState<AppTheme>(loadTheme);
  const [snap, setSnap] = useState<boolean>(loadSnap);

  // app theme (dark/light/system); the CANVAS is always white (CanvasView)
  useEffect(() => {
    saveTheme(theme);
    return applyTheme(theme);
  }, [theme]);

  // snap toggle persistence (5.8: default on, 25-unit grid)
  const toggleSnap = useCallback(() => {
    setSnap((s) => {
      const next = !s;
      localStorage.setItem(SNAP_KEY, next ? "on" : "off");
      return next;
    });
  }, []);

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

  // ---- the ONE key handler: dispatch over the keybinding table (5.11)
  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      const el = ev.target as HTMLElement | null;
      const inTextField =
        !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);
      handleKeybinding(ev, {
        selection: (snapshot?.document.entities ?? []).filter((e) => snapshot?.selection.includes(e.id)),
        setTool,
        runCommand,
        onChanged: reload,
        openCommandPanel: () => setPaletteOpen(true),
        inTextField,
      });
    };
    window.addEventListener("keydown", onKeyDown);
    const stopListening = listenForCommandPanel(() => setPaletteOpen(true));
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      stopListening();
    };
  }, [snapshot, reload]);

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
          snap={snap}
          onSnapToggle={toggleSnap}
        />
        <div className="min-h-0 flex-1">
          <ResizablePanelGroup direction="horizontal" autoSaveId={LAYOUT_ID}>
            <ResizablePanel defaultSize={76} minSize={30}>
              <CanvasView snapshot={snapshot} tool={tool} snap={snap} onCommandRun={reload} />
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
