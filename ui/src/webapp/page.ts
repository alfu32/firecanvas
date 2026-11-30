/** The exported page: the data and the engine in one HTML file (D-049). */

import type { InstanceNode, Link, PrototypeSummary, Snapshot } from "../types";
import type { AppData } from "./engine";

const STYLE = `
*{box-sizing:border-box}
html,body{margin:0;height:100%;font:13px system-ui,sans-serif;color:#0f172a;background:#fff}
body{display:flex;flex-direction:column}
header{display:flex;gap:12px;align-items:center;padding:8px 12px;border-bottom:1px solid #e2e8f0}
header span{flex:1;color:#64748b}
button{font:inherit;padding:4px 10px;border:1px solid #cbd5e1;border-radius:6px;background:#f8fafc;cursor:pointer}
#view{flex:1;min-height:0;width:100%;touch-action:none;cursor:grab}
#panel{position:fixed;top:48px;right:8px;bottom:8px;width:min(340px,calc(100vw - 16px));overflow:auto;padding:12px;background:#fff;border:1px solid #cbd5e1;border-radius:10px;box-shadow:0 8px 30px #0002;display:flex;flex-direction:column;gap:8px}
#panel[hidden]{display:none}
#panel>*{flex-shrink:0}
#panel h2,#panel h3,#panel p{margin:0}
label{display:flex;flex-direction:column;gap:3px}
label>span:first-child{color:#475569}
input,textarea,select{font:inherit;padding:4px 6px;border:1px solid #cbd5e1;border-radius:6px;width:100%}
input[type=checkbox]{width:auto;align-self:flex-start}
.place{display:flex;flex-direction:column;gap:4px}
pre{margin:0;white-space:pre-wrap;word-break:break-word;font-size:11px;color:#475569}
`;

const escapeHtml = (text: string) => text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

/** What goes into the page: the drawing and its objects, no connections. */
export function appData(snapshot: Snapshot, prototypes: PrototypeSummary[], name: string): AppData {
  const doc = snapshot.document;
  return {
    id: `${name}-${Math.random().toString(36).slice(2, 8)}`,
    name,
    entities: doc.entities,
    instances: (doc.instances ?? []) as InstanceNode[],
    prototypes,
    links: (doc.links ?? []) as Link[],
  };
}

export function buildPage(data: AppData, runtime: string): string {
  // nothing inside the scripts may close them early
  const json = JSON.stringify(data).replace(/</g, "\\u003c");
  const code = runtime.replace(/<\/(script)/gi, "<\\/$1").replace(/<!--/g, "<\\!--");
  return [
    "<!doctype html>",
    '<html lang="en"><head><meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width,initial-scale=1">',
    `<title>${escapeHtml(data.name)}</title>`,
    `<style>${STYLE}</style></head><body>`,
    `<script id="fc-data" type="application/json">${json}</script>`,
    `<script>${code}</script>`,
    "</body></html>",
  ].join("\n");
}
