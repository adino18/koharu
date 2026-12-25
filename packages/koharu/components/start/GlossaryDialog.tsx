'use client'

import { useMutation, useQuery } from '@tanstack/react-query'
import { LoaderCircle } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import {
  draftOf,
  glossaryOf,
  GlossaryNames,
  GlossaryTerms,
  isHalf,
  unsaved,
  useFoundNames,
  Working,
} from '@/components/controls/GlossaryFields'
import { useBlurred, useBlurredName } from '@/lib/blur'
import { titleOf } from '@/lib/library'
import { errorMessage } from '@/lib/queries'
import { commands, type Glossary } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@koharu/ui/components/dialog'
import { Textarea } from '@koharu/ui/components/textarea'
import { cn } from '@koharu/ui/lib/utils'

/** The names and notes that every project in `folder` is translated with. */
export function GlossaryDialog({ folder, onClose }: { folder: string; onClose: () => void }) {
  const { t } = useTranslation()
  const hide = useBlurredName()
  const { data: glossary, error } = useQuery({
    queryKey: ['glossary', folder],
    queryFn: () => commands.getGlossary(folder),
    gcTime: 0,
    meta: { shown: true },
  })
  const {
    mutate: save,
    isPending: saving,
    error: refused,
  } = useMutation({
    mutationFn: (next: Glossary) => commands.setGlossary(folder, next),
    onSuccess: () => {
      unsaved.delete(folder)
      onClose()
    },
  })
  return (
    // A press beside it, such as on a toast, would lose what's written.
    <Dialog open disablePointerDismissal onOpenChange={(open) => !open && !saving && onClose()}>
      <DialogContent className='flex h-136 max-h-[calc(100%-2rem)] flex-col sm:max-w-3xl'>
        <DialogHeader>
          <DialogTitle className='truncate pr-7 text-[13px] leading-5'>
            {t('glossary.titleOf', { name: hide(titleOf(folder)) })}
          </DialogTitle>
          <DialogDescription className='text-[11px]'>{t('glossary.about')}</DialogDescription>
        </DialogHeader>
        {glossary ? (
          <GlossaryForm
            folder={folder}
            glossary={glossary}
            saving={saving}
            refused={refused}
            onSave={save}
            onClose={onClose}
          />
        ) : error ? (
          <p role='alert' className='text-[11px] [overflow-wrap:anywhere] text-destructive'>
            {errorMessage(error)}
          </p>
        ) : (
          <Working>{t('common.loading')}</Working>
        )}
      </DialogContent>
    </Dialog>
  )
}

function GlossaryForm({
  folder,
  glossary,
  saving,
  refused,
  onSave,
  onClose,
}: {
  folder: string
  glossary: Glossary
  saving: boolean
  /** Why it wasn't saved, said here as the dialog's backdrop covers the toast that does. */
  refused: Error | null
  onSave: (glossary: Glossary) => void
  onClose: () => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const [draft, setDraft] = useState(() => draftOf(glossary))
  const { rows, notes } = draft
  // Until Save is pressed, a half-filled row is one still being written.
  const [checked, setChecked] = useState(false)
  const list = useRef<HTMLUListElement>(null)
  const add = useRef<HTMLButtonElement>(null)
  const names = useFoundNames(folder)
  const blurred = useBlurred()

  const wrong =
    checked && rows.some(isHalf) ? t('glossary.incomplete') : refused && errorMessage(refused)
  const save = () => {
    const half = rows.findIndex(isHalf)
    if (half < 0) {
      onSave(glossaryOf(draft))
      return
    }
    setChecked(true)
    const inputs = list.current?.children[half]?.querySelectorAll('input')
    inputs?.[rows[half].source.trim() ? 1 : 0]?.focus()
  }

  return (
    <>
      <div className='grid min-h-0 flex-1 grid-cols-2 gap-5' inert={saving}>
        <GlossaryTerms
          rows={rows}
          names={names.data}
          checked={checked}
          scrolls
          add={add}
          list={list}
          edit={setDraft}
        />
        <div className='flex min-h-0 min-w-0 flex-col gap-4'>
          <GlossaryNames names={names} rows={rows} scrolls add={add} edit={setDraft} />
          <div className='flex min-h-24 flex-[2] flex-col gap-2'>
            <label htmlFor={id} className='text-[11px] leading-6 font-medium'>
              {t('glossary.notes')}
            </label>
            <Textarea
              id={id}
              value={notes}
              placeholder={t('glossary.notesPlaceholder')}
              className={cn(
                'field-sizing-fixed min-h-0 flex-1 resize-none text-[11px]',
                blurred && 'blurred',
              )}
              onChange={(event) => setDraft({ ...draft, notes: event.target.value })}
            />
          </div>
        </div>
      </div>
      <DialogFooter className='items-center'>
        {wrong && (
          <p
            role='alert'
            className='mr-auto line-clamp-2 min-w-0 text-[11px] [overflow-wrap:anywhere] text-destructive'
            title={wrong}
          >
            {wrong}
          </p>
        )}
        <Button variant='outline' disabled={saving} onClick={onClose}>
          {t('common.cancel')}
        </Button>
        <Button disabled={saving} onClick={save}>
          {saving && <LoaderCircle className='animate-spin' aria-hidden='true' />}
          {t('styles.save')}
        </Button>
      </DialogFooter>
    </>
  )
}
