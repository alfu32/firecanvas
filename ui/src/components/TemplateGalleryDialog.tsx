/**
 * Component template gallery (TASKS 6.8, D-012): a dialog listing the
 * backend's `component.templates` command results (script-runtime/templates
 * — blank, chart, table, kpi-card, data-panel, …). Picking one runs the
 * registry command `component.create(templateId)` which places a Scripted
 * entity prefilled with the fully-stubbed template script.
 *
 * Thin dispatch only (§8.1): the dialog holds no bespoke logic — placement
 * (world coords, computed from the live viewport center in App) and the
 * post-create refresh are injected by the caller.
 */

import { useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { ScrollArea } from "@/components/ui/scroll-area";
import { runCommand } from "@/ipc";

export interface TemplateGalleryProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /**
   * World-space point where the picked template's entity is placed
   * (App passes the viewport center).
   */
  placement: { x: number; y: number };
  onCommandRun: () => void;
}

/** One `component.templates` entry (src-tauri `TemplateInfo`). */
interface TemplateInfo {
  id: string;
  path: string;
}

/** Sensible default size per template id (mirrors backend 300×200 fallback). */
function sizeFor(id: string): { w: number; h: number } {
  if (id === "kpi-card") return { w: 220, h: 120 };
  if (id === "blank") return { w: 300, h: 200 };
  return { w: 360, h: 240 };
}

/** Human title from the file stem (data-panel → Data panel). */
function titleize(id: string): string {
  return id
    .split(/[-_]/)
    .map((w) => (w ? w[0].toUpperCase() + w.slice(1) : w))
    .join(" ");
}

export function TemplateGalleryDialog({ open, onOpenChange, placement, onCommandRun }: TemplateGalleryProps) {
  const [templates, setTemplates] = useState<TemplateInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  // (Re)load the template list whenever the dialog opens.
  useEffect(() => {
    if (!open) return;
    setError(null);
    runCommand("component.templates")
      .then((payload) => {
        const list = Array.isArray(payload)
          ? payload
          : (payload as { templates?: TemplateInfo[] })?.templates;
        setTemplates(Array.isArray(list) ? list : []);
      })
      .catch((err) => setError(String(err)));
  }, [open]);

  const pick = async (templateId: string) => {
    setBusy(templateId);
    try {
      const { w, h } = sizeFor(templateId);
      await runCommand("component.create", {
        templateId,
        x: placement.x,
        y: placement.y,
        w,
        h,
      });
      onOpenChange(false);
      onCommandRun();
    } catch (err) {
      console.error("component.create failed:", err);
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-lg p-0">
        <DialogHeader className="px-4 pt-4">
          <DialogTitle className="flex items-center gap-2">
            <Icon name="script" size={16} />
            Component templates
          </DialogTitle>
          <DialogDescription>
            Pick a template — it places a scripted component with a fully
            stubbed, commented script (D-012). Scripts are user-inspectable
            under <code className="font-mono text-[10px]">script-runtime/templates</code>.
          </DialogDescription>
        </DialogHeader>
        <div className="px-4 pb-4">
          <ScrollArea className="h-[46vh] pr-2">
            {templates === null && !error && (
              <div className="py-6 text-center text-sm text-muted-foreground">Loading…</div>
            )}
            {error && (
              <div
                role="alert"
                className="rounded-md border border-destructive/50 bg-destructive/10 px-3 py-2 text-xs text-destructive"
              >
                {error}
              </div>
            )}
            {templates !== null && !error && (
              <div className="grid grid-cols-2 gap-2">
                {templates.map((t) => (
                  <Button
                    key={t.id}
                    variant="outline"
                    disabled={busy !== null}
                    className="h-auto flex-col items-start gap-1 p-3 text-left"
                    onClick={() => void pick(t.id)}
                    title={t.path}
                  >
                    <span className="flex w-full items-center gap-2">
                      <Icon name="script" size={15} className="shrink-0 text-muted-foreground" />
                      <span className="text-xs font-medium">{titleize(t.id)}</span>
                      {busy === t.id && (
                        <Icon name="refresh" size={12} className="ml-auto animate-spin text-muted-foreground" />
                      )}
                    </span>
                    <span className="w-full truncate font-mono text-[10px] text-muted-foreground">
                      {t.id}
                    </span>
                  </Button>
                ))}
                {templates.length === 0 && (
                  <div className="col-span-2 py-6 text-center text-sm text-muted-foreground">
                    No templates found (script-runtime/templates missing or empty).
                  </div>
                )}
              </div>
            )}
          </ScrollArea>
        </div>
      </DialogContent>
    </Dialog>
  );
}
