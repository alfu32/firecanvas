/**
 * What opening a document did to its library boxes (D-064): which took the
 * current version, and which were changed and so left alone.
 */

import { useState } from "react";

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import type { LibraryState } from "@/types";

export const UPDATE_TITLE =
  "Replaces your changes to this box's script with the current library version (Undo brings them back)";

export function LibraryBar({ library, onUpdate }: { library?: LibraryState; onUpdate: (id: number) => void }) {
  const [closed, setClosed] = useState("");
  const { upgraded = [], left = [] } = library ?? {};
  // opening the same file again shows it again once the list differs
  const content = JSON.stringify([upgraded, left.map((c) => c.id)]);
  if ((!upgraded.length && !left.length) || closed === content) return null;
  return (
    <div role="status" className="max-h-32 overflow-y-auto border-b bg-sky-500/10 px-3 py-1 text-xs">
      <div className="flex items-center gap-2 py-0.5">
        <Icon name="library" size={14} className="shrink-0 text-sky-500" />
        <span className="min-w-0 flex-1 truncate" title={upgraded.join(", ")}>
          {upgraded.length
            ? `Updated to the current library: ${upgraded.join(", ")}`
            : "Some library boxes were changed and are left as they are"}
        </span>
        <Button variant="outline" size="sm" className="h-6 text-xs" onClick={() => setClosed(content)}>
          Dismiss
        </Button>
      </div>
      {left.map((copy) => (
        <div key={copy.id} className="flex items-center gap-2 py-0.5">
          <span className="min-w-0 flex-1 truncate pl-5">
            <b>{copy.name}</b> was changed: left as it is
          </span>
          <Button size="sm" className="h-6 text-xs" title={UPDATE_TITLE} onClick={() => onUpdate(copy.id)}>
            <Icon name="refresh" size={12} /> Update to latest
          </Button>
        </div>
      ))}
    </div>
  );
}
