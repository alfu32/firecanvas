/**
 * Monaco wrapper — the privileged `editor` registry entry (D-014).
 *
 * Monaco is bundled locally (`loader.config({ monaco })`) rather than loaded
 * from a CDN so the Tauri app works offline. As a *privileged* component it
 * is exposed to script panels through the same registry as everything else —
 * but only because it is registered here, once, by the app itself.
 */

import Editor, { loader } from "@monaco-editor/react";
import * as monaco from "monaco-editor";
import { useEffect } from "react";

// Use the bundled monaco instead of the CDN loader (offline-safe).
loader.config({ monaco });

// Monaco's paste keybinding reads the clipboard through an API the desktop
// webview refuses (it pasted nothing). Unbinding it lets the key reach the
// browser, whose native paste event Monaco handles.
for (const keybinding of [
  monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyV,
  monaco.KeyMod.Shift | monaco.KeyCode.Insert,
]) {
  monaco.editor.addKeybindingRule({ keybinding, command: "-editor.action.clipboardPasteAction" });
}

export interface UiEditorProps {
  value?: string;
  /** Monaco language id ("typescript" | "javascript" | …). */
  language?: string;
  /** Editor height in px, or a CSS size like "100%" (default 240). */
  height?: number | string;
  readOnly?: boolean;
  onChange?: (value: string) => void;
}

export function UiEditor(props: UiEditorProps) {
  useEffect(() => {
    // Dark-first app theme (D-015): define once, harmless if repeated.
    monaco.editor.defineTheme("firecanvas-dark", {
      base: "vs-dark",
      inherit: true,
      rules: [],
      colors: {
        "editor.background": "#18181b",
      },
    });
  }, []);

  return (
    <div
      className="overflow-hidden rounded-md border border-border"
      // a percentage height resolves against this wrapper, so it needs one too
      style={typeof props.height === "string" ? { height: props.height } : undefined}
    >
      <Editor
        height={props.height ?? 240}
        language={props.language ?? "typescript"}
        value={props.value}
        theme="firecanvas-dark"
        onChange={(v) => props.onChange?.(v ?? "")}
        options={{
          readOnly: props.readOnly ?? false,
          minimap: { enabled: true },
          fontSize: 12,
          lineNumbers: "on",
          scrollBeyondLastLine: false,
          automaticLayout: true,
          // its paste controller drops text in WebKit webviews (the clipboard
          // lists no types there); the plain paste handler works
          pasteAs: { enabled: false },
        }}
      />
    </div>
  );
}
