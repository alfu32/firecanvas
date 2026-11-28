/**
 * Canvas right-click menu: sections of actions at the pointer, optionally with
 * a flyout submenu. Closes on outside press, Escape or after running an item.
 */

import { useEffect, useLayoutEffect, useRef, useState } from "react";

import type { UiAction } from "@/actions";
import { Icon } from "@/components/Icon";
import { cn } from "@/lib/utils";

export type MenuItem = UiAction & { children?: UiAction[] };

export function ContextMenu({
  x,
  y,
  sections,
  onClose,
}: {
  x: number;
  y: number;
  sections: MenuItem[][];
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y, flip: false });
  const [openSub, setOpenSub] = useState<string | null>(null);

  // keep the menu inside the window
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    const left = Math.max(4, Math.min(x, window.innerWidth - width - 4));
    setPos({
      left,
      top: Math.max(4, Math.min(y, window.innerHeight - height - 4)),
      flip: left + width + 200 > window.innerWidth,
    });
  }, [x, y, sections.length]);

  useEffect(() => {
    const onDown = (ev: PointerEvent) => {
      if (!ref.current?.contains(ev.target as Node)) onClose();
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      ev.stopPropagation();
      onClose();
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [onClose]);

  const item = (a: MenuItem) => (
    <div key={a.id} className="relative" onPointerEnter={() => setOpenSub(a.children ? a.id : null)}>
      <button
        type="button"
        role="menuitem"
        aria-disabled={a.disabled}
        onClick={() => {
          if (a.disabled) return;
          if (a.children) return setOpenSub(a.id);
          a.run();
          onClose();
        }}
        className={cn(
          "flex w-full items-center gap-2 rounded px-2 py-1 text-left text-xs",
          a.disabled ? "opacity-40" : "hover:bg-accent",
        )}
      >
        <Icon name={a.icon} size={13} />
        <span className="flex-1">{a.label}</span>
        {a.children && <span>▸</span>}
      </button>
      {a.children && openSub === a.id && (
        <div
          role="menu"
          className={cn(
            "absolute top-0 max-h-72 w-48 overflow-y-auto rounded-md border bg-popover p-1 shadow-lg",
            pos.flip ? "right-full" : "left-full",
          )}
        >
          {a.children.map(item)}
        </div>
      )}
    </div>
  );

  return (
    <div
      ref={ref}
      role="menu"
      style={{ left: pos.left, top: pos.top }}
      className="fixed z-50 w-52 rounded-md border bg-popover p-1 text-popover-foreground shadow-lg"
      onContextMenu={(ev) => ev.preventDefault()}
    >
      {sections.map((section, i) => (
        <div key={i} className={cn(i > 0 && "mt-1 border-t pt-1")}>
          {section.map(item)}
        </div>
      ))}
    </div>
  );
}
