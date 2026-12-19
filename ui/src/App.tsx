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

import { ask } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { currentCamera, withCamera, type SentCamera } from "@/canvas/camera";
import { CanvasView, type ContextMenuRequest } from "@/canvas/CanvasView";
import { exportDocument, exportWebApp } from "@/canvas/exportImage";
import { CommandPanelDialog, listenForCommandPanel } from "@/components/CommandPanelDialog";
import { buildActionGroups, DEFAULT_TOOL, shapeIcon, type LibraryEntry, type SelectedInstance, type Tool } from "@/actions";
import { ContextMenu, type MenuItem } from "@/components/ContextMenu";
import { DataDialog } from "@/components/DataDialog";
import { PermissionBar } from "@/components/PermissionBar";
import { LibraryBar } from "@/components/LibraryBar";
import { LeftPanel } from "@/components/LeftPanel";
import { AiAccountsDialog } from "@/components/AiAccountsDialog";
import { ApiKeysDialog } from "@/components/ApiKeysDialog";
import { CaptureDialog } from "@/components/CaptureDialog";
import { ReportDialog } from "@/components/ReportDialog";
import { askedFor, asFile, buildReport } from "@/report/render";
import { reportSource } from "@/report/source";
import { HomeScreen } from "@/components/HomeScreen";
import { MailAccountsDialog } from "@/components/MailAccountsDialog";
import { runButtonOf } from "@/canvas/runButton";
import { runControl } from "@/canvas/runControl";
import { Ribbon, TitleBar } from "@/components/Ribbon";
import { WindowBar } from "@/components/WindowBar";
import { forget, loadRecent, remember } from "@/recent";
import { SAMPLES } from "@/samples";
import { EditContextBar } from "@/components/EditContextBar";
import { Inspector } from "@/components/Inspector";
import { PrototypeEditorDialog } from "@/components/PrototypeEditorDialog";
import { TemplateGalleryDialog } from "@/components/TemplateGalleryDialog";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { TooltipProvider } from "@/components/ui/tooltip";
import { answerReport, fetchSnapshot, onDocumentChanged, onPermissionsChanged, onReportRequest, onScriptFrames, onSlotValues, runCommand, undoGroup } from "@/ipc";
import {
  enterEditContext as enterEditContextApi,
  exitEditContext,
  instantiatePrototype,
  listPrototypes,
  prototypesFromSnapshot,
  usePrototypes,
} from "@/prototypes/api";
import { handleKeybinding } from "@/keybindings";
import type { Camera, PrototypeSummary, ScriptFrameState, SelectionTarget, Snapshot } from "@/types";
import { selectionTarget } from "@/types";
import { applyTheme, loadTheme, saveTheme, themeToggleMeta, type AppTheme } from "@/theme";

/** localStorage id the resizable layout persists under. */
const LAYOUT_ID = "firecanvas-workspace-layout";
/** localStorage key of the snap-to-grid toggle (25-unit grid, default on). */
const SNAP_KEY = "firecanvas-snap";
/** localStorage key of the left tool panel visibility. */
const PANEL_KEY = "firecanvas-left-panel";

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

const ICONS_KEY = "firecanvas-icons";

const confirmDiscard = () =>
  ask("The document has unsaved changes. Discard them?", {
    title: "Unsaved changes",
    kind: "warning",
    okLabel: "Discard changes",
    cancelLabel: "Cancel",
  });

export function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [galleryOpen, setGalleryOpen] = useState(false);
  const [dataOpen, setDataOpen] = useState(false);
  const [editorProtoId, setEditorProtoId] = useState<number | null>(null);
  const [tool, setTool] = useState<Tool>(DEFAULT_TOOL);
  const [theme, setTheme] = useState<AppTheme>(loadTheme);
  const [snap, setSnap] = useState<boolean>(loadSnap);
  const [viewport, setViewport] = useState(DEFAULT_VIEWPORT);

  // ---- M16 (16.4): insert-placement mode — the prototype the Insert tool
  // places (chosen by double-clicking a row in the Prototypes browser).
  const [insertProtoId, setInsertProtoId] = useState<number | null>(null);
  /** The prototype the construct tool builds by clicks. */
  const [constructProtoId, setConstructProtoId] = useState<number | null>(null);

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

  // The selection lives in the backend (entities and objects together); the
  // snapshot carries it, updated here at once so the canvas does not lag.
  const selectedInstances = useMemo(
    () => (snapshot?.selectionTargets ?? []).filter((t) => t.type === "instance").map((t) => t.id),
    [snapshot?.selectionTargets],
  );

  // Selected links live here; the backend selection holds objects only.
  const [pickedLinks, setPickedLinks] = useState<number[]>([]);
  const selectedLinks = useMemo(
    () => pickedLinks.filter((id) => snapshot?.document.links?.some((l) => l.id === id)),
    [pickedLinks, snapshot?.document.links],
  );

  // prototype registry — one shared hook (browser tab, canvas hotspots,
  // toolbar button). Re-sync key: document shape (NOT snapshot identity —
  // live `script-frames` merges create new snapshot objects at high
  // frequency and must not trigger prototype.list round-trips).
  const protoSyncKey = `${snapshot?.path ?? ""}#${snapshot?.document.next_id ?? 0}#${snapshot?.document.entities.length ?? 0}`;
  const protoState = usePrototypes(protoSyncKey);
  const prototypes = useMemo(
    () => (protoState.prototypes.length > 0 ? protoState.prototypes : prototypesFromSnapshot(snapshot?.document)),
    [protoState.prototypes, snapshot?.document.prototypes],
  );
  const prototypesRef = useRef(prototypes);
  prototypesRef.current = prototypes;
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

  // A `script-frames` event can overtake a snapshot fetch that is already in
  // flight: each fetch collects the frames that arrive meanwhile and re-applies
  // them, and a response older than one already shown is dropped.
  const inFlight = useRef(new Set<Map<string, ScriptFrameState>>());
  const fetchSeq = useRef(0);
  const shownSeq = useRef(0);
  const sentCamera = useRef<SentCamera | null>(null);
  const cameraSent = useCallback((camera: Camera) => {
    sentCamera.current = { camera, fetchSeq: fetchSeq.current };
    setSnapshot((s) => (s ? withCamera(s, camera) : s));
  }, []);
  const reload = useCallback(() => {
    const seq = ++fetchSeq.current;
    const live = new Map<string, ScriptFrameState>();
    inFlight.current.add(live);
    void fetchSnapshot()
      .then((next) => {
        if (seq < shownSeq.current) return;
        shownSeq.current = seq;
        const frames = [...live.values()].reduce(mergeFrame, next.script_frames ?? []);
        setSnapshot({ ...currentCamera(next, seq, sentCamera.current), script_frames: frames });
      })
      .catch((err) => console.error("document_get failed:", err))
      .finally(() => inFlight.current.delete(live));
  }, []);

  // initial load + keep in sync with backend mutations (prototypes included:
  // a script's declarations change them)
  const refreshPrototypes = protoState.refresh;
  useEffect(() => {
    reload();
    let unlisten: (() => void) | undefined;
    void onDocumentChanged(() => {
      reload();
      refreshPrototypes();
    }).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, [reload, refreshPrototypes]);

  // live script frames (M6.12): merge each `script-frames` payload into the
  // snapshot state so drawables/UI/errors repaint immediately.
  // a report object asks the window to draw (D-052)
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void onReportRequest(async ({ request, format, title, objects, asker }) => {
      try {
        const [now, found] = await Promise.all([fetchSnapshot(), listPrototypes()]);
        const source = askedFor(reportSource(now, found, []), objects, asker, title);
        await answerReport(request, asFile(source, buildReport(source, format)));
      } catch (e) {
        await answerReport(request, null, String((e as Error).message ?? e));
      }
    }).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void onScriptFrames((frame) => {
      for (const live of inFlight.current) live.set(frame.script_id, frame);
      setSnapshot((s) => (s ? { ...s, script_frames: mergeFrame(s.script_frames ?? [], frame) } : s));
    }).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void onPermissionsChanged(reload).then((u) => (unlisten = u));
    return () => unlisten?.();
  }, [reload]);

  // slot values changed (a script published an output): refresh them, at
  // most a few times a second
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let timer: ReturnType<typeof setTimeout> | null = null;
    void onSlotValues(() => {
      timer ??= setTimeout(() => {
        timer = null;
        reload();
      }, 150);
    }).then((u) => (unlisten = u));
    return () => {
      if (timer) clearTimeout(timer);
      unlisten?.();
    };
  }, [reload]);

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
      // an object drawn only by its script has nothing to edit in place: open
      // its editor instead of an empty definition
      const target = prototypesRef.current.find((p) => p.id === prototypeId);
      if (target && !target.drawing?.length && !target.children?.length) {
        setEditorProtoId(prototypeId);
        return;
      }
      setEditContextId(prototypeId);
      void runCommand("selection.set", { targets: [] });
      void enterEditContextApi(prototypeId)
        .then(reload)
        .catch((err) => console.error("prototype.edit.enter failed (m16-backend lane pending):", err));
    },
    [reload],
  );

  /** Late-bound: the duplicate action is declared with the shared actions. */
  const duplicateRef = useRef<(() => void) | null>(null);

  /** Late-bound like duplicate: Delete when links are selected. True if it acted. */
  const deleteLinksRef = useRef<(() => boolean) | null>(null);

  const [aiOpen, setAiOpen] = useState(false);
  const [mailOpen, setMailOpen] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const [captureOpen, setCaptureOpen] = useState(false);
  const [reportOpen, setReportOpen] = useState(false);
  // ---- Home screen (shown at start), recent files and icon style (#111)
  const [home, setHome] = useState(true);
  const [homeError, setHomeError] = useState<string | null>(null);
  const [recent, setRecent] = useState(loadRecent);
  const openedPath = snapshot?.path;
  useEffect(() => {
    if (openedPath) setRecent((list) => remember(list, openedPath));
  }, [openedPath]);
  const [colouredIcons, setColouredIcons] = useState(() => localStorage.getItem(ICONS_KEY) !== "mono");
  useEffect(() => {
    document.documentElement.dataset.icons = colouredIcons ? "colour" : "mono";
    localStorage.setItem(ICONS_KEY, colouredIcons ? "colour" : "mono");
  }, [colouredIcons]);

  // ---- the ONE key handler: dispatch over the keybinding table (5.11)
  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      // on Home the hidden drawing takes no keys; Escape returns to it
      if (home && !(ev.ctrlKey && ev.shiftKey)) {
        if (ev.key === "Escape" && !ev.defaultPrevented) setHome(false);
        return;
      }
      const el = ev.target as HTMLElement | null;
      const inTextField =
        !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);
      const deleting = (ev.key === "Delete" || ev.key === "Backspace") && !ev.ctrlKey && !ev.metaKey && !ev.altKey;
      if (deleting && !inTextField && deleteLinksRef.current?.()) {
        ev.preventDefault();
        return;
      }
      handleKeybinding(ev, {
        selection: (snapshot?.document.entities ?? []).filter((e) => snapshot?.selection.includes(e.id)),
        instanceSelection: selectedInstances,
        setTool,
        runCommand,
        onChanged: reload,
        openCommandPanel: () => setPaletteOpen(true),
        duplicate: () => duplicateRef.current?.(),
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
  }, [snapshot, reload, tool, editContextId, closeEditContext, selectedInstances, home]);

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
    void runCommand("prototype.create_from_selection", {})
      .then((out) => {
        // select the object that replaced the selection
        const id = (out as { instanceId: number }).instanceId;
        protoState.refresh();
        return runCommand("selection.set", { targets: [selectionTarget("instance", id)] }).then(reload);
      })
      .catch((err) => console.error("prototype.create_from_selection failed (proto-core lane?):", err));
  }, [protoState, reload]);

  // ---- built-in library + shared selection actions (ribbon / panel / menu)
  const [library, setLibrary] = useState<LibraryEntry[]>([]);
  useEffect(() => {
    void runCommand("prototype.library.list")
      .then((out) => setLibrary(out as LibraryEntry[]))
      .catch((err) => console.error("prototype.library.list failed:", err));
  }, []);

  const [leftPanel, setLeftPanel] = useState(() => localStorage.getItem(PANEL_KEY) !== "off");
  const toggleLeftPanel = useCallback(() => {
    setLeftPanel((open) => {
      localStorage.setItem(PANEL_KEY, open ? "off" : "on");
      return !open;
    });
  }, []);
  const [menu, setMenu] = useState<ContextMenuRequest | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);

  const refreshAll = useCallback(() => {
    protoState.refresh();
    reload();
  }, [protoState.refresh, reload]);

  const unsavedRef = useRef(false);
  unsavedRef.current = snapshot?.unsaved ?? false;
  const dispatch = useCallback(
    (commandId: string, args?: unknown) => {
      const replaces = commandId === "document.new" || commandId === "document.open";
      setHomeError(null);
      const run = () =>
        runCommand(commandId, args)
        .then(() => {
          // a different document: the UI's edit context is stale
          if (commandId === "document.new" || commandId === "document.open") setEditContextId(null);
          refreshAll();
          // a new or opened document is what one wants to see
          if (replaces) setHome(false);
        });
      const done = (replaces && unsavedRef.current ? confirmDiscard() : Promise.resolve(true))
        .then(async (go) => {
          if (go) await run();
          return go;
        })
        .catch((err) => {
          console.error(`command ${commandId} failed:`, err);
          setHomeError(String(err));
          return false;
        });
      return done;
    },
    [refreshAll],
  );

  /** Replace the selection. */
  const select = useCallback(
    (targets: SelectionTarget[], links: number[] = []) => {
      setPickedLinks(links);
      setSnapshot((s) =>
        s
          ? {
              ...s,
              selectionTargets: targets,
              selection: targets.filter((t) => t.type === "entity").map((t) => t.id),
            }
          : s,
      );
      void runCommand("selection.set", { targets })
        .then(reload)
        .catch((err) => console.error("selection.set failed:", err));
    },
    [reload],
  );

  const selectionTargets = useMemo(() => snapshot?.selectionTargets ?? [], [snapshot?.selectionTargets]);

  const duplicate = useCallback(
    (targets: SelectionTarget[]) => {
      if (targets.length === 0) return;
      setPickedLinks([]);
      void runCommand("selection.duplicate", { targets })
        .then(refreshAll) // the copies become the selection
        .catch((err) => console.error("selection.duplicate failed:", err));
    },
    [refreshAll],
  );

  duplicateRef.current = () => duplicate(selectionTargets);

  const deleteTargets = useCallback(
    (targets: SelectionTarget[], links: number[] = []) => {
      setPickedLinks([]);
      // one undo step; links first, since deleting an object removes its own
      void undoGroup(async () => {
        await Promise.allSettled(links.map((linkId) => runCommand("link.delete", { linkId })));
        await Promise.allSettled(
          targets.map((t) =>
            t.type === "entity"
              ? runCommand("entity.delete", { id: t.id })
              : runCommand("instance.delete", { instanceId: t.id }),
          ),
        );
      }).then(refreshAll);
    },
    [refreshAll],
  );

  deleteLinksRef.current = () => {
    if (selectedLinks.length === 0) return false;
    deleteTargets(selectionTargets, selectedLinks);
    return true;
  };

  /** Create / copy a prototype, place it (so it is visible) and open its editor. */
  const openEditor = useCallback(
    (commandId: string, args: unknown) => {
      void undoGroup(async () => {
        const { prototypeId } = (await runCommand(commandId, args)) as { prototypeId: number };
        const placed = snapshot?.document.instances?.some((n) => n.prototype === prototypeId);
        if (!placed) await instantiatePrototype(prototypeId, placement.x - 70, placement.y - 45);
        return prototypeId;
      })
        .then((prototypeId) => {
          refreshAll();
          setEditorProtoId(prototypeId);
        })
        .catch((err) => console.error(`${commandId} failed:`, err));
    },
    [refreshAll, snapshot?.document.instances, placement],
  );
  const newPrototype = useCallback(
    () => openEditor("prototype.create", { name: `Prototype ${prototypes.length + 1}` }),
    [openEditor, prototypes.length],
  );
  const editBuiltin = useCallback((key: string) => openEditor("prototype.library.import", { key }), [openEditor]);

  /**
   * Copy a built-in into the document, then either place it at `at` (context
   * menu) or let the user construct it by clicking on the canvas.
   */
  const insertBuiltin = useCallback(
    (key: string, at?: { x: number; y: number }) => {
      void (async () => {
        const { prototypeId } = (await runCommand("prototype.library.import", { key })) as { prototypeId: number };
        await runCommand("selection.set", { targets: [] });
        if (at) {
          const id = await instantiatePrototype(prototypeId, at.x, at.y);
          if (id != null) await runCommand("selection.set", { targets: [selectionTarget("instance", id)] });
          setTool("select");
        } else {
          setConstructProtoId(prototypeId);
          setTool("construct");
        }
        refreshAll();
      })().catch((err) => console.error("insert built-in failed:", err));
    },
    [refreshAll],
  );

  const describeInstance = useCallback(
    (node: { id: number; prototype: number }) => {
      const proto = prototypes.find((p) => p.id === node.prototype);
      const explodable = (proto?.drawing?.length ?? 0) > 0 || (proto?.children?.length ?? 0) > 0;
      return { id: node.id, prototype: node.prototype, explodable };
    },
    [prototypes],
  );

  const singleInstance = useMemo(() => {
    if (selectedInstances.length !== 1) return null;
    const roots = [...(snapshot?.document.instances ?? []), ...prototypes.flatMap((p) => p.children ?? [])];
    const node = roots.find((n) => n.id === selectedInstances[0]);
    return node ? describeInstance(node) : null;
  }, [selectedInstances, snapshot?.document.instances, prototypes, describeInstance]);

  const constructPrototype = useMemo(
    () => prototypes.find((p) => p.id === constructProtoId) ?? null,
    [prototypes, constructProtoId],
  );

  const runControlState = useMemo(() => {
    const withRun = (ids: number[]) => ids.filter((id) => {
      const node = snapshot?.document.instances?.find((n) => n.id === id);
      return node && runButtonOf(prototypes.find((p) => p.id === node.prototype)?.properties);
    });
    const runnable = new Set(withRun((snapshot?.document.instances ?? []).map((n) => n.id)).map(String));
    const selected = new Set((snapshot?.selectionTargets ?? []).map((t) => String(t.id)));
    const busy = new Set((snapshot?.script_frames ?? []).filter((f) => (f.busy ?? 0) > 0).map((f) => f.script_id));
    return runControl({ runnable, selected, busy });
  }, [snapshot?.document.instances, snapshot?.selectionTargets, snapshot?.script_frames, prototypes]);

  const actionsFor = (targets: SelectionTarget[], instance: SelectedInstance | null) =>
    buildActionGroups({
      path: snapshot?.path ?? null,
      canUndo: snapshot?.can_undo ?? false,
      canRedo: snapshot?.can_redo ?? false,
      tool,
      setTool,
      targets,
      instance,
      allTargets: [
        ...(snapshot?.document.entities ?? []).map((e) => selectionTarget("entity", e.id)),
        ...(snapshot?.document.instances ?? []).map((n) => selectionTarget("instance", n.id)),
      ],
      dispatch,
      openAiAccounts: () => setAiOpen(true),
      openApiKeys: () => setKeysOpen(true),
      openCapture: () => setCaptureOpen(true),
      openReport: () => setReportOpen(true),
      openMailAccounts: () => setMailOpen(true),
      home,
      toggleHome: () => setHome((open) => !open),
      colouredIcons,
      toggleIconStyle: () => setColouredIcons((on) => !on),
      select,
      duplicate: () => duplicate(targets),
      linkCount: selectedLinks.length,
      deleteSelection: () => deleteTargets(targets, selectedLinks),
      newPrototype,
      prototypeFromSelection,
      editPrototypeInPlace: enterEditContext,
      editPrototypeScript: setEditorProtoId,
      library,
      insertBuiltin,
      constructing: tool === "construct" ? (constructPrototype?.name ?? null) : null,
      openComponents: () => setGalleryOpen(true),
      openCommands: () => setPaletteOpen(true),
      openData: () => setDataOpen(true),
      exportDocument: () => {
        if (!snapshot) return;
        void exportDocument(snapshot, prototypes).catch((err) => console.error("export failed:", err));
      },
      exportWebApp: () => {
        if (!snapshot) return;
        void exportWebApp(snapshot, prototypes).catch((err) => console.error("web app export failed:", err));
      },
      snap,
      toggleSnap,
      theme,
      nextTheme: () => setTheme(themeToggleMeta(theme).next),
      leftPanel,
      toggleLeftPanel,
      run: runControlState,
    });
  const groups = actionsFor(selectionTargets, singleInstance);

  /** Right-click menu for the picked targets (or the empty canvas). */
  const menuSections = (request: ContextMenuRequest): MenuItem[][] => {
    const { targets, world, linkId } = request;
    // a link among other selected things: act on the whole selection
    const many = selectedLinks.length + selectionTargets.length > 1;
    if (linkId != null && many && selectedLinks.includes(linkId)) {
      return [[
        {
          id: "selection.delete",
          label: "Delete selection",
          icon: "trash",
          title: "Delete everything selected (Del)",
          run: () => deleteTargets(selectionTargets, selectedLinks),
        },
      ]];
    }
    if (linkId != null) {
      return [[
        {
          id: "link.delete",
          label: "Remove link",
          icon: "unlink",
          title: "Disconnect this output from this input",
          run: () => dispatch("link.delete", { linkId }),
        },
      ]];
    }
    const only = targets.length === 1 && targets[0].type === "instance" ? targets[0].id : null;
    const node = only == null ? undefined : snapshot?.document.instances?.find((n) => n.id === only);
    const g = actionsFor(targets, node ? describeInstance(node) : null);
    const byId = (list: MenuItem[], ...ids: string[]) => list.filter((a) => ids.includes(a.id));
    if (targets.length === 0) {
      const insert: MenuItem = {
        id: "menu.insert",
        label: "Insert shape",
        icon: "shapes",
        title: "Insert a built-in object here",
        children: library.map((e) => ({
          id: `menu.${e.key}`,
          label: e.name,
          icon: shapeIcon(e.key),
          title: e.category,
          run: () => insertBuiltin(e.key, world),
        })),
        run: () => {},
      };
      return [
        [insert],
        g.draw.actions,
        [...byId(g.edit.actions, "selection.all"), ...byId(g.view.actions, "zoom.reset", "view.snap")],
      ];
    }
    return [
      byId(g.edit.actions, "selection.duplicate", "selection.delete"),
      byId(g.edit.actions, "selection.bring_to_front", "selection.send_to_back"),
      node
        ? byId(g.objects.actions, "prototype.edit.enter", "prototype.script", "prototype.explode")
        : byId(g.objects.actions, "prototype.create_from_selection"),
    ];
  };

  // prototype currently open in the editor (kept across list refreshes)
  const editorPrototype = useMemo(
    () => prototypes.find((p) => p.id === editorProtoId) ?? null,
    [prototypes, editorProtoId],
  );

  // latest script output of the first placement of the edited prototype
  const editorFrame = useMemo(() => {
    const node = snapshot?.document.instances?.find((n) => n.prototype === editorProtoId);
    return node && snapshot?.script_frames?.find((f) => f.entity_id == null && f.script_id === String(node.id));
  }, [snapshot, editorProtoId]);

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
    if (p.construction) {
      setConstructProtoId(p.id);
      setTool("construct");
    } else {
      setInsertProtoId(p.id);
      setTool("insert");
    }
  }, []);

  return (
    <TooltipProvider delayDuration={200}>
      <div className="flex h-screen flex-col">
        <WindowBar />
        <TitleBar groups={groups} home={home} title={`${snapshot?.path ?? "untitled"}${snapshot?.unsaved ? " •" : ""}`} />
        {home && (
          <HomeScreen
            documentName={snapshot?.path?.split(/[\\/]/).pop() ?? "untitled"}
            actions={groups.file.actions}
            recent={recent}
            samples={SAMPLES}
            error={homeError}
            onBack={() => setHome(false)}
            onOpenRecent={(path) =>
              void dispatch("document.open", { path }).then((opened) => {
                // a file that no longer opens leaves the list
                if (!opened) setRecent((list) => forget(list, path));
              })
            }
            onSample={(sample) =>
              void dispatch("document.new").then(async (go) => {
                if (!go) return;
                await sample.build();
                // an example as built is not unsaved work
                await runCommand("history.clear");
                refreshAll();
              })
            }
          />
        )}
        {/* the workspace stays mounted behind Home */}
        <div className={home ? "hidden" : "flex min-h-0 flex-1 flex-col"}>
        <Ribbon groups={groups} />
        <PermissionBar
          requests={snapshot?.permissions?.pending ?? []}
          onAnswer={(command, request) => dispatch(command, { grant: request.grant })}
        />
        <LibraryBar
          key={snapshot?.path ?? ""}
          library={snapshot?.library}
          onUpdate={(id) => dispatch("prototype.library.update", { id })}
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
            {leftPanel && (
              <>
                <ResizablePanel id="tools" order={1} defaultSize={15} minSize={10} maxSize={30}>
                  <LeftPanel groups={[groups.draw, groups.edit, groups.objects, groups.run, groups.data, ...groups.shapes, groups.view]} />
                </ResizablePanel>
                <ResizableHandle withHandle />
              </>
            )}
            <ResizablePanel id="canvas" order={2} defaultSize={61} minSize={30}>
              <CanvasView
                snapshot={snapshot}
                tool={tool}
                snap={snap}
                prototypes={prototypes}
                insertPrototype={insertPrototype}
                constructPrototype={constructPrototype}
                selectedInstances={selectedInstances}
                selectedLinks={selectedLinks}
                onSelect={select}
                editContextId={editContextId}
                onEnterEditContext={enterEditContext}
                onCommandRun={reload}
                onCameraSent={cameraSent}
                onViewportChange={setViewport}
                onContextMenu={setMenu}
              />
            </ResizablePanel>
            <ResizableHandle withHandle />
            <ResizablePanel id="inspector" order={3} defaultSize={24} minSize={14} maxSize={45}>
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
                onInstanceSelectionChange={(ids) => select(ids.map((id) => selectionTarget("instance", id)))}
                onNewPrototype={newPrototype}
                library={library}
                onInsertBuiltin={insertBuiltin}
                onEditBuiltin={editBuiltin}
              />
            </ResizablePanel>
          </ResizablePanelGroup>
        </div>
        <StatusBar snapshot={snapshot} selected={selectionTargets.length} prototypes={prototypes.length} />
        </div>
        {menu && <ContextMenu x={menu.x} y={menu.y} sections={menuSections(menu)} onClose={closeMenu} />}
        <CommandPanelDialog
          openState={paletteOpen}
          onOpenChange={setPaletteOpen}
          actions={Object.values(groups).flat()}
          onCommandRun={reload}
        />
        <DataDialog
          open={dataOpen}
          onOpenChange={setDataOpen}
          connections={snapshot?.document.connections ?? []}
          databases={snapshot?.databases ?? []}
          granted={snapshot?.permissions?.granted ?? []}
          onChanged={reload}
        />
        <TemplateGalleryDialog
          open={galleryOpen}
          onOpenChange={setGalleryOpen}
          placement={placement}
          onCommandRun={reload}
        />
        <AiAccountsDialog open={aiOpen} onOpenChange={setAiOpen} />
        <MailAccountsDialog open={mailOpen} onOpenChange={setMailOpen} />
        <ApiKeysDialog open={keysOpen} onOpenChange={setKeysOpen} />
        <ReportDialog
          open={reportOpen}
          onOpenChange={setReportOpen}
          source={() => (snapshot ? reportSource(snapshot, prototypes, selectionTargets) : null)}
        />
        <CaptureDialog
          open={captureOpen}
          onOpenChange={setCaptureOpen}
          onPicture={(picture) =>
            runCommand("capture.insert", { name: picture.name, b64: picture.b64, ...placement }).then(reload)
          }
        />
        <PrototypeEditorDialog
          open={editorProtoId !== null}
          onOpenChange={(open) => {
            if (!open) setEditorProtoId(null);
          }}
          prototype={editorPrototype}
          frame={editorFrame}
          onSaved={() => {
            protoState.refresh();
            reload();
          }}
        />
      </div>
    </TooltipProvider>
  );
}

function StatusBar({ snapshot, selected, prototypes }: { snapshot: Snapshot | null; selected: number; prototypes: number }) {
  return (
    <div className="flex h-7 items-center gap-4 border-t bg-background px-3 font-mono text-[11px] text-muted-foreground">
      <span className="font-semibold text-foreground">FireCanvas</span>
      <span>{snapshot?.path ?? "untitled"}</span>
      <span className="ml-auto">
        {snapshot?.document.entities.length ?? 0} entities ·{" "}
        {snapshot?.document.instances?.length ?? 0} objects · {selected} selected · {prototypes} prototypes
      </span>
    </div>
  );
}
