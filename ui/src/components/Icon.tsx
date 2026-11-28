/**
 * Icon component (DESIGN.md §4.1, D-008): every button references the
 * bundled sprite sheet (`ui/src/assets/icons.svg`) by name — no text-only
 * buttons, no ad-hoc icon sources.
 *
 * The sprite is injected once at startup (see `main.tsx`); each icon is a
 * `<symbol id="icon-<name>">` on a 24px grid, stroked with `currentColor`.
 */

export type IconName =
  | "cursor"
  | "rect"
  | "ellipse"
  | "line"
  | "ink"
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
  | "to-back"
  | "link"
  | "unlink"
  | "input"
  | "output";

export interface IconProps {
  name: IconName;
  /** Rendered square size in px (default 16). */
  size?: number;
  className?: string;
}

export function Icon({ name, size = 16, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <use href={`#icon-${name}`} />
    </svg>
  );
}
