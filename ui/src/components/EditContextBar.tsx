/**
 * Edit-context chrome (M16 §5.4 / D-025, TASKS 16.4): the slim bar shown
 * above the canvas while in-place definition editing is active — a breadcrumb
 * ("Root > PrototypeName") and the **Close Object** button (meshcraft
 * wording).
 *
 * `edit_context` state arrives with the m16-core/m16-backend lanes (16.5
 * wires double-click entry). Until then the bar is driven by App's LOCAL
 * state hook (driven when `document.editContext` appears in the snapshot);
 * Close Object calls `prototype.edit.exit` through the registry with
 * graceful unavailability (App clears the local state even when the backend
 * command is not registered yet, so the UI can't get stuck).
 *
 * Icons from the sprite sheet only (D-008); thin dispatch (§8.1).
 */

import { Fragment } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";

export interface EditContextBarProps {
  /** Breadcrumb path, e.g. ["Root", "Gear"]. Root is prepended if missing. */
  path: string[];
  /** Leave the edit context (`prototype.edit.exit` via App). */
  onClose: () => void;
  /** True while the exit dispatch is in flight (dialog command lands next wave). */
  busy?: boolean;
}

export function EditContextBar({ path, onClose, busy }: EditContextBarProps) {
  const crumbs = path[0] === "Root" ? path : ["Root", ...path];
  return (
    <div
      data-testid="edit-context-bar"
      className="flex h-8 items-center gap-1.5 border-b bg-muted/40 px-2"
    >
      <Icon name="prototype" size={14} className="shrink-0 text-muted-foreground" />
      <nav aria-label="Edit context" className="flex min-w-0 items-center gap-1.5 text-xs">
        {crumbs.map((c, i) => (
          <Fragment key={`${c}-${i}`}>
            {i > 0 && <span className="text-muted-foreground/60">›</span>}
            <span
              className={
                i === crumbs.length - 1
                  ? "truncate font-medium text-foreground"
                  : "text-muted-foreground"
              }
            >
              {c}
            </span>
          </Fragment>
        ))}
      </nav>
      <span className="ml-1 hidden text-[10px] text-muted-foreground sm:inline">
        editing this object in place — changes are confined to its definition
      </span>
      <div className="ml-auto flex items-center">
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              variant="ghost"
              size="sm"
              aria-label="Close Object"
              disabled={busy}
              onClick={onClose}
              className="gap-1.5 px-2"
            >
              <Icon name="eye" size={14} />
              <span className="text-xs">Close Object</span>
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom">
            Close Object — leave in-place editing (prototype.edit.exit; Esc also exits when Select is active)
          </TooltipContent>
        </Tooltip>
      </div>
    </div>
  );
}
