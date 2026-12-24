'use client'

import { observeElementRect, useVirtualizer } from '@tanstack/react-virtual'
import { useEffect, useEffectEvent, useLayoutEffect, useRef, type WheelEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { PageThumbnail } from '@/components/editor/PageRail'
import { useProject } from '@/lib/queries'
import type { PageId } from '@koharu/ipc/protocol'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { cn } from '@koharu/ui/lib/utils'

/** The project's pages in a row to skim through, as Lightroom's filmstrip: the wheel scrolls it
 * sideways, its scrollbar names the page it's dragged to, and a click shows a page. */
export function Filmstrip({
  shown,
  rtl = false,
  onShow,
}: {
  /** The page shown, and in a spread the one beside it. */
  shown: PageId[]
  /** Whether the first page is the rightmost, as Japanese manga reads. */
  rtl?: boolean
  /** Shows the page at an index. */
  onShow: (index: number) => void
}) {
  const { t } = useTranslation()
  const project = useProject().data
  const list = useRef<HTMLDivElement>(null)
  const pages = project?.pages.map((page, index) => ({ page, index })) ?? []
  const placed = rtl ? pages.toReversed() : pages
  const virtualizer = useVirtualizer({
    horizontal: true,
    count: placed.length,
    getScrollElement: () => list.current,
    getItemKey: (index) => placed[index]?.page.id ?? index,
    estimateSize: () => 56,
    gap: 2,
    paddingStart: 6,
    paddingEnd: 6,
    // The page shown comes into view with the ones beside it.
    scrollPaddingStart: 64,
    scrollPaddingEnd: 64,
    overscan: 4,
    initialRect: { width: 600, height: 96 },
    observeElementRect: (instance, callback) =>
      observeElementRect(instance, (rect) =>
        callback({ width: rect.width || 600, height: rect.height || 96 }),
      ),
  })
  const [first] = shown
  const position = placed.findIndex(({ page }) => page.id === first)
  const scroll = useEffectEvent(() => virtualizer.scrollToIndex(position))
  const listed = position >= 0
  useEffect(() => {
    if (listed) scroll()
  }, [first, listed])

  // Right to left, pages added at the end come in at the left, as a chapter loads, and those in view
  // stay there.
  const total = virtualizer.getTotalSize()
  const before = useRef(total)
  useLayoutEffect(() => {
    if (rtl) list.current?.scrollBy({ left: total - before.current })
    before.current = total
  }, [rtl, total])

  const wheel = ({ deltaX, deltaY, ctrlKey }: WheelEvent) => {
    // A pinch comes as a wheel with Ctrl, and a sideways wheel scrolls on its own.
    if (ctrlKey || Math.abs(deltaY) <= Math.abs(deltaX)) return
    list.current?.scrollBy({ left: rtl ? -deltaY : deltaY })
  }
  // The page over the scrollbar's thumb: the leftmost at one end, the rightmost at the other.
  const reach = total - (virtualizer.scrollRect?.width ?? 0)
  const scrolled = reach > 0 ? Math.min((virtualizer.scrollOffset ?? 0) / reach, 1) : 0
  const over = placed[Math.round(scrolled * (placed.length - 1))]

  return (
    <ScrollArea
      orientation='horizontal'
      className='h-24 shrink-0 border-t border-border/80 bg-[var(--surface-toolbar)]'
      viewportRef={list}
      scrollbarClassName='pointer-events-auto opacity-100'
      thumbLabel={over && over.index + 1}
      onWheel={wheel}
    >
      <div className='relative h-20' style={{ width: total }}>
        {virtualizer.getVirtualItems().map((item) => {
          const entry = placed[item.index]
          if (!entry) return null
          const { page, index } = entry
          const name = t('navigator.pageNumber', { number: index + 1 })
          const current = shown.includes(page.id)
          return (
            <button
              key={item.key}
              type='button'
              aria-label={name}
              aria-current={current ? 'page' : undefined}
              className={cn(
                'absolute top-0.5 left-0 grid w-14 cursor-default justify-items-center gap-0.5 rounded-lg pt-1 text-[9px] leading-3 text-muted-foreground tabular-nums outline-none focus-visible:ring-2 focus-visible:ring-ring/50',
                current
                  ? 'bg-primary/15 font-semibold text-foreground'
                  : 'hover:bg-foreground/[0.045]',
              )}
              style={{ transform: `translateX(${item.start}px)` }}
              onClick={() => onShow(index)}
            >
              <span className='grid h-16 w-12 place-items-center overflow-hidden rounded-md bg-[var(--surface-well)]'>
                {page.background && (
                  <PageThumbnail
                    page={page.id}
                    version={project?.revisions[page.id] ?? page.background.file}
                    label={name}
                    passing={virtualizer.isScrolling}
                  />
                )}
              </span>
              {index + 1}
            </button>
          )
        })}
      </div>
    </ScrollArea>
  )
}
