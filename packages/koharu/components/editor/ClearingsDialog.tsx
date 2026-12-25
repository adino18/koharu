'use client'

import { useMutation, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'

import { PageChoice, usePageChoice } from '@/components/editor/PageChoice'
import { clearingsKey, describePages } from '@/lib/clearings'
import { usePicture } from '@/lib/picture'
import { useProject } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type ListedClearing, type PageId } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from '@koharu/ui/components/dialog'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { cn } from '@koharu/ui/lib/utils'

/** The project's clearings of repeated content, the latest first, each with what it cleared, when,
 * and on which of the pages chosen, to put back there. */
export function ClearingsDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  const total = useProject().data?.pages.length ?? 0
  const choice = usePageChoice()
  const { data: clearings } = useQuery({
    queryKey: clearingsKey,
    queryFn: () => commands.listClearings(),
    gcTime: 0,
  })
  const restoring = useMutation({
    mutationFn: (clearing: ListedClearing) =>
      commands.restoreClearing(clearing.id, choice.scope === 'project' ? null : choice.chosen),
  })
  const left = restoring.data ?? []
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className='sm:max-w-lg'>
        <DialogHeader>
          <DialogTitle>{t('clearings.title')}</DialogTitle>
        </DialogHeader>
        {clearings && clearings.length > 0 && (
          <div className='grid gap-2'>
            <div className='flex flex-wrap items-center gap-2'>
              <PageChoice choice={choice} describedBy='clearings-range' />
            </div>
            {choice.scope === 'range' && choice.chosen.length === 0 && (
              <p
                id='clearings-range'
                role='status'
                className={`text-[11px] ${choice.invalid ? 'text-destructive' : 'text-muted-foreground'}`}
              >
                {t('repeats.badRange', { total })}
              </p>
            )}
          </div>
        )}
        {left.length > 0 && (
          <p role='status' className='text-[11px]'>
            {t('clearings.locked')}
            <span className='block text-muted-foreground tabular-nums'>{describePages(left)}</span>
          </p>
        )}
        {clearings?.length === 0 && (
          <p className='py-6 text-center text-[11px] text-muted-foreground'>
            {t('clearings.empty')}
          </p>
        )}
        {clearings && clearings.length > 0 && (
          <ScrollArea viewportClassName='max-h-96'>
            <ul>
              {clearings.map((clearing) => (
                <ClearingRow
                  key={clearing.id}
                  clearing={clearing}
                  pages={clearing.pages.filter((page) => choice.chosen.includes(page))}
                  restoring={restoring.isPending}
                  onRestore={() => restoring.mutate(clearing)}
                />
              ))}
            </ul>
          </ScrollArea>
        )}
      </DialogContent>
    </Dialog>
  )
}

function ClearingRow({
  clearing,
  pages,
  restoring,
  onRestore,
}: {
  clearing: ListedClearing
  /** Those chosen that it's on. */
  pages: PageId[]
  restoring: boolean
  onRestore: () => void
}) {
  const { t, i18n } = useTranslation()
  const { data } = useQuery({
    queryKey: ['clearing-picture', clearing.id],
    queryFn: async () => new Uint8Array(await commands.getClearingPicture(clearing.id)),
    gcTime: 0,
    // The row says what it is without one.
    meta: { shown: true },
  })
  const picture = usePicture(data)
  const blurred = useKoharuStore(
    ({ blur: { on, except } }) => on || pages.some((page) => except.includes(page)),
  )
  const time = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' })
  const when = time.format(clearing.at)
  const where = pages.length > 0 ? describePages(pages) : t('clearings.none')
  return (
    <li className='flex items-center gap-3 rounded-lg px-2 py-1.5 text-[11px]'>
      <div className='grid h-12 w-28 shrink-0 place-items-center overflow-hidden rounded-md border border-border bg-muted'>
        {picture && (
          <img
            src={picture}
            alt=''
            className={cn('max-h-full max-w-full object-contain', blurred && 'blurred-picture')}
          />
        )}
      </div>
      <div className='min-w-0 flex-1'>
        <p className='truncate'>{when}</p>
        <p className='truncate text-muted-foreground tabular-nums' title={where}>
          {where}
        </p>
      </div>
      <Button
        size='sm'
        variant='outline'
        className='h-7 text-[11px]'
        aria-label={`${t('clearings.restore')}, ${when}`}
        disabled={restoring || pages.length === 0}
        onClick={onRestore}
      >
        {t('clearings.restore')}
      </Button>
    </li>
  )
}
