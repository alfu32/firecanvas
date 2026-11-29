/**
 * AI accounts (D-037): the provider and API key an AI agent box uses. They are
 * stored for this user of this computer, never in a document, and the key is
 * never shown again.
 */

import { useCallback, useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { runCommand } from "@/ipc";

interface Account {
  name: string;
  provider: string;
  baseUrl: string;
  hasKey: boolean;
}

const PROVIDERS = [
  ["anthropic", "Anthropic (Claude)"],
  ["openai", "OpenAI"],
  ["openai-compatible", "OpenAI-compatible server"],
] as const;

const EMPTY = { name: "", provider: "anthropic", baseUrl: "", key: "" };

export function AiAccountsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [form, setForm] = useState(EMPTY);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(() => {
    void runCommand("ai.account.list")
      .then((out) => setAccounts(out as Account[]))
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

  const set = (patch: Partial<typeof EMPTY>) => setForm((f) => ({ ...f, ...patch }));
  const existing = accounts.some((a) => a.name === form.name.trim());

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl grid-cols-[minmax(0,1fr)] sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>AI accounts</DialogTitle>
          <DialogDescription>
            Enter a key once. It is kept in a private file of your user account — not in documents, and not shown again.
            A document asks your permission before it first uses an account.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-1">
          {accounts.map((a) => (
            <div key={a.name} className="flex items-center gap-2 rounded-md border px-2 py-1.5 text-xs">
              <span className="font-medium">{a.name}</span>
              <span className="min-w-0 flex-1 truncate text-muted-foreground">
                {a.provider} · {a.baseUrl} {a.hasKey ? "· key stored" : "· no key"}
              </span>
              <Button
                variant="ghost"
                size="sm"
                className="h-6 text-xs"
                onClick={() => set({ name: a.name, provider: a.provider, baseUrl: a.baseUrl, key: "" })}
              >
                Edit
              </Button>
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label={`Delete ${a.name}`}
                onClick={() => void run("ai.account.delete", { name: a.name })}
              >
                <Icon name="trash" size={12} />
              </Button>
            </div>
          ))}
          {accounts.length === 0 && <p className="text-xs text-muted-foreground">No account yet.</p>}
        </div>
        <form
          className="grid grid-cols-[7rem_minmax(0,1fr)] items-center gap-2 text-xs"
          onSubmit={(e) => {
            e.preventDefault();
            void run("ai.account.save", {
              name: form.name,
              provider: form.provider,
              baseUrl: form.baseUrl,
              ...(form.key ? { key: form.key } : {}),
            });
          }}
        >
          <label htmlFor="ai-name">Name</label>
          <Input id="ai-name" className="h-7 text-xs" value={form.name} onChange={(e) => set({ name: e.target.value })} />
          <label htmlFor="ai-provider">Provider</label>
          <select
            id="ai-provider"
            className="h-7 appearance-none rounded-md border bg-background px-2 text-xs text-foreground"
            value={form.provider}
            onChange={(e) => set({ provider: e.target.value, baseUrl: "" })}
          >
            {PROVIDERS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
          <label htmlFor="ai-url">Address</label>
          <Input
            id="ai-url"
            className="h-7 font-mono text-xs"
            placeholder={form.provider === "openai-compatible" ? "http://localhost:11434/v1" : "the provider's own"}
            value={form.baseUrl}
            onChange={(e) => set({ baseUrl: e.target.value })}
          />
          <label htmlFor="ai-key">API key</label>
          <Input
            id="ai-key"
            type="password"
            autoComplete="off"
            className="h-7 font-mono text-xs"
            placeholder={existing ? "leave empty to keep the stored key" : ""}
            value={form.key}
            onChange={(e) => set({ key: e.target.value })}
          />
          <span />
          <div className="flex items-center gap-2">
            <Button type="submit" size="sm" disabled={!form.name.trim()}>
              <Icon name="save" size={13} /> {existing ? "Update account" : "Add account"}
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
