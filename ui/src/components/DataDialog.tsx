/**
 * Data access (DESIGN §5.6): the databases kept in the document, its database
 * connections and the
 * permissions its scripts hold. Passwords are never typed here: a connection
 * stores a reference (`env:VARIABLE` or `file:/path`).
 */

import { useState } from "react";

import { Icon } from "@/components/Icon";
import { BrowseButton } from "@/components/PathProp";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { runCommand } from "@/ipc";
import type { ConnectionDef, DocumentDatabase, Grant } from "@/types";

const DRIVERS = ["Sqlite", "Postgres", "Mysql", "Mariadb", "Mssql", "H2"];

const EMPTY: ConnectionDef = { name: "", driver: "Sqlite", host: "", port: null, database: "", user: "", secret_ref: "" };

export function grantText(grant: Grant): string {
  if (grant.kind === "net") return `network access to ${grant.host}`;
  if (grant.kind === "database") return `database '${grant.name}'`;
  if (grant.kind === "key") return `API key '${grant.name}' for ${grant.host}`;
  if (grant.kind === "send") return `send mail from '${grant.account}' to ${grant.to}`;
  if (grant.kind === "mail") return `mail of '${grant.account}' (${grant.server})`;
  if (grant.kind === "ai") return `AI account '${grant.account}' at ${grant.endpoint}`;
  return `${grant.kind} files in ${grant.folder}`;
}

export function sizeText(bytes: number): string {
  if (bytes === 0) return "empty";
  return bytes < 1024 * 1024 ? `${Math.ceil(bytes / 1024)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

export function DataDialog({
  open,
  onOpenChange,
  connections,
  databases,
  granted,
  onChanged,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  connections: ConnectionDef[];
  databases: DocumentDatabase[];
  granted: Grant[];
  onChanged: () => void;
}) {
  /** The connection in the form; `replaces` = the saved name being edited. */
  const [form, setForm] = useState<ConnectionDef>(EMPTY);
  const [replaces, setReplaces] = useState<string | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const sqlite = form.driver === "Sqlite";
  const [newName, setNewName] = useState("");

  const run = (command: string, args: unknown, done?: string, after?: () => void) => {
    setMessage(null);
    void runCommand(command, args)
      .then(() => {
        after?.();
        if (done) setMessage({ ok: true, text: done });
        onChanged();
      })
      .catch((err) => setMessage({ ok: false, text: String(err) }));
  };
  const edit = (c: ConnectionDef | null) => {
    setForm(c ?? EMPTY);
    setReplaces(c?.name ?? null);
    setMessage(null);
  };
  const field = (
    label: string,
    key: "name" | "host" | "database" | "user" | "secret_ref",
    placeholder = "",
    browse?: React.ReactNode,
  ) => (
    <label className="flex items-center gap-2 text-xs">
      <span className="w-24 text-muted-foreground">{label}</span>
      <Input
        className="h-7 flex-1 font-mono text-xs"
        placeholder={placeholder}
        value={form[key]}
        onChange={(e) => setForm({ ...form, [key]: e.target.value })}
      />
      {browse}
    </label>
  );

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[85vh] max-w-xl grid-cols-[minmax(0,1fr)] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Icon name="database" size={16} /> Data access
          </DialogTitle>
          <DialogDescription>
            Connections are saved in the document, without passwords. Scripts use them by name with{" "}
            <code className="font-mono text-[11px]">db.query(name, sql, params)</code>.
          </DialogDescription>
        </DialogHeader>

        {message && (
          <p role="status" className={message.ok ? "text-xs text-emerald-500" : "text-xs text-destructive"}>
            {message.text}
          </p>
        )}

        <div className="flex flex-col gap-1.5 rounded-lg border p-3">
          <div className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Databases in this document
          </div>
          {databases.map((d) => (
            <div key={d.name} className="flex items-center gap-2 rounded border px-2 py-1 text-xs">
              <Icon name="database" size={13} />
              <span className="font-medium">{d.name}</span>
              <span className="min-w-0 flex-1 truncate text-[11px] text-muted-foreground">SQLite · {sizeText(d.bytes)}</span>
              <Button variant="ghost" size="icon-xs" aria-label={`Delete ${d.name}`} title="Delete with its data (Undo brings it back)" onClick={() => run("database.delete", { name: d.name })}>
                <Icon name="database-drop" size={13} />
              </Button>
            </div>
          ))}
          <form
            className="flex items-center gap-1.5"
            onSubmit={(e) => {
              e.preventDefault();
              run("database.create", { name: newName }, `'${newName.trim()}' created.`, () => setNewName(""));
            }}
          >
            <Input aria-label="New database name" className="h-7 flex-1 font-mono text-xs" placeholder="name, e.g. stock" value={newName} onChange={(e) => setNewName(e.target.value)} />
            <Button type="submit" size="sm" className="h-7 text-xs" disabled={!newName.trim()}>
              <Icon name="database-add" size={13} /> Create database
            </Button>
          </form>
          <p className="text-[11px] text-muted-foreground">
            A SQLite database kept inside the .fcx file, up to 4 MB, no permission needed. Changes are kept when the
            document is saved.{" "}
            <strong className="font-medium text-foreground">Whoever gets the file gets its data.</strong> Not available
            in exported web apps. Older FireCanvas versions drop it when they save.
          </p>
        </div>

        <div className="flex flex-col gap-1">
          {connections.length === 0 && <p className="text-xs text-muted-foreground">No connections yet.</p>}
          {connections.map((c) => (
            <div key={c.name} className="flex items-center gap-2 rounded border px-2 py-1 text-xs">
              <Icon name="database" size={13} />
              <span className="font-medium">{c.name}</span>
              <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-muted-foreground">
                {c.driver} · {c.driver === "Sqlite" ? c.database : `${c.user}@${c.host}/${c.database}`}
              </span>
              <Button variant="ghost" size="icon-xs" aria-label={`Test ${c.name}`} title="Test" onClick={() => run("connection.test", { name: c.name }, `'${c.name}' answers.`)}>
                <Icon name="database-test" size={13} />
              </Button>
              <Button variant="ghost" size="icon-xs" aria-label={`Edit ${c.name}`} title="Edit" onClick={() => edit(c)}>
                <Icon name="rename" size={13} />
              </Button>
              <Button variant="ghost" size="icon-xs" aria-label={`Delete ${c.name}`} title="Delete" onClick={() => run("connection.delete", { name: c.name }, undefined, () => edit(null))}>
                <Icon name="database-delete" size={13} />
              </Button>
            </div>
          ))}
        </div>

        <div className="flex flex-col gap-1.5 rounded-lg border p-3">
          <div className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            {replaces ? `Edit ${replaces}` : "New connection"}
          </div>
          {field("Name", "name", "sales")}
          <label className="flex items-center gap-2 text-xs">
            <span className="w-24 text-muted-foreground">Engine</span>
            <select
              className="h-7 flex-1 appearance-none rounded border bg-background px-2 text-xs text-foreground"
              value={form.driver}
              onChange={(e) => setForm({ ...form, driver: e.target.value })}
            >
              {DRIVERS.map((d) => (
                <option key={d}>{d}</option>
              ))}
            </select>
          </label>
          {!sqlite && field("Host", "host", "localhost")}
          {!sqlite && (
            <label className="flex items-center gap-2 text-xs">
              <span className="w-24 text-muted-foreground">Port</span>
              <Input
                className="h-7 flex-1 font-mono text-xs"
                type="number"
                placeholder="default"
                value={form.port ?? ""}
                onChange={(e) => setForm({ ...form, port: e.target.value ? Number(e.target.value) : null })}
              />
            </label>
          )}
          {field(
            sqlite ? "File" : "Database",
            "database",
            sqlite ? "data.sqlite (next to the document) or /path" : "",
            sqlite && (
              <BrowseButton
                target="file"
                extensions={["sqlite", "sqlite3", "db"]}
                current={form.database}
                onPick={(database) => setForm((f) => ({ ...f, database }))}
              />
            ),
          )}
          {!sqlite && field("User", "user")}
          {!sqlite &&
            field(
              "Password from",
              "secret_ref",
              "env:DB_PASSWORD or file:/path/to/secret",
              // only the file's path is stored, never what is in it
              <BrowseButton
                target="file"
                extensions={[]}
                current={form.secret_ref.replace(/^file:/, "")}
                onPick={(path) => setForm((f) => ({ ...f, secret_ref: `file:${path}` }))}
              />,
            )}
          <div className="flex gap-1.5">
            <Button size="sm" className="h-7 text-xs" onClick={() => run("connection.save", { connection: form, ...(replaces ? { replaces } : {}) }, "Saved.", () => setReplaces(form.name))}>
              <Icon name="database-save" size={13} /> Save
            </Button>
            <Button variant="outline" size="sm" className="h-7 text-xs" onClick={() => edit(null)}>
              <Icon name="database-add" size={13} /> New
            </Button>
          </div>
        </div>

        <div className="flex flex-col gap-1">
          <div className="text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
            Allowed for this document
          </div>
          {granted.length === 0 && <p className="text-xs text-muted-foreground">Nothing.</p>}
          {granted.map((grant) => (
            <div key={JSON.stringify(grant)} className="flex items-center gap-2 text-xs">
              <Icon name="shield" size={13} />
              <span className="min-w-0 flex-1 truncate">{grantText(grant)}</span>
              <Button variant="ghost" size="icon-xs" aria-label="Revoke" title="Revoke" onClick={() => run("permission.revoke", { grant })}>
                <Icon name="shield-minus" size={13} />
              </Button>
            </div>
          ))}
          <p className="text-[11px] text-muted-foreground">
            These permissions cover the injected fetch, fs and db APIs. Scripts are not sandboxed: only open
            documents whose scripts you trust.
          </p>
        </div>
      </DialogContent>
    </Dialog>
  );
}
