/**
 * App theme (user requirement 2025-11-26): the APP theme (dark / light /
 * system) is a user setting; the CANVAS is always white regardless (see
 * `CanvasView` — `CANVAS_BG`). Persisted in localStorage; `system` follows
 * the OS `prefers-color-scheme` live.
 */

export type AppTheme = "dark" | "light" | "system";

const STORAGE_KEY = "firecanvas.theme";
const DEFAULT_THEME: AppTheme = "dark";

export function loadTheme(): AppTheme {
  const v = localStorage.getItem(STORAGE_KEY);
  return v === "dark" || v === "light" || v === "system" ? v : DEFAULT_THEME;
}

export function saveTheme(theme: AppTheme): void {
  localStorage.setItem(STORAGE_KEY, theme);
}

/** Resolve `system` against the OS preference. */
function resolved(theme: AppTheme): "dark" | "light" {
  if (theme !== "system") return theme;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

/**
 * Apply the theme to the document (`dark` class on <html>, shadcn variant)
 * and, when `theme` is `system`, keep following the OS preference live.
 *
 * @returns a cleanup function detaching the media-query listener.
 */
export function applyTheme(theme: AppTheme): () => void {
  const root = document.documentElement;
  const apply = () => root.classList.toggle("dark", resolved(theme) === "dark");
  apply();

  const mq = window.matchMedia("(prefers-color-scheme: dark)");
  mq.addEventListener("change", apply);
  return () => mq.removeEventListener("change", apply);
}

/** Icon + label for the toolbar cycle button. */
export function themeToggleMeta(theme: AppTheme): { next: AppTheme; label: string } {
  const order: AppTheme[] = ["dark", "light", "system"];
  const i = order.indexOf(theme);
  const next = order[(i + 1) % order.length];
  return {
    next,
    label: next === "dark" ? "Theme: dark" : next === "light" ? "Theme: light" : "Theme: system",
  };
}
