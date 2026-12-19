/**
 * Colours of the coloured icon style: one muted tone per kind of action, so
 * that colour says what a button is about. `index.css` defines the tones for
 * the light and dark themes.
 */

export type Tone = "file" | "draw" | "edit" | "remove" | "object" | "data" | "stream" | "shape" | "view";

const NAMES: Record<Exclude<Tone, "shape">, string[]> = {
  file: ["history-begin", "recapture", "history-clear", "history-end", "home", "new", "open", "save", "save-as", "export", "web-app", "report", "report-export", "undo", "redo", "revert", "download", "upload"],
  draw: ["layers", "hotspot", "place", "cursor", "rect", "ellipse", "line", "ink", "pen", "text", "pencil", "shapes"],
  edit: ["input", "output", "select-set", "adjust", "configure", "transform", "property", "property-add", "slot-value", "rename", "plus", "duplicate", "copy", "select-all", "to-front", "to-back", "link", "unlink", "drag", "crosshair"],
  remove: ["stop", "run-stop", "stop-selected", "stop-all", "delete-prototype", "delete-object", "database-delete", "database-drop", "shield-off", "shield-minus", "trash", "delete", "close", "x", "error"],
  object: ["component-add", "new-prototype", "library", "library-add", "prototype-list", "prototype-save", "tree", "add-child", "edit-exit", "play", "prototype", "prototype-new", "from-selection", "edit-in-place", "explode", "script", "components", "run-selected", "run-all", "run-play"],
  data: ["database-save", "mail", "mail-list", "mail-save", "mail-delete", "ai", "ai-list", "ai-save", "ai-delete", "api-key", "mail-signin", "picture-insert", "api-key-list", "api-key-save", "api-key-delete", "database-test", "database-add", "shield-check", "screenshot", "database", "key", "shield", "refresh", "table", "image"],
  stream: [
    "interval", "switch", "push-button", "map", "filter", "scan", "take", "skip", "distinct", "pairwise", "buffer",
    "delay", "debounce", "throttle", "duplicate", "log", "merge", "zip", "combine-latest",
  ].map((key) => `shape-${key}`),
  view: ["zoom-in", "zoom-out", "zoom-reset", "grid", "panel", "sun", "moon", "monitor", "command", "eye", "palette", "coffee", "window-minimize", "window-maximize", "window-restore", "window-close"],
};

const TONES = new Map<string, Tone>(
  Object.entries(NAMES).flatMap(([tone, names]) => names.map((name) => [name, tone as Tone] as const)),
);

/** Built-ins about data, among the shapes. */
const DATA_SHAPES = /^shape-(stat-card|bar-chart|line-chart|pie-chart|gauge|readout|table(-.*)?|csv-json|json-.*|text-panel|location|fuel-prices|clock|slider|ai-agent|email|send-email|report|.*source)$/;

export function toneOf(name: string): Tone | undefined {
  const tone = TONES.get(name);
  if (tone) return tone;
  if (!name.startsWith("shape-")) return undefined;
  return DATA_SHAPES.test(name) ? "data" : "shape";
}
