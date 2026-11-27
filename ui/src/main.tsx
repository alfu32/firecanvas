/**
 * Entry point: injects the icon sprite (§4.1) and mounts the app.
 */

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "@/App";
import iconSvg from "@/assets/icons.svg?raw";
import "@/index.css";

// Inject the SVG sprite sheet once so <use href="#icon-…"> resolves (D-008).
const holder = document.createElement("div");
holder.setAttribute("aria-hidden", "true");
holder.style.cssText = "position:absolute;width:0;height:0;overflow:hidden";
holder.innerHTML = iconSvg;
document.body.prepend(holder);

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
