/**
 * Pending script permissions (DESIGN §5.6): nothing a document's scripts ask
 * for happens until it is allowed here.
 */

import { Icon } from "@/components/Icon";
import { Button } from "@/components/ui/button";
import type { PermissionRequest } from "@/types";

export function PermissionBar({
  requests,
  onAnswer,
}: {
  requests: PermissionRequest[];
  onAnswer: (command: "permission.grant" | "permission.deny", request: PermissionRequest) => void;
}) {
  if (requests.length === 0) return null;
  return (
    <div role="alert" className="max-h-32 overflow-y-auto border-b bg-amber-500/10 px-3 py-1">
      {requests.map((request) => (
        <div key={JSON.stringify(request.grant)} className="flex items-center gap-2 py-0.5 text-xs">
          <Icon name="shield" size={14} className="shrink-0 text-amber-500" />
          <span className="min-w-0 flex-1 truncate" title={request.label}>
            A script in this document asks for <b>{request.label}</b>
          </span>
          <Button size="sm" className="h-6 text-xs" onClick={() => onAnswer("permission.grant", request)}>
            <Icon name="shield-check" size={12} /> Allow
          </Button>
          <Button variant="outline" size="sm" className="h-6 text-xs" onClick={() => onAnswer("permission.deny", request)}>
            <Icon name="shield-off" size={12} /> Deny
          </Button>
        </div>
      ))}
    </div>
  );
}
