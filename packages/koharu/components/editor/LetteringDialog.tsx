'use client'

import { useIsMutating, useMutation } from '@tanstack/react-query'
import { LoaderCircle } from 'lucide-react'
import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'

import { PageChoice, usePageChoice } from '@/components/editor/PageChoice'
import { describePages } from '@/lib/clearings'
import { useProject } from '@/lib/queries'
import { commands } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@koharu/ui/components/dialog'
import { toast } from '@koharu/ui/components/toast'

const fixingKey = ['fix-lettering'] as const

/** Places again the translations that cover each other, or are too small or too large, on the pages
 * chosen. Closing it stops nothing: a toast then tells what was fixed. */
export function LetteringDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  const total = useProject().data?.pages.length ?? 0
  const choice = usePageChoice()
  const shown = useRef(false)
  useEffect(() => {
    shown.current = true
    return () => {
      shown.current = false
    }
  }, [])
  const { data: fixed, mutate: fix } = useMutation({
    mutationKey: fixingKey,
    mutationFn: () => commands.refitTranslations(choice.scope === 'project' ? null : choice.chosen),
    onSuccess: (pages) => {
      if (shown.current) return
      toast.add(
        pages.length === 0
          ? { type: 'info', title: t('lettering.nothing') }
          : { type: 'success', title: t('lettering.fixed'), description: describePages(pages) },
      )
    },
  })
  // One started before the dialog was last closed counts too.
  const fixing = useIsMutating({ mutationKey: fixingKey }) > 0
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className='sm:max-w-md'>
        <DialogHeader>
          <DialogTitle>{t('lettering.title')}</DialogTitle>
          <DialogDescription className='text-[11px]'>{t('lettering.about')}</DialogDescription>
        </DialogHeader>
        <div className='flex flex-wrap items-center gap-2'>
          <PageChoice choice={choice} describedBy='lettering-range' />
        </div>
        {choice.scope === 'range' && choice.chosen.length === 0 && (
          <p
            id='lettering-range'
            role='status'
            className={`text-[11px] ${choice.invalid ? 'text-destructive' : 'text-muted-foreground'}`}
          >
            {t('repeats.badRange', { total })}
          </p>
        )}
        {fixing && (
          <p role='status' className='text-[11px] text-muted-foreground'>
            {t('lettering.working')}
          </p>
        )}
        {!fixing && fixed && (
          <p role='status' className='text-[11px]'>
            {t(fixed.length === 0 ? 'lettering.nothing' : 'lettering.fixed')}
            {fixed.length > 0 && (
              <span className='block text-muted-foreground tabular-nums'>
                {describePages(fixed)}
              </span>
            )}
          </p>
        )}
        <DialogFooter>
          <Button disabled={fixing || choice.chosen.length === 0} onClick={() => fix()}>
            {fixing && <LoaderCircle className='animate-spin' aria-hidden='true' />}
            {t('lettering.fix')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
