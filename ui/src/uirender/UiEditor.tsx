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
import EditorWorker from "monaco-editor/esm/vs/editor/editor.worker?worker";
import TypeScriptWorker from "monaco-editor/esm/vs/language/typescript/ts.worker?worker";
import { useEffect, useState } from "react";

import type { ScriptProblem } from "@/uirender/problem";
import { scriptTypes, type ScriptInterface } from "@/uirender/scriptTypes";

// the injected script API, as the script runtime documents it
import scriptApi from "../../../script-runtime/firecanvas.d.ts?raw";

// Use the bundled monaco instead of the CDN loader (offline-safe).
loader.config({ monaco });

// language services (completion, hover, diagnostics) run in bundled workers
self.MonacoEnvironment = {
  getWorker: (_, label) => (label === "typescript" || label === "javascript" ? new TypeScriptWorker() : new EditorWorker()),
};

const typescript = monaco.languages.typescript;
for (const defaults of [typescript.typescriptDefaults, typescript.javascriptDefaults]) {
  defaults.setCompilerOptions({
    target: typescript.ScriptTarget.ES2020,
    module: typescript.ModuleKind.ESNext,
    moduleResolution: typescript.ModuleResolutionKind.NodeJs,
    // the script sandbox is not a browser: only the declared globals exist
    lib: ["es2020"],
    jsx: typescript.JsxEmit.Preserve,
    allowNonTsExtensions: true,
    strict: false,
  });
  defaults.addExtraLib(scriptApi, "file:///firecanvas.d.ts");
}

// The API's declarations need a model of their own for "go to definition" and
// "find references" to show them. This editor cannot switch files, so a jump
// into them opens the peek view instead.
const API = monaco.Uri.parse("file:///firecanvas.d.ts");
if (!monaco.editor.getModel(API)) monaco.editor.createModel(scriptApi, "typescript", API);
monaco.editor.registerEditorOpener({
  openCodeEditor(source, resource) {
    if (resource.toString() !== API.toString()) return false;
    source.trigger("goto", "editor.action.peekDefinition", {});
    return true;
  },
});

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
  /** The object's declared interface, for completion. */
  declares?: ScriptInterface;
  /** A run-time error to mark on its line. */
  problem?: ScriptProblem | null;
}

export function UiEditor(props: UiEditorProps) {
  const [model, setModel] = useState<monaco.editor.ITextModel | null>(null);
  const declared = props.declares ? scriptTypes(props.declares) : "";
  useEffect(() => {
    if (!declared) return;
    const lib = monaco.languages.typescript.typescriptDefaults.addExtraLib(declared, "file:///object-interface.d.ts");
    return () => lib.dispose();
  }, [declared]);
  useEffect(() => {
    if (!model || model.isDisposed()) return;
    const p = props.problem;
    const line = p ? Math.min(p.line, model.getLineCount()) : 0;
    monaco.editor.setModelMarkers(
      model,
      "script-run",
      p
        ? [{
            severity: monaco.MarkerSeverity.Error,
            message: p.message,
            source: "last run",
            startLineNumber: line,
            startColumn: Math.min(p.column, model.getLineMaxColumn(line)),
            endLineNumber: line,
            endColumn: model.getLineMaxColumn(line),
          }]
        : [],
    );
  }, [model, props.problem?.line, props.problem?.column, props.problem?.message]);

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
        // a .tsx model: component scripts use JSX
        path={props.language && props.language !== "typescript" ? undefined : "file:///object-script.tsx"}
        onMount={(editor) => {
          setModel(editor.getModel());
          editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, () =>
            editor.trigger("keyboard", "editor.action.triggerSuggest", {}),
          );
        }}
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
