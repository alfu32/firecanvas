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

interface Account {
  name: string;
  host: string;
  port: number;
  user: string;
  hasPassword: boolean;
  smtpHost: string;
  smtpPort: number;
  address: string;
}

const EMPTY = { name: "", host: "", port: "993", user: "", password: "", smtpHost: "", smtpPort: "", address: "" };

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

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl grid-cols-[minmax(0,1fr)] sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>Mail accounts</DialogTitle>
          <DialogDescription>
            Email boxes read over IMAP without changing the mailbox; sending uses SMTP. Both are encrypted. Many
            providers need an app password. The
            password is kept in a private file of your user account — not in documents, and not shown again.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-1">
          {accounts.map((a) => (
            <div key={a.name} className="flex items-center gap-2 rounded-md border px-2 py-1.5 text-xs">
              <span className="font-medium">{a.name}</span>
              <span className="min-w-0 flex-1 truncate text-muted-foreground">
                {a.user} · {a.host}:{a.port} {a.hasPassword ? "· password stored" : ""}
              </span>
              <Button
                variant="ghost"
                size="sm"
                className="h-6 text-xs"
                onClick={() =>
                  setForm({
                    name: a.name, host: a.host, port: String(a.port), user: a.user, password: "",
                    smtpHost: a.smtpHost, smtpPort: a.smtpPort ? String(a.smtpPort) : "", address: a.address,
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
        <form
          className="grid grid-cols-[7rem_minmax(0,1fr)] items-center gap-2 text-xs"
          onSubmit={(e) => {
            e.preventDefault();
            void run("mail.account.save", {
              name: form.name,
              host: form.host,
              port: Number(form.port) || 993,
              user: form.user,
              smtpHost: form.smtpHost,
              smtpPort: Number(form.smtpPort) || 0,
              address: form.address,
              ...(form.password ? { password: form.password } : {}),
            });
          }}
        >
          {FIELDS.map(([key, label, placeholder, type]) => (
            <label key={key} className="contents">
              <span>{label}</span>
              <Input
                type={type}
                autoComplete="off"
                className="h-7 text-xs"
                placeholder={key === "password" && existing ? "leave empty to keep the stored password" : placeholder}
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
