/**
 * Toolbar — thin dispatch only (DESIGN.md §8.1): file/view buttons declare a
 * command id and call `runCommand` (the registry). Tool buttons (select,
 * rect, …) set the active tool — the actual entity creation is dispatched
 * through the registry (`entity.create.*`) by the canvas on commit.
 *
 * Interaction contract (DESIGN.md §4, user feedback 2025-11-26):
 * - every button shows icon + text label (labels mandatory for tools, D-008);
 * - an explicit **select tool** is always present and is the default tool.
 */

import { open as openFileDialog, save as saveFileDialog } from "@tauri-apps/plugin-dialog";

import { Icon, type IconName } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { runCommand } from "@/ipc";
import type { Snapshot } from "@/types";
import { themeToggleMeta, type AppTheme } from "@/theme";

/** Canvas tools; "select" is the default (DESIGN.md §4). */
export type Tool = "select" | "rect" | "ellipse" | "line" | "ink" | "text" | "insert";

export const DEFAULT_TOOL: Tool = "select";

const TOOL_ICONS: Record<Tool, IconName> = {
  select: "cursor",
  rect: "rect",
  ellipse: "ellipse",
  line: "line",
  ink: "ink",
  text: "text",
  insert: "prototype",
};

const TOOL_TITLES: Record<Tool, string> = {
  select: "Select",
  rect: "Rectangle",
  ellipse: "Ellipse",
  line: "Line",
  ink: "Ink",
  text: "Text",
  insert: "Insert",
};

const TOOLS: Tool[] = ["select", "rect", "ellipse", "line", "ink", "text", "insert"];

interface ToolbarProps {
  snapshot: Snapshot | null;
  tool: Tool;
  onToolChange: (tool: Tool) => void;
  onCommandRun: () => void;
  theme: AppTheme;
  onThemeChange: (theme: AppTheme) => void;
  /** Snap-to-grid toggle (5.8): 25-unit grid for create/move/resize. */
  snap: boolean;
  onSnapToggle: () => void;
  /** Open the component template gallery (6.8). */
  onOpenTemplateGallery: () => void;
  /** "Prototype from selection" (14.8): dispatches prototype.create_from_selection. */
  onPrototypeFromSelection: () => void;
}

const THEME_ICONS: Record<AppTheme, IconName> = {
  dark: "moon",
  light: "sun",
  system: "monitor",
};

export function Toolbar({ snapshot, tool, onToolChange, onCommandRun, theme, onThemeChange, snap, onSnapToggle, onOpenTemplateGallery, onPrototypeFromSelection }: ToolbarProps) {
  const dispatch = async (id: string, args?: unknown) => {
    try {
      await runCommand(id, args);
      onCommandRun();
    } catch (err) {
      console.error(`command ${id} failed:`, err);
    }
  };

  const selectionCount = snapshot?.selection.length ?? 0;

  return (
    <div className="flex h-12 items-center gap-1 overflow-x-auto border-b bg-background px-2">
      {/* ---- document: registry dispatch ---- */}
      <ToolbarGroup>
        <CommandButton
          icon="new"
          label="New"
          title="New document (document.new)"
          onClick={() => void dispatch("document.new")}
        />
        <CommandButton
          icon="open"
          label="Open"
          title="Open document (document.open)"
          onClick={async () => {
            const path = await openFileDialog({
              multiple: false,
              filters: [{ name: "FireCanvas document", extensions: ["fcx"] }],
            });
            if (path) void dispatch("document.open", { path });
          }}
        />
        <CommandButton
          icon="save"
          label="Save"
          title="Save document (document.save)"
          onClick={async () => {
            // Save to the current file without a dialog; a fresh document
            // asks for one first (UI concern; same registry command either way).
            if (snapshot?.path) {
              void dispatch("document.save", {});
              return;
            }
            const path = await saveFileDialog({
              filters: [{ name: "FireCanvas document", extensions: ["fcx"] }],
              defaultPath: "untitled.fcx",
            });
            if (path) void dispatch("document.save", { path });
          }}
        />
      </ToolbarGroup>

      {/* ---- tools: local tool state; creation dispatches entity.create.* ---- */}
      <ToolbarGroup>
        {TOOLS.map((t) => (
          <CommandButton
            key={t}
            icon={TOOL_ICONS[t]}
            label={TOOL_TITLES[t]}
            title={
              t === "select"
                ? "Select tool — drag entities to move, empty space to marquee-select (shift adds), handles to resize/rotate; middle-drag or space+drag pans"
                : t === "insert"
                  ? "Insert placement — double-click a prototype in the Prototypes panel, then click the canvas to place it (Esc cancels)"
                  : `${TOOL_TITLES[t]} tool — press, drag, release (click = default size at press point)`
            }
            active={tool === t}
            onClick={() => onToolChange(t)}
          />
        ))}
      </ToolbarGroup>

      {/* ---- snap: local UI toggle (grid math lives in the canvas) ---- */}
      <ToolbarGroup>
        <CommandButton
          icon="grid"
          label="Snap"
          title="Snap to grid — 25-unit grid for create/move/resize (keybindings & tools unaffected)"
          active={snap}
          onClick={onSnapToggle}
        />
      </ToolbarGroup>

      {/* ---- prototypes (M14): from-selection + component templates ---- */}
      <ToolbarGroup>
        <Tooltip>
          <TooltipTrigger asChild>
            {/* 14.8: requires a selection — the selection becomes the new
                prototype's base drawing, replaced by one instance (D-019).
                Disabled (not hidden) without one, with a tooltip why. */}
            <Button
              variant="ghost"
              size="sm"
              aria-label="Prototype from selection"
              disabled={selectionCount === 0}
              onClick={onPrototypeFromSelection}
              className="gap-1.5 px-2"
            >
              <Icon name="prototype" size={16} />
              <span className="text-xs">Prototype</span>
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom">
            {selectionCount === 0
              ? "Select one or more entities first — they become the new prototype's base drawing (prototype.create_from_selection)"
              : `Create a prototype from ${selectionCount} selected entit${selectionCount === 1 ? "y" : "ies"} (prototype.create_from_selection)`}
          </TooltipContent>
        </Tooltip>
        <CommandButton
          icon="script"
          label="Components"
          title="Component template gallery — place a scripted component from a stubbed template (component.templates / component.create)"
          onClick={onOpenTemplateGallery}
        />
      </ToolbarGroup>

      {/* ---- view: registry dispatch ---- */}
      <ToolbarGroup>
        <CommandButton icon="zoom-in" label="Zoom in" title="Zoom in (zoom.in)" onClick={() => void dispatch("zoom.in")} />
        <CommandButton icon="zoom-out" label="Zoom out" title="Zoom out (zoom.out)" onClick={() => void dispatch("zoom.out")} />
        <CommandButton icon="refresh" label="Reset" title="Reset zoom (zoom.reset)" onClick={() => void dispatch("zoom.reset")} />
      </ToolbarGroup>

      <div className="ml-auto flex items-center pl-2">
        <CommandButton
          icon={THEME_ICONS[theme]}
          label={themeToggleMeta(theme).label.replace("Theme: ", "")}
          title={`App theme (canvas stays white; click to cycle) — next: ${themeToggleMeta(theme).next}`}
          onClick={() => onThemeChange(themeToggleMeta(theme).next)}
        />
        <CommandButton
          icon="command"
          label="Commands"
          title="Command panel (⌘/Ctrl+Shift+P)"
          onClick={() => window.dispatchEvent(new CustomEvent("firecanvas:command-panel"))}
        />
      </div>
    </div>
  );
}

function ToolbarGroup({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex items-center gap-1 border-r border-border pr-1.5 last:border-r-0 [&:not(:last-child)]:mr-1.5">
      {children}
    </div>
  );
}

function CommandButton({
  icon,
  label,
  title,
  active,
  onClick,
}: {
  icon: IconName;
  label: string;
  title: string;
  active?: boolean;
  onClick: () => void;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          variant={active ? "secondary" : "ghost"}
          size="sm"
          aria-label={title}
          aria-pressed={active}
          onClick={onClick}
          className="gap-1.5 px-2"
        >
          <Icon name={icon} size={16} />
          <span className="text-xs">{label}</span>
        </Button>
      </TooltipTrigger>
      <TooltipContent side="bottom">{title}</TooltipContent>
    </Tooltip>
  );
}
