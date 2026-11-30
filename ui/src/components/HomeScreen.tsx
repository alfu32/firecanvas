/**
 * Home screen (#111, after the Craft apps): a sidebar back to the document and
 * to the file actions; New, recent files and samples in the main area.
 */

import type { UiAction } from "@/actions";
import { Icon } from "@/components/Icon";
import { age, type RecentFile } from "@/recent";
import { SAMPLE_GROUPS, type Sample } from "@/samples";

function Card({ icon, title, detail, onClick }: { icon: UiAction["icon"]; title: string; detail: string; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex w-72 items-center gap-3 rounded-lg border bg-card p-4 text-left hover:border-ring hover:bg-accent"
    >
      <Icon name={icon} size={28} className="shrink-0" />
      <span className="min-w-0">
        <span className="block text-sm font-medium">{title}</span>
        <span className="block text-xs text-muted-foreground">{detail}</span>
      </span>
    </button>
  );
}

export function HomeScreen({
  documentName,
  actions,
  recent,
  samples,
  error,
  onBack,
  onOpenRecent,
  onSample,
}: {
  documentName: string;
  /** The file actions of the title bar, by id. */
  actions: UiAction[];
  recent: RecentFile[];
  samples: Sample[];
  error: string | null;
  onBack: () => void;
  onOpenRecent: (path: string) => void;
  onSample: (sample: Sample) => void;
}) {
  const byId = (id: string) => actions.find((a) => a.id === id)!;
  return (
    <div className="flex min-h-0 flex-1" aria-label="Home">
      <nav className="flex w-60 shrink-0 flex-col gap-1 border-r bg-muted/40 p-3">
        <button type="button" onClick={onBack} className="flex justify-between rounded-md px-3 py-2 text-sm hover:bg-accent">
          <span className="truncate">‹ Back to {documentName}</span>
          <span className="text-xs text-muted-foreground">Esc</span>
        </button>
        <div className="my-1 border-t" />
        {["document.new", "document.open", "document.save", "document.saveAs", "document.export", "document.report", "document.exportApp"].map((id) => {
          const action = byId(id);
          return (
            <button key={id} type="button" onClick={action.run} className="flex items-center gap-3 rounded-md px-3 py-2 text-sm hover:bg-accent">
              <Icon name={action.icon} size={17} />
              {action.label}
            </button>
          );
        })}
      </nav>
      <main className="min-w-0 flex-1 overflow-y-auto px-10 py-8">
        <h1 className="text-2xl font-semibold">Start</h1>
        <p className="mt-1 text-sm text-muted-foreground">Create a drawing, open a recent file, or explore a sample.</p>
        {error && (
          <p role="alert" className="mt-3 text-sm text-destructive">
            {error}
          </p>
        )}
        <h2 className="mt-8 mb-3 text-sm font-semibold">New</h2>
        <div className="flex flex-wrap gap-3">
          <Card icon="new" title="Blank canvas" detail="An empty, infinite drawing" onClick={byId("document.new").run} />
          <Card icon="open" title="Open…" detail="A FireCanvas .fcx document" onClick={byId("document.open").run} />
        </div>
        <h2 className="mt-8 mb-3 text-sm font-semibold">Recent</h2>
        {recent.length === 0 ? (
          <p className="text-xs text-muted-foreground">Documents you open or save appear here.</p>
        ) : (
          <div className="flex flex-col gap-1.5">
            {recent.map((f) => (
              <button
                key={f.path}
                type="button"
                onClick={() => onOpenRecent(f.path)}
                className="flex items-center gap-4 rounded-lg border bg-card px-4 py-2.5 text-left hover:border-ring hover:bg-accent"
              >
                <Icon name="open" size={18} className="shrink-0" />
                <span className="w-56 shrink-0 truncate text-sm">{f.path.split(/[\\/]/).pop()}</span>
                <span className="min-w-0 flex-1 truncate font-mono text-xs text-muted-foreground">{f.path}</span>
                <span className="shrink-0 text-xs text-muted-foreground">{age(f.at)}</span>
              </button>
            ))}
          </div>
        )}
        <h2 className="mt-8 mb-1 text-sm font-semibold">Samples</h2>
        {SAMPLE_GROUPS.map((group) => (
          <section key={group}>
            <h3 className="mt-3 mb-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">{group}</h3>
            <div className="flex flex-wrap gap-3">
              {samples
                .filter((s) => s.group === group)
                .map((s) => (
                  <Card key={s.id} icon={s.icon} title={s.name} detail={s.description} onClick={() => onSample(s)} />
                ))}
            </div>
          </section>
        ))}
        <p className="mt-10 text-xs text-muted-foreground">Copyright © 2026 alfu32 / K3D0. All rights reserved.
          <br />
          Privacy notice: github.com/alfu32/firecanvas/blob/master/PRIVACY.md
        </p>
      </main>
    </div>
  );
}
