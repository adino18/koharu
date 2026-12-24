'use client'

import { experimental_streamedQuery as streamedQuery, useQuery } from '@tanstack/react-query'
import { observeElementRect, useVirtualizer } from '@tanstack/react-virtual'
import { LoaderCircle } from 'lucide-react'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Choice } from '@/components/controls/Choice'
import { PageThumbnail } from '@/components/editor/PageRail'
import { pagesNamed } from '@/lib/pageRange'
import { send, useProject } from '@/lib/queries'
import { useKoharuStore, type PipelineScope } from '@/lib/store'
import { commands, type PageId, type PageSummary, type Repeat } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import { Checkbox } from '@koharu/ui/components/checkbox'
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@koharu/ui/components/dialog'
import { Input } from '@koharu/ui/components/input'
import { ScrollArea } from '@koharu/ui/components/scroll-area'

/** A page the marked area was looked for on: its places there, and how alike the least certain is. */
interface Found {
  page: PageSummary
  index: number
  places: Repeat[]
  alike: number
}

type Group = 'recognised' | 'unrecognised'
type Row = { group: Group; items: Found[] } | Found

/** Where the pages show what the marked area holds, such as a site's mark, to clear it from those
 * ticked: near its own place on each, or anywhere. At its own place every page is listed, and one
 * the desktop doesn't recognise it on is ticked only by hand, as its place holds art there. */
export function RepeatsDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  const project = useProject().data
  const pages = project?.pages ?? []
  const selected = useKoharuStore((state) => state.selectedPages)
  const within = useKoharuStore((state) => state.repeatsWithin)
  const setWithin = useKoharuStore((state) => state.setRepeatsWithin)
  // Every page each time it opens, so a range typed for another mark isn't taken unnoticed.
  const [scope, setScope] = useState<PipelineScope | 'range'>('project')
  const [typed, setTyped] = useState('')
  // The range asked for with Enter or by leaving the field; none while another is typed.
  const [asked, setAsked] = useState<string | null>(null)
  // The pages ticked or unticked by hand, against what was recognised.
  const [changed, setChanged] = useState<ReadonlySet<PageId>>(new Set())

  const named = asked === null ? [] : pagesNamed(asked, pages.length)
  const searched = {
    project: pages,
    'selected-pages': pages.filter((page) => selected.includes(page.id)),
    range: (named ?? []).flatMap((index) => pages[index] ?? []),
  }[scope].map((page) => page.id)

  // The marked area is the desktop's, so nothing found is kept for the next one.
  const { data: telling, isPending: seeking } = useQuery({
    queryKey: ['repeats'],
    queryFn: () => commands.seekRepeats(),
    gcTime: 0,
  })
  // A page at a time, so closing the dialog, or looking elsewhere, stops the search.
  const search = useQuery({
    queryKey: ['repeats', within, searched],
    queryFn: streamedQuery({
      streamFn: async function* ({ signal }) {
        for (const page of searched) {
          if (signal.aborted) return
          yield await commands.findRepeats(page, within)
        }
      },
    }),
    enabled: telling !== undefined && (telling || within === 'place') && searched.length > 0,
    gcTime: 0,
  })
  const searching = seeking || search.isFetching
  const repeats = search.data?.flat() ?? []

  const byPage = Map.groupBy(repeats, (repeat) => repeat.page)
  const found = pages.flatMap((page, index): Found[] => {
    const places = byPage.get(page.id)
    if (!places) return []
    return [{ page, index, places, alike: Math.min(...places.map(({ score }) => score ?? 0)) }]
  })
  const recognised = found.filter(({ places }) => places.every((repeat) => repeat.recognised))
  const unrecognised = found.filter((item) => !recognised.includes(item))
  // The least alike first, as those are the ones to look over, once no more come between them.
  if (!searching) recognised.sort((a, b) => a.alike - b.alike)
  const groups: [Group, Found[]][] = [
    ['recognised', recognised],
    ['unrecognised', unrecognised],
  ]
  const ticked = (group: Group, { page }: Found) =>
    (group === 'recognised') !== changed.has(page.id)
  const tick = (group: Group, items: Found[], on: boolean) =>
    setChanged((before) => {
      const after = new Set(before)
      for (const { page } of items) {
        if (on === (group === 'recognised')) after.delete(page.id)
        else after.add(page.id)
      }
      return after
    })
  const cleared = groups.flatMap(([group, items]) =>
    items.filter((item) => ticked(group, item)).flatMap(({ places }) => places),
  )

  const lines = groups.flatMap(([group, items]): { group: Group; row: Row }[] =>
    items.length === 0
      ? []
      : [{ group, row: { group, items } }, ...items.map((row) => ({ group, row }))],
  )
  const list = useRef<HTMLDivElement>(null)
  const rows = useVirtualizer({
    count: lines.length,
    getScrollElement: () => list.current,
    getItemKey: (index) => {
      const row = lines[index]?.row
      return row ? ('page' in row ? row.page.id : row.group) : index
    },
    estimateSize: (index) => (lines[index] && 'page' in lines[index].row ? 104 : 32),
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
        <div className='flex flex-wrap items-center gap-2'>
          <Choice
            size='sm'
            value={within}
            choices={{ place: t('repeats.same'), page: t('repeats.anywhere') }}
            label={t('repeats.place')}
            className='h-7'
            onChange={(next) => {
              setWithin(next)
              setChanged(new Set())
            }}
          />
          <Choice
            size='sm'
            value={scope}
            choices={
              {
                project: t('inference.entireProject'),
                ...(selected.length > 0 && { 'selected-pages': t('inference.selectedPages') }),
                range: t('repeats.range'),
              } as Record<typeof scope, string>
            }
            label={t('inference.scope')}
            className='h-7'
            onChange={setScope}
          />
          {scope === 'range' && (
            <Input
              autoFocus
              value={typed}
              aria-label={t('repeats.range')}
              aria-invalid={named === null}
              aria-describedby='repeats-status'
              placeholder='1-50, 60, 72-'
              className='h-7 min-w-32 flex-1 text-[11px]'
              onChange={(event) => {
                setTyped(event.target.value)
                setAsked(null)
              }}
              onBlur={() => setAsked(typed.trim() ? typed : null)}
              onKeyDown={(event) => {
                if (event.key !== 'Enter' || event.nativeEvent.isComposing) return
                event.preventDefault()
                setAsked(typed)
              }}
            />
          )}
        </div>
        <div
          id='repeats-status'
          role='status'
          className='flex min-h-4 items-center gap-2 text-[11px] tabular-nums'
        >
          {scope === 'range' && named === null ? (
            <span className='text-destructive'>
              {t('repeats.badRange', { total: pages.length })}
            </span>
          ) : telling === false && within === 'page' ? (
            t('repeats.plain')
          ) : searched.length === 0 ? null : (
            <>
              {searching && (
                <LoaderCircle
                  className='size-3.5 shrink-0 animate-spin text-primary motion-reduce:animate-none'
                  aria-hidden='true'
                />
              )}
              {searching
                ? t('repeats.progress', { done: search.data?.length ?? 0, total: searched.length })
                : t('repeats.found', { found: recognised.length, total: searched.length })}
            </>
          )}
        </div>
        {lines.length > 0 && (
          <ScrollArea className='h-96' viewportRef={list}>
            <div className='relative w-full' style={{ height: rows.getTotalSize() }}>
              {rows.getVirtualItems().map((virtual) => {
                const line = lines[virtual.index]
                if (!line) return null
                const { group, row } = line
                const position = { transform: `translateY(${virtual.start}px)` }
                if (!('page' in row)) {
                  const on = row.items.filter((item) => ticked(group, item)).length
                  return (
                    <label
                      key={virtual.key}
                      className='absolute top-0 left-0 flex h-8 w-full items-center gap-3 px-2 text-[11px] font-medium'
                      style={position}
                    >
                      <Checkbox
                        aria-label={t(`repeats.${group}`)}
                        checked={on === row.items.length}
                        indeterminate={on > 0 && on < row.items.length}
                        // Pages still to come would miss it.
                        disabled={searching}
                        onCheckedChange={(checked) => tick(group, row.items, checked)}
                      />
                      <span className='min-w-0 flex-1 truncate'>{t(`repeats.${group}`)}</span>
                      <span className='shrink-0 text-muted-foreground tabular-nums'>
                        {on} / {row.items.length}
                      </span>
                    </label>
                  )
                }
                const { page, index, places, alike } = row
                const label = t('navigator.pageNumber', { number: index + 1 })
                return (
                  <label
                    key={virtual.key}
                    className='absolute top-0 left-0 flex h-26 w-full items-center gap-3 rounded-lg px-2 text-[11px] hover:bg-primary/10'
                    style={position}
                  >
                    <Checkbox
                      aria-label={label}
                      checked={ticked(group, row)}
                      onCheckedChange={(checked) => tick(group, [row], checked)}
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
                    {group === 'recognised' && (
                      <span className='shrink-0 text-muted-foreground tabular-nums'>
                        {t('repeats.match', { score: Math.round(alike * 100) })}
                      </span>
                    )}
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
            disabled={searching || cleared.length === 0}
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
