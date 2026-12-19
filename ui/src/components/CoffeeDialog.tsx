/** "Buy me a coffee" (#156): the QR code and the link to the same page. */

import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";

import qr from "@/assets/coffee-qr.png";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";

/** Shown here; the backend opens its own copy and takes no address. */
export const COFFEE_URL = "https://buymeacoffee.com/alfu32";

export function CoffeeDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [error, setError] = useState<string | null>(null);
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        className="justify-items-center text-center"
        // Escape closes this popup only: it must not also reach the canvas keys
        onEscapeKeyDown={(ev) => ev.stopPropagation()}
        onKeyDown={(ev) => ev.stopPropagation()}
      >
        <DialogTitle className="text-lg">☕Buy Me a Coffee</DialogTitle>
        <DialogDescription className="sr-only">QR code and link to the Buy Me a Coffee page</DialogDescription>
        {/* a white margin keeps the code readable in the dark theme */}
        <img src={qr} alt={`QR code for ${COFFEE_URL}`} className="size-72 max-w-full rounded-lg bg-white p-2" />
        <a
          href={COFFEE_URL}
          className="text-sm underline underline-offset-4"
          onClick={(ev) => {
            // the webview must not navigate away: the system browser opens it
            ev.preventDefault();
            setError(null);
            void invoke("open_coffee_page").catch((err) => setError(String(err)));
          }}
          onAuxClick={(ev) => ev.preventDefault()}
        >
          {COFFEE_URL}
        </a>
        {error && <p className="text-xs text-destructive">{error}</p>}
      </DialogContent>
    </Dialog>
  );
}
