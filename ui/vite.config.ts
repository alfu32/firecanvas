import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import path from "node:path";
import { fileURLToPath } from "node:url";

const dirname = path.dirname(fileURLToPath(import.meta.url));

// FireCanvas webview front-end. The Tauri dev server proxies nothing —
// all backend access goes through the Tauri IPC (`invoke`).
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(dirname, "./src"),
    },
  },
  // Prevent vite from obscuring rust errors (tauri recommendation).
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // the editor imports the script API declarations from the runtime
    fs: { allow: [dirname, path.resolve(dirname, "../script-runtime/firecanvas.d.ts")] },
  },
  build: {
    // Monaco is large; keep chunks readable.
    chunkSizeWarningLimit: 4000,
  },
});
