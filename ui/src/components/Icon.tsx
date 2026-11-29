/**
 * Icon component (DESIGN.md §4.1, D-008): every button references the
 * bundled sprite sheet (`ui/src/assets/icons.svg`) by name — no text-only
 * buttons, no ad-hoc icon sources.
 *
 * The sprite is injected once at startup (see `main.tsx`); each icon is a
 * `<symbol id="icon-<name>">` on a 24px grid, stroked with `currentColor`.
 */

import { toneOf } from "@/iconTones";

export type IconName =
  | "home"
  | "shape-email"
  | "mail"
  | "mail-list"
  | "mail-save"
  | "mail-delete"
  | "shape-ai-agent"
  | "ai"
  | "ai-list"
  | "ai-save"
  | "ai-delete"
  | "recapture"
  | "history-clear"
  | "save-as"
  | "palette"
  | "cursor"
  | "rect"
  | "ellipse"
  | "line"
  | "ink"
  | "pen"
  | "text"
  | "image"
  | "table"
  | "script"
  | "screenshot"
  | "save"
  | "open"
  | "new"
  | "zoom-in"
  | "zoom-out"
  | "trash"
  | "layers"
  | "play"
  | "refresh"
  | "command"
  | "sun"
  | "moon"
  | "monitor"
  | "grid"
  | "prototype"
  | "hotspot"
  | "pencil"
  | "plus"
  | "eye"
  | "to-front"
  | "export"
  | "history-begin"
  | "history-end"
  | "shape-table"
  | "shape-line-chart"
  | "shape-pie-chart"
  | "shape-gauge"
  | "shape-http-source"
  | "shape-file-source"
  | "shape-sql-source"
  | "database"
  | "database-save"
  | "database-delete"
  | "database-test"
  | "database-add"
  | "shield"
  | "shield-check"
  | "shield-off"
  | "shield-minus"
  | "to-back"
  | "link"
  | "unlink"
  | "input"
  | "output"
  | "undo"
  | "redo"
  | "select-all"
  | "select-set"
  | "duplicate"
  | "adjust"
  | "zoom-reset"
  | "panel"
  | "stop"
  | "component-add"
  | "components"
  | "new-prototype"
  | "from-selection"
  | "library"
  | "library-add"
  | "prototype-list"
  | "prototype-save"
  | "delete-prototype"
  | "delete-object"
  | "place"
  | "property"
  | "property-add"
  | "slot-value"
  | "configure"
  | "tree"
  | "transform"
  | "add-child"
  | "edit-in-place"
  | "edit-exit"
  | "explode"
  | "revert"
  | "rename"
  | "shapes"
  | "shape-rounded-rect"
  | "shape-ellipse"
  | "shape-triangle"
  | "shape-right-triangle"
  | "shape-polygon"
  | "shape-star"
  | "shape-cross"
  | "shape-arrow"
  | "shape-double-arrow"
  | "shape-chevron"
  | "shape-diamond"
  | "shape-parallelogram"
  | "shape-trapezoid"
  | "shape-callout"
  | "shape-interval"
  | "shape-switch"
  | "shape-map"
  | "shape-filter"
  | "shape-scan"
  | "shape-take"
  | "shape-skip"
  | "shape-distinct"
  | "shape-pairwise"
  | "shape-buffer"
  | "shape-delay"
  | "shape-debounce"
  | "shape-throttle"
  | "shape-duplicate"
  | "shape-log"
  | "shape-merge"
  | "shape-zip"
  | "shape-combine-latest"
  | "shape-cylinder"
  | "shape-stat-card"
  | "shape-bar-chart"
  | "shape-readout"
  | "shape-clock"
  | "shape-slider";

export interface IconProps {
  name: IconName;
  /** Rendered square size in px (default 16). */
  size?: number;
  className?: string;
}

export function Icon({ name, size = 16, className }: IconProps) {
  // `size` is the nominal size; icons are drawn larger throughout (#111)
  const px = Math.round(size * 1.35);
  return (
    <svg
      width={px}
      height={px}
      viewBox="0 0 24 24"
      className={className ? `fc-icon ${className}` : "fc-icon"}
      data-tone={toneOf(name)}
      aria-hidden="true"
      focusable="false"
    >
      <use href={`#icon-${name}`} />
    </svg>
  );
}
