/**
 * A path (#142): typed by hand or picked with the system's own dialog. Picking
 * only writes the text; the permission prompts for reading and writing stay.
 */

import { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";

import { pickerOptions, type PathTarget } from "@/components/paths";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

export function BrowseButton({
  target,
  extensions,
  current,
  onPick,
}: {
  target: PathTarget;
  extensions: string[];
  current: string;
  onPick: (path: string) => void;
}) {
  const browse = async () => {
    const options = pickerOptions(target, extensions, current);
    const picked = target === "save-file" ? await save(options) : await open({ ...options, multiple: false });
    if (typeof picked === "string") onPick(picked);
  };
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      className="h-7 shrink-0 text-xs"
      onClick={() => void browse().catch((err) => console.error("file dialog failed:", err))}
    >
      Browse…
    </Button>
  );
}

export function PathProp({
  target,
  extensions,
  label,
  value,
  onCommit,
}: {
  target: PathTarget;
  extensions: string[];
  label: string;
  value: unknown;
  onCommit: (v: string) => void;
}) {
  const stored = typeof value === "string" ? value : "";
  const [text, setText] = useState(stored);
  useEffect(() => setText(stored), [stored]);
  return (
    <div className="flex min-w-0 items-center gap-1">
      <Input
        className="h-7 min-w-0 flex-1 px-2 text-xs"
        aria-label={label}
        title={text}
        spellCheck={false}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => text !== stored && onCommit(text)}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
      <BrowseButton target={target} extensions={extensions} current={text} onPick={onCommit} />
    </div>
  );
}
