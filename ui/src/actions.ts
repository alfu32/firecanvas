/**
 * UI actions (DESIGN.md §4.2): ONE list of user actions shared by the ribbon,
 * the left tool panel and the canvas context menu, so a command is declared
 * once. Actions are thin dispatch over the command registry (§8.1).
 */

import { open as openFileDialog, save as saveFileDialog } from "@tauri-apps/plugin-dialog";

import type { IconName } from "@/components/Icon";
import type { AppTheme } from "@/theme";
import type { RunControl } from "@/canvas/runControl";
import type { SelectionTarget } from "@/types";

/** Canvas tools; "select" is the default (DESIGN.md §4). */
export type Tool = "select" | "rect" | "ellipse" | "line" | "ink" | "text" | "path" | "insert" | "construct";

export const DEFAULT_TOOL: Tool = "select";

/** One built-in prototype (`prototype.library.list`). */
export interface LibraryEntry {
  key: string;
  name: string;
  category: string;
}

export interface UiAction {
  id: string;
  label: string;
  icon: IconName;
  /** Tooltip text. */
  title: string;
  disabled?: boolean;
  active?: boolean;
  run: () => void;
}

export interface ActionGroup {
  id: string;
  label: string;
  actions: UiAction[];
}

/** The one selected object; `explodable` = it has static geometry. */
export interface SelectedInstance {
  id: number;
  prototype: number;
  explodable: boolean;
}

export interface ActionContext {
  path: string | null;
  canUndo: boolean;
  canRedo: boolean;
  tool: Tool;
  setTool: (tool: Tool) => void;
  /** The current §5.4 selection (entities + instances). */
  targets: SelectionTarget[];
  /** The single selected instance, when exactly one instance is selected. */
  instance: SelectedInstance | null;
  /** Every selectable thing in the root scene. */
  allTargets: SelectionTarget[];
  dispatch: (commandId: string, args?: unknown) => void;
  select: (targets: SelectionTarget[]) => void;
  duplicate: () => void;
  /** Selected links: they can be deleted, nothing else. */
  linkCount?: number;
  deleteSelection: () => void;
  newPrototype: () => void;
  prototypeFromSelection: () => void;
  editPrototypeInPlace: (prototypeId: number) => void;
  editPrototypeScript: (prototypeId: number) => void;
  library: LibraryEntry[];
  /** Start placing a built-in by clicks. */
  insertBuiltin: (key: string) => void;
  /** Name of the prototype the construct tool is building. */
  constructing: string | null;
  openComponents: () => void;
  openCommands: () => void;
  openData: () => void;
  /** Ask for a file and export the document to it. */
  exportDocument: () => void;
  snap: boolean;
  toggleSnap: () => void;
  theme: AppTheme;
  nextTheme: () => void;
  leftPanel: boolean;
  toggleLeftPanel: () => void;
  home: boolean;
  toggleHome: () => void;
  openAiAccounts: () => void;
  openApiKeys: () => void;
  openCapture: () => void;
  openReport: () => void;
  exportWebApp: () => void;
  openMailAccounts: () => void;
  colouredIcons: boolean;
  toggleIconStyle: () => void;
  /** The title-bar Play / Stop state (#139); absent = nothing can run. */
  run?: RunControl;
}

/** A built-in shape's own icon (`shape-<library key>` in the sprite). */
export function shapeIcon(key: string): IconName {
  return `shape-${key}` as IconName;
}

const FILTERS = [{ name: "FireCanvas document", extensions: ["fcx"] }];

function tool(ctx: ActionContext, id: Tool, label: string, icon: IconName, title: string): UiAction {
  return { id: `tool.${id}`, label, icon, title, active: ctx.tool === id, run: () => ctx.setTool(id) };
}

export function buildActionGroups(ctx: ActionContext) {
  const hasSelection = ctx.targets.length > 0;
  const entityCount = ctx.targets.filter((t) => t.type === "entity").length;
  const needsSelection = (title: string) => (hasSelection ? title : `${title} — select something first`);

  const file: ActionGroup = {
    id: "file",
    label: "File",
    actions: [
      { id: "file.home", label: "Home", icon: "home", title: "Home screen", active: ctx.home, run: ctx.toggleHome },
      { id: "document.new", label: "New", icon: "new", title: "New document", run: () => ctx.dispatch("document.new") },
      {
        id: "document.open",
        label: "Open",
        icon: "open",
        title: "Open document",
        run: () =>
          void openFileDialog({ multiple: false, filters: FILTERS }).then((path) => {
            if (path) ctx.dispatch("document.open", { path });
          }),
      },
      {
        id: "document.save",
        label: "Save",
        icon: "save",
        title: "Save document",
        run: () => {
          if (ctx.path) return ctx.dispatch("document.save", {});
          void saveFileDialog({ filters: FILTERS, defaultPath: "untitled.fcx" }).then((path) => {
            if (path) ctx.dispatch("document.save", { path });
          });
        },
      },
      {
        id: "document.saveAs",
        label: "Save as",
        icon: "save-as",
        title: "Save under another name",
        run: () =>
          void saveFileDialog({ filters: FILTERS, defaultPath: ctx.path ?? "untitled.fcx" }).then((path) => {
            if (path) ctx.dispatch("document.save", { path });
          }),
      },
      { id: "document.export", label: "Export", icon: "export", title: "Export as PNG, JPEG, GIF, PDF or HTML", run: ctx.exportDocument },
      { id: "document.report", label: "Report", icon: "report", title: "Print or export a report (PDF, PNG, Markdown)", run: ctx.openReport },
      { id: "document.exportApp", label: "Web app", icon: "web-app", title: "Export a working web app (one HTML file)", run: ctx.exportWebApp },
      {
        id: "run.play",
        label: "Play",
        icon: "run-play",
        title: ctx.run?.play.title ?? "Nothing here can run: no object has a run action",
        disabled: ctx.run?.play.disabled ?? true,
        run: () => ctx.run && !ctx.run.play.disabled && ctx.dispatch(ctx.run.play.command),
      },
      {
        id: "run.stop",
        label: "Stop",
        icon: "run-stop",
        title: ctx.run?.stop.title ?? "Nothing is running",
        disabled: ctx.run?.stop.disabled ?? true,
        run: () => ctx.run && !ctx.run.stop.disabled && ctx.dispatch(ctx.run.stop.command),
      },
      { id: "document.undo", label: "Undo", icon: "undo", title: "Undo (Ctrl+Z)", disabled: !ctx.canUndo, run: () => ctx.dispatch("document.undo") },
      { id: "document.redo", label: "Redo", icon: "redo", title: "Redo (Ctrl+Shift+Z or Ctrl+Y)", disabled: !ctx.canRedo, run: () => ctx.dispatch("document.redo") },
    ],
  };

  const draw: ActionGroup = {
    id: "draw",
    label: "Draw",
    actions: [
      tool(ctx, "select", "Select", "cursor", "Select: drag to move. Window: left→right selects what is inside, right→left also what it touches (shift adds)"),
      tool(ctx, "rect", "Rectangle", "rect", "Rectangle: press, drag, release"),
      tool(ctx, "ellipse", "Ellipse", "ellipse", "Ellipse: press, drag, release"),
      tool(ctx, "line", "Line", "line", "Line: press, drag, release"),
      tool(ctx, "ink", "Ink", "ink", "Freehand ink"),
      tool(ctx, "path", "Path", "pen", "Bézier path (pen)"),
      tool(ctx, "text", "Text", "text", "Text box"),
      { id: "capture.window", label: "Screenshot", icon: "screenshot", title: "A picture of a window", run: ctx.openCapture },
    ],
  };

  const edit: ActionGroup = {
    id: "selection",
    label: "Selection",
    actions: [
      {
        id: "selection.all",
        label: "Select all",
        icon: "select-all",
        title: "Select everything in the scene",
        disabled: ctx.allTargets.length === 0,
        run: () => ctx.select(ctx.allTargets),
      },
      {
        id: "selection.duplicate",
        label: "Duplicate",
        icon: "duplicate",
        title: needsSelection("Duplicate the selection (Ctrl+D)"),
        disabled: !hasSelection,
        run: ctx.duplicate,
      },
      {
        id: "selection.delete",
        label: "Delete",
        icon: "trash",
        title: ctx.linkCount ? "Delete the selection (Del)" : needsSelection("Delete the selection (Del)"),
        disabled: !hasSelection && !ctx.linkCount,
        run: ctx.deleteSelection,
      },
      {
        id: "selection.bring_to_front",
        label: "To front",
        icon: "to-front",
        title: needsSelection("Bring to front"),
        disabled: !hasSelection,
        run: () => ctx.dispatch("selection.bring_to_front", { targets: ctx.targets }),
      },
      {
        id: "selection.send_to_back",
        label: "To back",
        icon: "to-back",
        title: needsSelection("Send to back"),
        disabled: !hasSelection,
        run: () => ctx.dispatch("selection.send_to_back", { targets: ctx.targets }),
      },
    ],
  };

  const instance = ctx.instance;
  const objects: ActionGroup = {
    id: "objects",
    label: "Prototypes",
    actions: [
      { id: "prototype.create", label: "New prototype", icon: "new-prototype", title: "Create a scripted prototype and open its editor", run: ctx.newPrototype },
      {
        id: "prototype.create_from_selection",
        label: "From selection",
        icon: "from-selection",
        title: entityCount > 0 ? "Turn the selected entities into a prototype" : "Select drawn entities first",
        disabled: entityCount === 0,
        run: ctx.prototypeFromSelection,
      },
      {
        id: "prototype.edit.enter",
        label: "Edit in place",
        icon: "edit-in-place",
        title: instance ? "Edit this object's prototype in place" : "Select one object instance first",
        disabled: !instance,
        run: () => instance && ctx.editPrototypeInPlace(instance.prototype),
      },
      {
        id: "prototype.script",
        label: "Edit script",
        icon: "script",
        title: instance ? "Open the prototype editor (script, properties)" : "Select one object instance first",
        disabled: !instance,
        run: () => instance && ctx.editPrototypeScript(instance.prototype),
      },
      {
        id: "prototype.explode",
        label: "Explode",
        icon: "explode",
        title: !instance
          ? "Select one object instance first"
          : instance.explodable
            ? "Explode the object into plain entities"
            : "This object is drawn by its script; there is no static geometry to explode into",
        disabled: !instance?.explodable,
        run: () => instance && ctx.dispatch("prototype.explode", { instanceId: instance.id }),
      },
      { id: "component.create", label: "Components", icon: "components", title: "Scripted component templates", run: ctx.openComponents },
    ],
  };

  const shapes: ActionGroup[] = [...new Set(ctx.library.map((e) => e.category))].map((category) => ({
    id: `library.${category}`,
    label: category,
    actions: ctx.library
      .filter((e) => e.category === category)
      .map((e) => ({
        id: `library.${e.key}`,
        label: e.name,
        icon: shapeIcon(e.key),
        title: `Draw “${e.name}” by clicking on the canvas`,
        active: ctx.constructing === e.name,
        run: () => ctx.insertBuiltin(e.key),
      })),
  }));

  const view: ActionGroup = {
    id: "view",
    label: "View",
    actions: [
      { id: "zoom.in", label: "Zoom in", icon: "zoom-in", title: "Zoom in", run: () => ctx.dispatch("zoom.in") },
      { id: "zoom.out", label: "Zoom out", icon: "zoom-out", title: "Zoom out", run: () => ctx.dispatch("zoom.out") },
      { id: "zoom.reset", label: "Reset", icon: "zoom-reset", title: "Reset zoom", run: () => ctx.dispatch("zoom.reset") },
      { id: "view.snap", label: "Snap", icon: "grid", title: "Snap to the 25-unit grid", active: ctx.snap, run: ctx.toggleSnap },
      { id: "view.panel", label: "Tool panel", icon: "panel", title: "Show or hide the left tool panel", active: ctx.leftPanel, run: ctx.toggleLeftPanel },
      {
        id: "view.theme",
        label: "Theme",
        icon: ctx.theme === "dark" ? "moon" : ctx.theme === "light" ? "sun" : "monitor",
        title: `App theme: ${ctx.theme} (click to cycle; the canvas stays white)`,
        run: ctx.nextTheme,
      },
      {
        id: "view.iconStyle",
        label: "Icon colours",
        icon: "palette",
        title: "Coloured or single-colour icons",
        active: ctx.colouredIcons,
        run: ctx.toggleIconStyle,
      },
      { id: "ui.commandPanel", label: "Commands", icon: "command", title: "Command panel (Ctrl+Shift+P)", run: ctx.openCommands },
    ],
  };

  // The run commands live in the command panel and the left panel; the
  // title bar carries the Play / Stop buttons (#139).
  const run: ActionGroup = {
    id: "run",
    label: "Run",
    actions: [
      {
        id: "instance.run_selected",
        label: "Run selected",
        icon: "run-selected",
        title: "Press the run button of the selected objects that have one",
        disabled: !ctx.targets.some((t) => t.type === "instance"),
        run: () => ctx.dispatch("instance.run_selected"),
      },
      { id: "instance.run_all", label: "Run all", icon: "run-all", title: "Press the run button of every object that has one", run: () => ctx.dispatch("instance.run_all") },
    ],
  };

  const data: ActionGroup = {
    id: "data",
    label: "Data",
    actions: [
      { id: "data.connections", label: "Data access", icon: "database", title: "Database connections and script permissions", run: ctx.openData },
      { id: "data.mailAccounts", label: "Mail accounts", icon: "mail", title: "Mailboxes for email boxes", run: ctx.openMailAccounts },
      { id: "data.aiAccounts", label: "AI accounts", icon: "ai", title: "Providers and API keys for AI boxes", run: ctx.openAiAccounts },
      { id: "data.apiKeys", label: "API keys", icon: "api-key", title: "Keys for web services such as the fuel price box", run: ctx.openApiKeys },
    ],
  };

  return { file, draw, edit, objects, run, data, shapes, view };
}
