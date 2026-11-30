/**
 * API keys (D-043): a key for one web host, added by the backend to requests a
 * script makes there. Stored for this user of this computer, never in a
 * document, never shown again.
 */

import { useCallback, useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { runCommand } from "@/ipc";

interface ApiKey {
  name: string;
  host: string;
  header: string;
}

/** Ready for the fuel price box. */
const EMPTY = { name: "google-places", host: "places.googleapis.com", header: "X-Goog-Api-Key", key: "" };

const FIELDS = [
  ["name", "Name"],
  ["host", "Host"],
  ["header", "Header"],
  ["key", "API key"],
] as const;

export function ApiKeysDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [keys, setKeys] = useState<ApiKey[]>([]);
  const [form, setForm] = useState(EMPTY);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(() => {
    void runCommand("apikey.list")
      .then((out) => setKeys(out as ApiKey[]))
      .catch((err) => setError(String(err)));
  }, []);

  useEffect(() => {
    if (!open) return;
    setForm(EMPTY);
    setError(null);
    reload();
  }, [open, reload]);

  const run = (command: string, args: unknown) =>
    runCommand(command, args)
      .then(() => {
        setForm(EMPTY);
        setError(null);
        reload();
      })
      .catch((err) => setError(String(err)));

  const existing = keys.some((k) => k.name === form.name.trim());

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl grid-cols-[minmax(0,1fr)] sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>API keys</DialogTitle>
          <DialogDescription>
            A key is sent only to the host entered with it. It is kept in a private file of your user account, not in
            documents. A document asks your permission before it first uses a key.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-1">
          {keys.map((k) => (
            <div key={k.name} className="flex items-center gap-2 rounded-md border px-2 py-1.5 text-xs">
              <span className="font-medium">{k.name}</span>
              <span className="min-w-0 flex-1 truncate text-muted-foreground">
                {k.host} · {k.header} · key stored
              </span>
              <Button variant="ghost" size="sm" className="h-6 text-xs" onClick={() => setForm({ ...k, key: "" })}>
                Edit
              </Button>
              <Button variant="ghost" size="icon-xs" aria-label={`Delete ${k.name}`} onClick={() => void run("apikey.delete", { name: k.name })}>
                <Icon name="trash" size={12} />
              </Button>
            </div>
          ))}
          {keys.length === 0 && <p className="text-xs text-muted-foreground">No key yet.</p>}
        </div>
        <form
          className="grid grid-cols-[7rem_minmax(0,1fr)] items-center gap-2 text-xs"
          onSubmit={(e) => {
            e.preventDefault();
            void run("apikey.save", { name: form.name, host: form.host, header: form.header, ...(form.key ? { key: form.key } : {}) });
          }}
        >
          {FIELDS.map(([field, label]) => (
            <label key={field} className="contents">
              <span>{label}</span>
              <Input
                className="h-7 font-mono text-xs"
                type={field === "key" ? "password" : "text"}
                autoComplete="off"
                placeholder={field === "key" && existing ? "leave empty to keep the stored key" : ""}
                value={form[field]}
                onChange={(e) => setForm((f) => ({ ...f, [field]: e.target.value }))}
              />
            </label>
          ))}
          <span />
          <div className="flex items-center gap-2">
            <Button type="submit" size="sm" disabled={!form.name.trim()}>
              <Icon name="save" size={13} /> {existing ? "Update key" : "Add key"}
            </Button>
            {error && (
              <span role="alert" className="text-destructive">
                {error}
              </span>
            )}
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
