/**
 * Mail accounts (D-038, D-046): the servers and password email boxes read and
 * send with.
 * Stored for this user of this computer, never in a document, and the password
 * is never shown again.
 */

import { useCallback, useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { runCommand } from "@/ipc";
import { invoke } from "@tauri-apps/api/core";

interface Account {
  name: string;
  host: string;
  port: number;
  user: string;
  hasPassword: boolean;
  smtpHost: string;
  smtpPort: number;
  address: string;
  provider: "imap" | "google" | "microsoft";
  clientId: string;
  tenant: string;
  signedIn: boolean;
  signingIn: boolean;
  problem: string;
}

const PROVIDERS = [
  ["imap", "IMAP and SMTP (password)"],
  ["google", "Google (Gmail)"],
  ["microsoft", "Microsoft (Exchange, Outlook)"],
] as const;

const EMPTY = {
  name: "", host: "", port: "993", user: "", password: "", smtpHost: "", smtpPort: "", address: "",
  provider: "imap" as Account["provider"], clientId: "", clientSecret: "", tenant: "",
};

/** What a signed-in account needs: the user's own app registration. */
const SIGNED_FIELDS = {
  google: [
    ["name", "Name", "gmail", "text"],
    ["clientId", "Client ID", "…apps.googleusercontent.com", "text"],
    ["clientSecret", "Client secret", "", "password"],
  ],
  microsoft: [
    ["name", "Name", "outlook", "text"],
    ["clientId", "Application ID", "00000000-0000-0000-0000-000000000000", "text"],
    ["tenant", "Directory", "empty: any account", "text"],
  ],
} as const;

const FIELDS = [
  ["name", "Name", "work", "text"],
  ["host", "IMAP server", "imap.example.com", "text"],
  ["port", "Port", "993", "text"],
  ["user", "User", "you@example.com", "text"],
  ["password", "Password", "", "password"],
  ["smtpHost", "SMTP server", "for sending; empty: smtp. instead of imap.", "text"],
  ["smtpPort", "SMTP port", "465 (or 587)", "text"],
  ["address", "Sender address", "empty: the user", "text"],
] as const;

export function MailAccountsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [form, setForm] = useState(EMPTY);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(() => {
    void runCommand("mail.account.list")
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

  const existing = accounts.some((a) => a.name === form.name.trim());
  const signed = form.provider === "imap" ? null : form.provider;
  const [link, setLink] = useState("");
  const waiting = accounts.some((a) => a.signingIn);

  // the browser answers the application, not this window: look again
  useEffect(() => {
    if (!open || !waiting) return;
    const timer = setInterval(reload, 1500);
    return () => clearInterval(timer);
  }, [open, waiting, reload]);

  const signIn = (name: string) =>
    runCommand("mail.account.signin", { name })
      .then((out) => {
        const { url } = out as { url: string };
        setLink(url);
        setError(null);
        reload();
        return invoke("open_sign_in", { url });
      })
      .catch((err) => setError(String(err)));

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl grid-cols-[minmax(0,1fr)] sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Mail accounts</DialogTitle>
          <DialogDescription>
            For Gmail and Microsoft, register an app of your own and sign in (see the README). Other mailboxes use IMAP
            and SMTP, often with an app password. Reading changes nothing. Passwords and sign-ins are kept in a private
            file of your user account — not in documents, and not shown again.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-1">
          {accounts.map((a) => (
            <div key={a.name} className="flex items-center gap-2 rounded-md border px-2 py-1.5 text-xs">
              <span className="font-medium">{a.name}</span>
              <span className="min-w-0 flex-1 truncate text-muted-foreground" title={a.problem}>
                {a.provider === "imap"
                  ? `${a.user} · ${a.host}:${a.port} ${a.hasPassword ? "· password stored" : ""}`
                  : `${a.host} · ${a.signingIn ? "waiting for the browser…" : a.signedIn ? a.user : a.problem || "not signed in"}`}
              </span>
              {a.provider !== "imap" && !a.signingIn && (
                <Button variant="outline" size="sm" className="h-6 text-xs" onClick={() => void signIn(a.name)}>
                  {a.signedIn ? "Sign in again" : "Sign in"}
                </Button>
              )}
              <Button
                variant="ghost"
                size="sm"
                className="h-6 text-xs"
                onClick={() =>
                  setForm({
                    name: a.name, host: a.host, port: String(a.port), user: a.user, password: "",
                    smtpHost: a.smtpHost, smtpPort: a.smtpPort ? String(a.smtpPort) : "", address: a.address,
                    provider: a.provider, clientId: a.clientId, clientSecret: "", tenant: a.tenant,
                  })
                }
              >
                Edit
              </Button>
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label={`Delete ${a.name}`}
                onClick={() => void run("mail.account.delete", { name: a.name })}
              >
                <Icon name="trash" size={12} />
              </Button>
            </div>
          ))}
          {accounts.length === 0 && <p className="text-xs text-muted-foreground">No account yet.</p>}
        </div>
        {waiting && link && (
          <p className="text-xs text-muted-foreground">
            Finish signing in in your browser. If it did not open, copy this address:
            <input readOnly className="mt-1 w-full rounded-md border bg-transparent px-2 py-1 font-mono text-[11px]" value={link} onFocus={(e) => e.target.select()} />
          </p>
        )}
        <form
          className="grid grid-cols-[7rem_minmax(0,1fr)] items-center gap-2 text-xs"
          onSubmit={(e) => {
            e.preventDefault();
            void run(
              "mail.account.save",
              signed
                ? {
                    name: form.name,
                    provider: signed,
                    clientId: form.clientId,
                    tenant: form.tenant,
                    ...(form.clientSecret ? { clientSecret: form.clientSecret } : {}),
                  }
                : {
                    name: form.name,
                    host: form.host,
                    port: Number(form.port) || 993,
                    user: form.user,
                    smtpHost: form.smtpHost,
                    smtpPort: Number(form.smtpPort) || 0,
                    address: form.address,
                    ...(form.password ? { password: form.password } : {}),
                  },
            );
          }}
        >
          <label htmlFor="mail-provider">Type</label>
          <select
            id="mail-provider"
            className="h-7 appearance-none rounded-md border bg-background px-2 text-xs text-foreground"
            value={form.provider}
            onChange={(e) => setForm((f) => ({ ...f, provider: e.target.value as Account["provider"] }))}
          >
            {PROVIDERS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
          {(signed ? SIGNED_FIELDS[signed] : FIELDS).map(([key, label, placeholder, type]) => (
            <label key={key} className="contents">
              <span>{label}</span>
              <Input
                type={type}
                autoComplete="off"
                className="h-7 text-xs"
                placeholder={(key === "password" || key === "clientSecret") && existing ? "leave empty to keep the stored one" : placeholder}
                value={form[key]}
                onChange={(e) => setForm((f) => ({ ...f, [key]: e.target.value }))}
              />
            </label>
          ))}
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
