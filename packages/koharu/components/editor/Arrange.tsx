'use client'

import {
  BringToFront,
  ChevronDown,
  ChevronsDown,
  ChevronsUp,
  ChevronUp,
  ListOrdered,
} from 'lucide-react'
import { useId, useMemo } from 'react'
import { useTranslation } from 'react-i18next'

import { ContextBar } from '@/components/editor/ContextBar'
import {
  displayedLayers,
  layerIcon,
  localizedLayerName,
  ownLayerName,
} from '@/components/editor/LayersPanel'
import { useBlurred } from '@/lib/blur'
import { arrangeable, arranges, findLayer, passedBy } from '@/lib/document'
import { send, useArrangement, usePage } from '@/lib/queries'
import { arrange } from '@/lib/scene'
import { useKeyboard } from '@/lib/shortcuts'
import { selectionTools, useKoharuStore } from '@/lib/store'
import type { LayerId } from '@koharu/ipc/protocol'
import { Popover, PopoverContent, PopoverTrigger } from '@koharu/ui/components/popover'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { Tooltip, TooltipContent, TooltipTrigger } from '@koharu/ui/components/tooltip'
import { cn } from '@koharu/ui/lib/utils'

const icons = {
  bringToFront: ChevronsUp,
  bringForward: ChevronUp,
  sendBackward: ChevronDown,
  sendToBack: ChevronsDown,
}

/** Arrange in a bar of its own, beside a selected layer that isn't a text: an image, a raster, a
 * shape, or one that holds others. A text has it in its type bar. */
export function ArrangeBar() {
  const { t } = useTranslation()
  const page = usePage().data
  const selected = useKoharuStore((state) => state.selectedLayers)
  const bounds = useKoharuStore((state) => state.selectionBounds)
  const tool = useKoharuStore((state) => state.tool)
  const layer = arrangeable(page?.layers ?? [], selected)
  const kind = layer && findLayer(page?.layers ?? [], layer)?.layer.kind
  if (!layer || kind === 'text' || kind === 'block') return null
  if (!bounds || !selectionTools.includes(tool)) return null
  return (
    <ContextBar bounds={bounds} aria-label={t('arrange.title')}>
      <ArrangeButton key={layer} layer={layer} labelled />
    </ContextBar>
  )
}

/** Opens what `layer` overlaps, to put it in front of or behind any of it. */
export function ArrangeButton({
  layer,
  labelled = false,
}: {
  /** None while the selection isn't one layer. */
  layer: LayerId | null
  /** Whether it shows its name beside its icon, as in a bar with nothing else. */
  labelled?: boolean
}) {
  const { t } = useTranslation()
  const label = t('arrange.title')
  return (
    <Popover>
      <Tooltip>
        <TooltipTrigger
          render={
            <PopoverTrigger
              aria-label={label}
              disabled={!layer}
              className={cn(
                'flex h-6 min-w-6 shrink-0 items-center justify-center gap-1.5 rounded-md border border-input bg-background text-[11px] text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-40',
                labelled && 'px-2 text-foreground',
              )}
            />
          }
        >
          <BringToFront className='size-3.5' />
          {labelled && label}
        </TooltipTrigger>
        {!labelled && <TooltipContent>{label}</TooltipContent>}
      </Tooltip>
      {/* Clear of the bar, whose padding lies between it and the button. */}
      <PopoverContent
        aria-label={label}
        sideOffset={13}
        className='w-72 gap-0 border-border bg-[var(--surface-floating)] p-1 text-[11px] shadow-[var(--shadow-toolrail)]'
      >
        {layer && <Arranging layer={layer} />}
      </PopoverContent>
    </Popover>
  )
}

/** The four commands, and under them `layer` among what it overlaps, front to back, each with the
 * way it isn't passed yet. It stays open, so each click shows there and on the page. */
function Arranging({ layer }: { layer: LayerId }) {
  const { t } = useTranslation()
  const keyboard = useKeyboard()
  const note = useId()
  const page = usePage().data
  const pageBlurred = useBlurred(page?.id)
  const arrangement = useArrangement(layer).data
  const rows = useMemo(() => displayedLayers(page?.layers ?? []), [page])
  const passed = passedBy(arrangement, layer)
  const listed = arrangement?.layers ?? []
  const own = listed.findIndex((over) => over.layer === layer)
  const reorders = passed.bringToFront.concat(passed.sendToBack).some((over) => over.reorders)
  // Said before the move is made, on what makes it, and explained once below.
  const mark = (reorders: boolean) =>
    reorders && <ListOrdered aria-hidden='true' className='size-3 shrink-0 text-amber-500' />

  return (
    <>
      {arranges.map((command) => {
        const Icon = icons[command]
        const reorders = passed[command].some((over) => over.reorders)
        return (
          <button
            key={command}
            type='button'
            disabled={passed[command].length === 0}
            aria-describedby={reorders ? note : undefined}
            className='flex h-7 shrink-0 items-center gap-2 rounded-lg px-2 text-left outline-none hover:bg-foreground/[0.06] focus-visible:bg-foreground/[0.06] disabled:pointer-events-none disabled:opacity-40'
            onClick={() => send(arrange, layer, command)}
          >
            <Icon className='size-3.5 shrink-0 text-muted-foreground' />
            <span className='min-w-0 truncate'>{t(`arrange.${command}`)}</span>
            {mark(reorders)}
            <span className='ml-auto shrink-0 pl-2 text-[10px] text-muted-foreground'>
              {keyboard.label(command)}
            </span>
          </button>
        )
      })}
      <div className='mx-1 my-1 h-px shrink-0 bg-border' />
      {arrangement && listed.length < 2 ? (
        <p className='px-2 py-1.5 text-muted-foreground'>{t('arrange.alone')}</p>
      ) : (
        <ScrollArea viewportClassName='max-h-52'>
          <ul aria-label={t('arrange.overlapping')}>
            {listed.map((over, at) => {
              const index = rows.findIndex(({ placed }) => placed.layer.id === over.layer)
              const found = rows[index]?.placed.layer
              // The page is read apart from what overlaps on it.
              if (!found) return null
              const Icon = layerIcon(found)
              const name = localizedLayerName(found, index, t)
              const blurred = pageBlurred && ownLayerName(found) !== ''
              const way = at < own ? 'inFrontOf' : 'behind'
              return (
                <li
                  key={over.layer}
                  aria-current={at === own}
                  className='flex h-7 items-center gap-1.5 rounded-lg px-2 aria-[current=true]:bg-accent aria-[current=true]:font-medium'
                >
                  <Icon className='size-3.5 shrink-0 text-muted-foreground' />
                  <span
                    className={cn('min-w-0 flex-1 truncate', blurred && 'blurred')}
                    title={blurred ? undefined : name}
                  >
                    {name}
                  </span>
                  {at !== own && !arrangement?.locked && (
                    <button
                      type='button'
                      aria-label={t(`arrange.${way}Named`, { name })}
                      aria-describedby={over.reorders ? note : undefined}
                      className='flex h-5 shrink-0 items-center gap-1 rounded-md px-1.5 text-[10px] text-primary outline-none hover:bg-primary/10 focus-visible:ring-2 focus-visible:ring-ring/50'
                      onClick={() =>
                        send(
                          arrange,
                          layer,
                          at < own ? { inFrontOf: over.layer } : { behind: over.layer },
                        )
                      }
                    >
                      {mark(over.reorders)}
                      {t(`arrange.${way}`)}
                    </button>
                  )}
                </li>
              )
            })}
          </ul>
        </ScrollArea>
      )}
      {arrangement?.locked && (
        <p className='px-2 py-1.5 text-muted-foreground'>{t('arrange.locked')}</p>
      )}
      {reorders && (
        <p
          id={note}
          className='flex items-start gap-1.5 px-2 pt-1.5 pb-1 text-[10px] leading-4 text-muted-foreground'
        >
          <span className='mt-0.5'>{mark(true)}</span>
          {t('arrange.reorders')}
        </p>
      )}
    </>
  )
}
