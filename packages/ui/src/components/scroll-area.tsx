"use client"

import * as React from "react"
import { ScrollArea as ScrollAreaPrimitive } from "@base-ui/react/scroll-area"

import { cn } from "@koharu/ui/lib/utils"

function ScrollArea({
  className,
  children,
  viewportClassName,
  viewportRef,
  viewportRender,
  scrollbarClassName,
  thumbLabel,
  orientation = "vertical",
  ...props
}: ScrollAreaPrimitive.Root.Props & {
  viewportClassName?: string
  viewportRef?: React.Ref<React.ComponentRef<typeof ScrollAreaPrimitive.Viewport>>
  viewportRender?: ScrollAreaPrimitive.Viewport.Props["render"]
  scrollbarClassName?: string
  /** Shows over the horizontal scrollbar's thumb while it's dragged. */
  thumbLabel?: React.ReactNode
  orientation?: "vertical" | "horizontal" | "both"
}) {
  return (
    <ScrollAreaPrimitive.Root
      data-slot="scroll-area"
      className={cn("group/scroll-area relative", className)}
      {...props}
    >
      <ScrollAreaPrimitive.Viewport
        ref={viewportRef}
        render={viewportRender}
        data-slot="scroll-area-viewport"
        className={cn(
          "size-full rounded-[inherit] transition-[color,box-shadow] outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-1",
          viewportClassName
        )}
      >
        <ScrollAreaPrimitive.Content
          data-slot="scroll-area-content"
          style={
            orientation === "vertical"
              ? { minWidth: "100%", width: "100%" }
              : undefined
          }
        >
          {children}
        </ScrollAreaPrimitive.Content>
      </ScrollAreaPrimitive.Viewport>
      {orientation !== "horizontal" && (
        <ScrollBar className={scrollbarClassName} />
      )}
      {orientation !== "vertical" && (
        <ScrollBar
          orientation="horizontal"
          className={scrollbarClassName}
          thumbLabel={thumbLabel}
        />
      )}
      <ScrollAreaPrimitive.Corner />
    </ScrollAreaPrimitive.Root>
  )
}

function ScrollBar({
  className,
  thumbLabel,
  orientation = "vertical",
  ...props
}: ScrollAreaPrimitive.Scrollbar.Props & { thumbLabel?: React.ReactNode }) {
  return (
    <ScrollAreaPrimitive.Scrollbar
      data-slot="scroll-area-scrollbar"
      data-orientation={orientation}
      orientation={orientation}
      className={cn(
        "group/scrollbar pointer-events-none flex touch-none p-px opacity-0 transition-opacity duration-150 select-none group-hover/scroll-area:pointer-events-auto group-hover/scroll-area:opacity-100 data-hovering:pointer-events-auto data-hovering:opacity-100 data-scrolling:pointer-events-auto data-scrolling:opacity-100 data-horizontal:h-2.5 data-horizontal:flex-col data-horizontal:border-t data-horizontal:border-t-transparent data-vertical:h-full data-vertical:w-2.5 data-vertical:border-l data-vertical:border-l-transparent",
        className
      )}
      {...props}
    >
      <ScrollAreaPrimitive.Thumb
        data-slot="scroll-area-thumb"
        className="relative flex-1 rounded-full bg-border"
      >
        {thumbLabel !== undefined && (
          <span className="pointer-events-none absolute bottom-full left-1/2 mb-1 hidden -translate-x-1/2 rounded-md bg-foreground px-2 py-1 text-xs font-semibold text-background tabular-nums group-active/scrollbar:block">
            {thumbLabel}
          </span>
        )}
      </ScrollAreaPrimitive.Thumb>
    </ScrollAreaPrimitive.Scrollbar>
  )
}

export { ScrollArea, ScrollBar }
