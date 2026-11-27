"use client"

import { GripVertical } from "lucide-react"

import { cn } from "@/lib/utils"
import * as ResizablePrimitive from "react-resizable-panels"

/**
 * Classic shadcn/ui Resizable built on react-resizable-panels v2 (stable
 * `PanelGroup`/`Panel`/`PanelResizeHandle` API). The main layout passes
 * `autoSaveId`, which persists sizes to localStorage — the side panel
 * remembers its size across restarts (DESIGN.md §4 interaction contract).
 */

function ResizablePanelGroup({
  className,
  ...props
}: React.ComponentProps<typeof ResizablePrimitive.PanelGroup>) {
  return (
    <ResizablePrimitive.PanelGroup
      data-slot="resizable-panel-group"
      className={cn(
        "flex h-full w-full data-[panel-group-direction=vertical]:flex-col",
        className
      )}
      {...props}
    />
  )
}

const ResizablePanel = ResizablePrimitive.Panel

function ResizableHandle({
  withHandle,
  className,
  ...props
}: React.ComponentProps<typeof ResizablePrimitive.PanelResizeHandle> & {
  withHandle?: boolean
}) {
  return (
    <ResizablePrimitive.PanelResizeHandle
      data-slot="resizable-handle"
      className={cn(
        "relative flex w-px items-center justify-center bg-border after:absolute after:inset-y-0 after:left-1/2 after:w-1.5 after:-translate-x-1/2 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring focus-visible:ring-offset-1 data-[resize-handle-active]:bg-ring [&[data-resize-handle-state=hover]>div]:bg-ring [&[data-resize-handle-state=drag]>div]:bg-ring",
        className
      )}
      {...props}
    >
      {withHandle && (
        <div className="z-10 flex h-6 w-2 shrink-0 items-center justify-center rounded-sm border bg-border">
          <GripVertical className="size-2.5" />
        </div>
      )}
    </ResizablePrimitive.PanelResizeHandle>
  )
}

export { ResizableHandle, ResizablePanel, ResizablePanelGroup }
