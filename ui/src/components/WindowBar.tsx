/**
 * The window's title bar (D-072, #156). The native one cannot hold a button,
 * so Linux and Windows run undecorated and draw this one: title, drag region,
 * "Buy me a coffee", minimise / maximise / close. macOS keeps its traffic
 * lights over the same strip (`titleBarStyle: Overlay`).
 *
 * It stays usable with a dialog open: it sits above the overlay, and
 * `components/ui/dialog.tsx` does not count a press on it as "outside".
 */

import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";

import { CoffeeDialog } from "@/components/CoffeeDialog";
import { Icon, type IconName } from "@/components/Icon";
import { cn } from "@/lib/utils";

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const isMac = typeof navigator !== "undefined" && /Macintosh|Mac OS X/.test(navigator.userAgent);

export function WindowBar() {
  const [coffee, setCoffee] = useState(false);
  const controls = inTauri && !isMac;
  return (
    <div
      data-titlebar
      data-tauri-drag-region
      className={cn(
        "pointer-events-auto relative z-[60] flex h-(--titlebar-h) shrink-0 select-none items-center border-b bg-muted",
        isMac ? "pl-20" : "pl-3",
      )}
    >
      {/* the drag region answers only for elements that carry the attribute */}
      <span data-tauri-drag-region className="min-w-0 flex-1 cursor-default truncate text-xs font-medium leading-(--titlebar-h)">
        FireCanvas
      </span>
      <button
        type="button"
        onClick={() => setCoffee((open) => !open)}
        aria-haspopup="dialog"
        aria-expanded={coffee}
        title="Buy me a coffee"
        className="coffee-button mr-2 flex h-7 shrink-0 cursor-pointer items-center gap-2 rounded-lg px-3"
      >
        <Icon name="coffee" size={14} />
        <span>Buy me a coffee</span>
      </button>
      {controls && <WindowControls />}
      <CoffeeDialog open={coffee} onOpenChange={setCoffee} />
    </div>
  );
}

function WindowControls() {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    const win = getCurrentWindow();
    const read = () => void win.isMaximized().then(setMaximized);
    read();
    const stop = win.onResized(read);
    return () => void stop.then((unlisten) => unlisten());
  }, []);

  const act = (what: "minimize" | "toggleMaximize" | "close") => () =>
    // `close` asks like the native button does, so unsaved changes are kept (unsaved.rs)
    void getCurrentWindow()[what]().catch((err) => console.error(`window ${what} failed:`, err));

  return (
    <div className="flex h-full shrink-0">
      <Control label="Minimise" icon="window-minimize" onClick={act("minimize")} />
      <Control
        label={maximized ? "Restore" : "Maximise"}
        icon={maximized ? "window-restore" : "window-maximize"}
        onClick={act("toggleMaximize")}
      />
      <Control label="Close" icon="window-close" onClick={act("close")} className="hover:bg-red-600 hover:text-white" />
    </div>
  );
}

function Control({ label, icon, onClick, className }: { label: string; icon: IconName; onClick: () => void; className?: string }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={cn("flex h-full w-11 items-center justify-center hover:bg-foreground/10", className)}
    >
      <Icon name={icon} size={12} />
    </button>
  );
}
