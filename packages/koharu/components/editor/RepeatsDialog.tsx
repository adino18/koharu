'use client'

import { useQuery } from '@tanstack/react-query'
import { observeElementRect, useVirtualizer } from '@tanstack/react-virtual'
import { LoaderCircle } from 'lucide-react'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Choice } from '@/components/controls/Choice'
import { PageThumbnail } from '@/components/editor/PageRail'
import { send, useProject } from '@/lib/queries'
import { useKoharuStore, type PipelineScope } from '@/lib/store'
import { commands, type PageId, type Repeat } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import { Checkbox } from '@koharu/ui/components/checkbox'
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@koharu/ui/components/dialog'
import { ScrollArea } from '@koharu/ui/components/scroll-area'

/** Where the pages show what the marked area holds, such as a site's mark, to clear it from all of
 * them but the ones left out. */
export function RepeatsDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  const project = useProject().data
  const pages = project?.pages ?? []
  const selected = useKoharuStore((state) => state.selectedPages)
  const [scope, setScope] = useState<PipelineScope>('project')
  const [leftOut, setLeftOut] = useState<PageId[]>([])
  const searched = pages
    .map((page) => page.id)
    .filter((page) => scope === 'project' || selected.includes(page))
  // The marked area is the desktop's, so nothing found is kept for the next one.
  const { data: repeats, isPending: searching } = useQuery({
    queryKey: ['repeats', searched],
    queryFn: () => commands.findRepeats(searched),
    gcTime: 0,
  })
  // The least alike first, as those are the ones to look over.
  const found = pages
    .flatMap((page, index) => {
      const places = repeats?.filter((repeat) => repeat.page === page.id) ?? []
      return places.length > 0 ? [{ page, index, places, alike: alike(places) }] : []
    })
    .sort((a, b) => a.alike - b.alike)
  const cleared = found
    .filter(({ page }) => !leftOut.includes(page.id))
    .flatMap(({ places }) => places)

  const list = useRef<HTMLDivElement>(null)
  const rows = useVirtualizer({
    count: found.length,
    getScrollElement: () => list.current,
    getItemKey: (index) => found[index]?.page.id ?? index,
    estimateSize: () => 104,
    overscan: 4,
    initialRect: { width: 400, height: 384 },
    observeElementRect: (instance, callback) =>
      observeElementRect(instance, (rect) =>
        callback({ width: rect.width || 400, height: rect.height || 384 }),
      ),
  })

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className='sm:max-w-md'>
        <DialogHeader>
          <DialogTitle>{t('repeats.title')}</DialogTitle>
        </DialogHeader>
        <div className='flex min-h-7 items-center gap-2 text-[11px]'>
          <span role='status' className='flex min-w-0 flex-1 items-center gap-2'>
            {searching && (
              <LoaderCircle
                className='size-3.5 shrink-0 animate-spin text-primary motion-reduce:animate-none'
                aria-hidden='true'
              />
            )}
            {searching && t('repeats.searching')}
            {repeats === null && t('repeats.plain')}
            {repeats && t('repeats.found', { found: found.length, total: searched.length })}
          </span>
          <Choice
            size='sm'
            value={scope}
            choices={{
              project: t('inference.entireProject'),
              'selected-pages': t('inference.selectedPages'),
            }}
            label={t('inference.scope')}
            disabled={searching || selected.length === 0}
            className='h-7'
            onChange={setScope}
          />
        </div>
        {found.length > 0 && (
          <ScrollArea className='h-96' viewportRef={list}>
            <div className='relative w-full' style={{ height: rows.getTotalSize() }}>
              {rows.getVirtualItems().map((row) => {
                const item = found[row.index]
                if (!item) return null
                const { page, index, places, alike } = item
                const label = t('navigator.pageNumber', { number: index + 1 })
                return (
                  <label
                    key={row.key}
                    className='absolute top-0 left-0 flex h-26 w-full items-center gap-3 rounded-lg px-2 text-[11px] hover:bg-primary/10'
                    style={{ transform: `translateY(${row.start}px)` }}
                  >
                    <Checkbox
                      aria-label={label}
                      checked={!leftOut.includes(page.id)}
                      onCheckedChange={(checked) =>
                        setLeftOut((pages) =>
                          checked ? pages.filter((id) => id !== page.id) : [...pages, page.id],
                        )
                      }
                    />
                    <div
                      className='relative h-24 max-w-40 shrink-0'
                      style={{ aspectRatio: page.size.width / page.size.height }}
                    >
                      <PageThumbnail
                        page={page.id}
                        version={project?.revisions[page.id] ?? page.background?.file ?? ''}
                        label={label}
                      />
                      {places.map(({ rect }) => (
                        <span
                          key={`${rect.x} ${rect.y}`}
                          className='absolute border border-primary bg-primary/20'
                          style={{
                            left: `${(rect.x / page.size.width) * 100}%`,
                            top: `${(rect.y / page.size.height) * 100}%`,
                            width: `${(rect.width / page.size.width) * 100}%`,
                            height: `${(rect.height / page.size.height) * 100}%`,
                          }}
                        />
                      ))}
                    </div>
                    <span className='min-w-0 flex-1 truncate'>{label}</span>
                    <span className='shrink-0 text-muted-foreground tabular-nums'>
                      {t('repeats.match', { score: Math.round(alike * 100) })}
                    </span>
                  </label>
                )
              })}
            </div>
          </ScrollArea>
        )}
        <DialogFooter>
          <Button variant='outline' onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            disabled={cleared.length === 0}
            onClick={() => {
              send(commands.clearRepeats, cleared)
              onClose()
            }}
          >
            {t('repeats.clear')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** How alike the least certain of a page's places is. */
function alike(places: Repeat[]): number {
  return Math.min(...places.map(({ score }) => score ?? 0))
}
