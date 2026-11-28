/**
 * FireCanvas app shell (M5): toolbar (registry-dispatched), resizable
 * canvas/inspector split (D-015; sizes persisted via autoSaveId), snapshot
 * state synced over Tauri events. Tool state + snap toggle live here — the
 * select tool is the default (DESIGN.md §4 interaction contract).
 *
 * All key handling goes through the single keybinding table
 * (`ui/src/keybindings.ts`, 5.11) — no bespoke hot-path handlers.
 *
 * M6.12/M14 additions (proto-ui wave-3 lane):
 * - **script frames**: the `script-frames` Tauri event (and the snapshot's
 *   `script_frames`) carry per-scripted-entity drawables/UI trees/errors;
 *   live event payloads are merged into the snapshot state here so the
 *   canvas and inspector repaint without a full re-fetch;
 * - **prototype registry** (`usePrototypes`): shared by the canvas (hotspot
 *   handles), the inspector (browser tab + properties) and the toolbar;
 * - **dialogs**: component template gallery (6.8) + prototype editor (14.5);
 * - **M16 (16.4)**: insert-placement mode (browser double-click → Insert tool
 *   + canvas wireframe preview) and the edit-context chrome (breadcrumb +
 *   Close Object), driven by local state until `document.editContext` /
 *   `prototype.edit.exit` land backend-side (graceful unavailability).
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { CanvasView } from "@/canvas/CanvasView";
import { CommandPanelDialog, listenForCommandPanel } from "@/components/CommandPanelDialog";
import { DEFAULT_TOOL, type Tool, Toolbar } from "@/components/Toolbar";
import { EditContextBar } from "@/components/EditContextBar";
import { Inspector } from "@/components/Inspector";
import { PrototypeEditorDialog } from "@/components/PrototypeEditorDialog";
import { TemplateGalleryDialog } from "@/components/TemplateGalleryDialog";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { TooltipProvider } from "@/components/ui/tooltip";
import { fetchSnapshot, onDocumentChanged, onScriptFrames, runCommand } from "@/ipc";
import {
  createFromSelection,
  enterEditContext as enterEditContextApi,
  exitEditContext,
  usePrototypes,
} from "@/prototypes/api";
import { handleKeybinding } from "@/keybindings";
import type { PrototypeSummary, ScriptFrameState, Snapshot } from "@/types";
import { applyTheme, loadTheme, saveTheme, type AppTheme } from "@/theme";

/** localStorage id the resizable layout persists under. */
const LAYOUT_ID = "firecanvas-main-layout";
/** localStorage key of the snap-to-grid toggle (25-unit grid, default on). */
const SNAP_KEY = "firecanvas-snap";

/** Viewport fallback before CanvasView reports its real size. */
const DEFAULT_VIEWPORT = { width: 1280, height: 800 };

function loadSnap(): boolean {
  return localStorage.getItem(SNAP_KEY) !== "off";
}

/** Merge a live `script-frames` payload into the snapshot's frame list. */
function mergeFrame(frames: ScriptFrameState[], next: ScriptFrameState): ScriptFrameState[] {
  const i = frames.findIndex((f) => f.script_id === next.script_id);
  if (i === -1) {
    // keep the snapshot's ordering contract: by entity id
    return [...frames, next].sort((a, b) =>
      (a.entity_id ?? Number.MAX_SAFE_INTEGER) - (b.entity_id ?? Number.MAX_SAFE_INTEGER) ||
      a.script_id.localeCompare(b.script_id),
    );
  }
  const out = frames.slice();
  out[i] = next;
  return out;
}

export function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [galleryOpen, setGalleryOpen] = useState(false);
  const [editorProtoId, setEditorProtoId] = useState<number | null>(null);
  const [tool, setTool] = useState<Tool>(DEFAULT_TOOL);
  const [theme, setTheme] = useState<AppTheme>(loadTheme);
  const [snap, setSnap] = useState<boolean>(loadSnap);
  const [viewport, setViewport] = useState(DEFAULT_VIEWPORT);

  // ---- M16 (16.4): insert-placement mode — the prototype the Insert tool
  // places (chosen by double-clicking a row in the Prototypes browser).
  const [insertProtoId, setInsertProtoId] = useState<number | null>(null);

  // ---- M16 (16.4): edit context (in-place definition editing).
  // `document.editContext` arrives with the m16-core/m16-backend lanes; until
  // then the chrome is driven by this LOCAL state. When the backend starts
  // reporting it, the backend value wins (and a backend null clears us).
  const [editContextId, setEditContextId] = useState<number | null>(null);
  const [editExitBusy, setEditExitBusy] = useState(false);
  const backendEditCtxSeen = useRef(false);
  const backendEditCtx = snapshot?.document.editContext ?? null;
  useEffect(() => {
    if (backendEditCtx != null) {
      backendEditCtxSeen.current = true;
      setEditContextId(backendEditCtx);
    } else if (backendEditCtxSeen.current) {
      setEditContextId(null);
    }
  }, [backendEditCtx]);

  // ---- M16 (16.5): the instance half of the §5.4 SelectionTarget selection.
  // The snapshot's `selection: number[]` keeps addressing ENTITIES (backend
  // wire); instance selection is UI state until the backend round-trips
  // target lists — the canvas + inspector treat the two together.
  const [selectedInstances, setSelectedInstances] = useState<number[]>([]);

  // prototype registry — one shared hook (browser tab, canvas hotspots,
  // toolbar button). Re-sync key: document shape (NOT snapshot identity —
  // live `script-frames` merges create new snapshot objects at high
  // frequency and must not trigger prototype.list round-trips).
  const protoSyncKey = `${snapshot?.path ?? ""}#${snapshot?.document.next_id ?? 0}#${snapshot?.document.entities.length ?? 0}`;
  const protoState = usePrototypes(protoSyncKey);
  const prototypes = useMemo(
    () => (protoState.prototypes.length > 0 ? protoState.prototypes : snapshot?.document.prototypes ?? []),
    [protoState.prototypes, snapshot?.document.prototypes],
  );
  const protoApi = useMemo(() => ({ ...protoState, prototypes }), [protoState, prototypes]);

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

  // live script frames (M6.12): merge each `script-frames` payload into the
  // snapshot state so drawables/UI/errors repaint immediately.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void onScriptFrames((frame) => {
      setSnapshot((s) => (s ? { ...s, script_frames: mergeFrame(s.script_frames ?? [], frame) } : s));
    }).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, []);

  // ---- M16 (16.4): Close Object — `prototype.edit.exit` through the
  // registry, graceful unavailability: until the m16-backend lane registers
  // the command, the LOCAL edit-context state is still cleared so the chrome
  // can never wedge the UI.
  const closeEditContext = useCallback(() => {
    setEditExitBusy(true);
    void exitEditContext()
      .catch((err) => console.error("prototype.edit.exit failed (edit-context lane pending):", err))
      .finally(() => {
        setEditExitBusy(false);
        setEditContextId(null);
        setSelectedInstances([]);
        reload();
      });
  }, [reload]);

  // ---- M16 (16.5): double-click an instance → enter in-place editing of
  // its prototype. Optimistic local state (chrome reacts immediately); the
  // backend snapshot wins once it reports `document.editContext`. Graceful
  // unavailability: the failed command is logged, the local context stays —
  // Esc / Close Object always clears it.
  const enterEditContext = useCallback(
    (prototypeId: number) => {
      setEditContextId(prototypeId);
      setSelectedInstances([]);
      void enterEditContextApi(prototypeId)
        .then(reload)
        .catch((err) => console.error("prototype.edit.enter failed (m16-backend lane pending):", err));
    },
    [reload],
  );

  // ---- the ONE key handler: dispatch over the keybinding table (5.11)
  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      const el = ev.target as HTMLElement | null;
      const inTextField =
        !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);
      handleKeybinding(ev, {
        selection: (snapshot?.document.entities ?? []).filter((e) => snapshot?.selection.includes(e.id)),
        instanceSelection: selectedInstances,
        setTool,
        runCommand,
        onChanged: reload,
        openCommandPanel: () => setPaletteOpen(true),
        inTextField,
        // M16 Escape semantics (§5.4): Esc cancels the active tool (the
        // table's `tool.escape` → select); with Select ALREADY active, Esc
        // leaves the edit context (Close Object path).
        currentTool: tool,
        onEscapeWhenSelect: () => {
          if (editContextId == null) return false;
          closeEditContext();
          return true;
        },
      });
    };
    window.addEventListener("keydown", onKeyDown);
    const stopListening = listenForCommandPanel(() => setPaletteOpen(true));
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      stopListening();
    };
  }, [snapshot, reload, tool, editContextId, closeEditContext, selectedInstances]);

  // ---- world point at the viewport center (placement for created entities)
  const placement = useMemo(() => {
    const cam = snapshot?.document.camera ?? { pan_x: 0, pan_y: 0, zoom: 1 };
    const zoom = cam.zoom > 0 ? cam.zoom : 1;
    return {
      x: viewport.width / 2 / zoom - cam.pan_x,
      y: viewport.height / 2 / zoom - cam.pan_y,
    };
  }, [snapshot?.document.camera, viewport]);

  // ---- 14.8: prototype from selection (toolbar button)
  const prototypeFromSelection = useCallback(() => {
    void createFromSelection()
      .then(() => {
        protoState.refresh();
        reload();
      })
      .catch((err) => console.error("prototype.create_from_selection failed (proto-core lane?):", err));
  }, [protoState, reload]);

  // prototype currently open in the editor (kept across list refreshes)
  const editorPrototype = useMemo(
    () => prototypes.find((p) => p.id === editorProtoId) ?? null,
    [prototypes, editorProtoId],
  );

  // ---- M16 (16.4) derived state
  const insertPrototype = useMemo(
    () => prototypes.find((p) => p.id === insertProtoId) ?? null,
    [prototypes, insertProtoId],
  );
  const editContextPrototype = useMemo(
    () => (editContextId != null ? prototypes.find((p) => p.id === editContextId) ?? null : null),
    [prototypes, editContextId],
  );
  const startInsertPlacement = useCallback((p: PrototypeSummary) => {
    setInsertProtoId(p.id);
    setTool("insert");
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
          snap={snap}
          onSnapToggle={toggleSnap}
          onOpenTemplateGallery={() => setGalleryOpen(true)}
          onPrototypeFromSelection={prototypeFromSelection}
        />
        {editContextPrototype && (
          <EditContextBar
            path={["Root", editContextPrototype.name]}
            onClose={closeEditContext}
            busy={editExitBusy}
          />
        )}
        <div className="min-h-0 flex-1">
          <ResizablePanelGroup direction="horizontal" autoSaveId={LAYOUT_ID}>
            <ResizablePanel defaultSize={76} minSize={30}>
              <CanvasView
                snapshot={snapshot}
                tool={tool}
                snap={snap}
                prototypes={prototypes}
                insertPrototype={insertPrototype}
                selectedInstances={selectedInstances}
                onInstanceSelectionChange={setSelectedInstances}
                editContextId={editContextId}
                onEnterEditContext={enterEditContext}
                onCommandRun={reload}
                onViewportChange={setViewport}
              />
            </ResizablePanel>
            <ResizableHandle withHandle />
            <ResizablePanel defaultSize={24} minSize={14} maxSize={45}>
              <Inspector
                snapshot={snapshot}
                prototypes={protoApi}
                placement={placement}
                onEditPrototype={(p) => setEditorProtoId(p.id)}
                onInsertPlacement={startInsertPlacement}
                onCommandRun={reload}
                selectedInstances={selectedInstances}
                instances={snapshot?.document.instances}
                editContextId={editContextId}
                onEnterEditContext={enterEditContext}
                onInstanceSelectionChange={setSelectedInstances}
              />
            </ResizablePanel>
          </ResizablePanelGroup>
        </div>
        <StatusBar snapshot={snapshot} prototypes={prototypes.length} />
        <CommandPanelDialog
          openState={paletteOpen}
          onOpenChange={setPaletteOpen}
          onCommandRun={reload}
        />
        <TemplateGalleryDialog
          open={galleryOpen}
          onOpenChange={setGalleryOpen}
          placement={placement}
          onCommandRun={reload}
        />
        <PrototypeEditorDialog
          open={editorProtoId !== null}
          onOpenChange={(open) => {
            if (!open) setEditorProtoId(null);
          }}
          prototype={editorPrototype}
          onSaved={() => {
            protoState.refresh();
            reload();
          }}
        />
      </div>
    </TooltipProvider>
  );
}

function StatusBar({ snapshot, prototypes }: { snapshot: Snapshot | null; prototypes: number }) {
  return (
    <div className="flex h-7 items-center gap-4 border-t bg-background px-3 font-mono text-[11px] text-muted-foreground">
      <span className="font-semibold text-foreground">FireCanvas</span>
      <span>{snapshot?.path ?? "untitled"}</span>
      <span className="ml-auto">
        {snapshot?.document.entities.length ?? 0} entities ·{" "}
        {snapshot?.selection.length ?? 0} selected · {prototypes} prototypes
      </span>
    </div>
  );
}
