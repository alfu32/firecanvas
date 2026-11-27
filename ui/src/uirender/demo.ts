/**
 * Sample UiNode tree exercising the built-in registry entries (including the
 * privileged `editor`). Used by the inspector's "Component UI" tab to prove
 * the D-014/D-015 pipeline end-to-end; in M6 the same shape arrives from
 * script JSX via the Bun sidecar.
 */

import type { UiNode } from "./types";

export const DEMO_UI_TREE: UiNode[] = [
  {
    type: "panel",
    props: { title: "demo component ui" },
    children: [
      {
        type: "select",
        props: {
          key: "region",
          label: "Region",
          options: ["North", "South", "East", "West"],
          value: "North",
        },
      },
      {
        type: "slider",
        props: { key: "threshold", label: "Threshold", min: 0, max: 100, value: 40 },
      },
      {
        type: "text-input",
        props: { key: "title", label: "Title", value: "", placeholder: "Chart title…" },
      },
      {
        type: "button",
        props: { key: "refresh", label: "Refresh", icon: "refresh" },
      },
    ],
  },
  {
    type: "editor",
    props: {
      key: "script",
      value: "// privileged 'editor' entry — the app's real Monaco editor\nfunction onCreate(args) {\n  return canvas.rect(0, 0, 120, 80);\n}\n",
      language: "typescript",
      height: 180,
    },
  },
];
