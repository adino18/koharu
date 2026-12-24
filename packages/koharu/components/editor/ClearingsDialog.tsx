'use client'

import { useMutation, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'

import { clearingsKey, describePages } from '@/lib/clearings'
import { usePicture } from '@/lib/picture'
import { commands, type ListedClearing, type PageId } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from '@koharu/ui/components/dialog'
import { ScrollArea } from '@koharu/ui/components/scroll-area'

/** The project's clearings of repeated content, the latest first, each with what it cleared, when,
 * and where, to put back on `pages`, or on all of its pages. */
export function ClearingsDialog({ pages, onClose }: { pages?: PageId[]; onClose: () => void }) {
  const { t } = useTranslation()
  const { data: clearings } = useQuery({
    queryKey: clearingsKey,
    queryFn: () => commands.listClearings(),
    gcTime: 0,
  })
  const restoring = useMutation({
    mutationFn: (clearing: ListedClearing) => commands.restoreClearing(clearing.id, pages ?? null),
  })
  const left = restoring.data ?? []
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className='sm:max-w-lg'>
        <DialogHeader>
          <DialogTitle>{t('clearings.title')}</DialogTitle>
        </DialogHeader>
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
                  disabled={
                    restoring.isPending ||
                    (pages !== undefined && !clearing.pages.some((page) => pages.includes(page)))
                  }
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
  disabled,
  onRestore,
}: {
  clearing: ListedClearing
  disabled: boolean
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
  const time = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'short' })
  const when = time.format(clearing.at)
  const where = describePages(clearing.pages)
  return (
    <li className='flex items-center gap-3 rounded-lg px-2 py-1.5 text-[11px]'>
      <div className='grid h-12 w-28 shrink-0 place-items-center overflow-hidden rounded-md border border-border bg-muted'>
        {picture && <img src={picture} alt='' className='max-h-full max-w-full object-contain' />}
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
        disabled={disabled}
        onClick={onRestore}
      >
        {t('clearings.restore')}
      </Button>
    </li>
  )
}
