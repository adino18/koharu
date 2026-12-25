'use client'

import { useMutation, useQuery } from '@tanstack/react-query'
import { LoaderCircle, Plus, X } from 'lucide-react'
import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { titleOf } from '@/lib/library'
import { errorMessage } from '@/lib/queries'
import { commands, type Glossary, type Spelling, type Term } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@koharu/ui/components/dialog'
import { Input } from '@koharu/ui/components/input'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { Textarea } from '@koharu/ui/components/textarea'

/** A term being written. */
interface Row extends Term {
  id: string
  /** Whether it was added here, and so is brought into view. */
  added: boolean
}

const field = 'h-7 min-w-0 flex-1 text-[11px] md:text-[11px]'
const rowOf = (term: Term, added: boolean): Row => ({ ...term, id: crypto.randomUUID(), added })
const isHalf = ({ source, target }: Term) => !source !== !target
const reveal = (row: HTMLElement | null) => row?.scrollIntoView({ block: 'nearest' })
const count = ({ texts }: Spelling) => `×${texts}`

/** The names and notes that every project in `folder` is translated with. */
export function GlossaryDialog({ folder, onClose }: { folder: string; onClose: () => void }) {
  const { t } = useTranslation()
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
    onSuccess: () => onClose(),
  })
  return (
    // A press beside it, such as on a toast, would lose what's written.
    <Dialog open disablePointerDismissal onOpenChange={(open) => !open && !saving && onClose()}>
      <DialogContent className='flex h-136 max-h-[calc(100%-2rem)] flex-col sm:max-w-3xl'>
        <DialogHeader>
          <DialogTitle className='truncate pr-7 text-[13px] leading-5'>
            {t('glossary.title', { name: titleOf(folder) })}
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

/** Tells that the open project, being in no folder, has no glossary to open. */
export function NoGlossaryDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle className='pr-7 text-[13px] leading-5'>{t('glossary.noFolder')}</DialogTitle>
          <DialogDescription className='text-[11px]'>{t('glossary.moveFirst')}</DialogDescription>
        </DialogHeader>
      </DialogContent>
    </Dialog>
  )
}

function Working({ children }: { children: string }) {
  return (
    <p role='status' className='flex items-center gap-1.5 text-[11px] text-muted-foreground'>
      <LoaderCircle
        className='size-3 shrink-0 animate-spin motion-reduce:animate-none'
        aria-hidden='true'
      />
      {children}
    </p>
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
  const form = useId()
  const [rows, setRows] = useState(() => glossary.terms.map((term) => rowOf(term, false)))
  const [notes, setNotes] = useState(glossary.notes)
  // Until Save is pressed, a half-filled row is one still being written.
  const [checked, setChecked] = useState(false)
  const list = useRef<HTMLUListElement>(null)
  const add = useRef<HTMLButtonElement>(null)
  const names = useQuery({
    queryKey: ['glossary-names', folder],
    queryFn: () => commands.findNames(folder),
    gcTime: 0,
    meta: { shown: true },
  })

  const terms = rows.map(({ source, target }) => ({ source: source.trim(), target: target.trim() }))
  const wrong =
    checked && terms.some(isHalf) ? t('glossary.incomplete') : refused && errorMessage(refused)
  const left = (names.data ?? []).filter(
    ({ source }) => !terms.some((term) => term.source === source),
  )
  /** Adds an empty row after the one at `index`, whose first input takes the focus. */
  const addAfter = (index: number) =>
    setRows(rows.toSpliced(index + 1, 0, rowOf({ source: '', target: '' }, true)))
  const change = (id: string, next: Partial<Term>) =>
    setRows(rows.map((row) => (row.id === id ? { ...row, ...next } : row)))
  const pick = (picked: Term[]) => setRows([...rows, ...picked.map((term) => rowOf(term, true))])
  /** Moves the focus from a list's item that's about to go to the one beside it. */
  const leave = (from: HTMLElement) => {
    const item = from.closest('li')
    const beside = item?.nextElementSibling ?? item?.previousElementSibling
    const next = beside?.querySelector('button') ?? add.current
    next?.focus()
  }
  const save = () => {
    const half = terms.findIndex(isHalf)
    if (half < 0) {
      onSave({ terms: terms.filter(({ source }) => source), notes: notes.trim() })
      return
    }
    setChecked(true)
    const inputs = list.current?.children[half]?.querySelectorAll('input')
    inputs?.[terms[half].source ? 1 : 0]?.focus()
  }

  return (
    <>
      <div className='grid min-h-0 flex-1 grid-cols-2 gap-5' inert={saving}>
        <section aria-labelledby={`${form}-terms`} className='flex min-h-0 min-w-0 flex-col gap-2'>
          <div className='flex h-6 shrink-0 items-center justify-between gap-2'>
            <h3 id={`${form}-terms`} className='truncate text-[11px] font-medium'>
              {t('glossary.terms')}
            </h3>
            <Button
              ref={add}
              variant='outline'
              size='xs'
              className='text-[11px]'
              onClick={() => addAfter(rows.length - 1)}
            >
              <Plus aria-hidden='true' />
              {t('start.addTag')}
            </Button>
          </div>
          {rows.length === 0 && (
            <p className='text-[11px] text-muted-foreground'>{t('glossary.empty')}</p>
          )}
          {/* Set out by its padding, which leaves room for the focus ring. */}
          <ScrollArea className='-mx-1 min-h-0 flex-1' viewportClassName='pr-3 pl-1'>
            <ul ref={list} className='flex flex-col gap-1.5 py-1'>
              {rows.map((row, index) => {
                const { source, target } = terms[index]
                const half = checked && isHalf(terms[index])
                const others = (names.data ?? [])
                  .filter((name) => name.source === source)
                  .flatMap(({ spellings }) => spellings)
                  .filter((spelling) => spelling.target !== target)
                return (
                  <li key={row.id} ref={row.added ? reveal : undefined}>
                    <div className='flex items-center gap-1.5'>
                      <Input
                        autoFocus={row.added && !row.source}
                        autoComplete='off'
                        value={row.source}
                        aria-label={t('glossary.original')}
                        aria-invalid={half && !source}
                        placeholder={t('glossary.original')}
                        className={field}
                        onChange={(event) => change(row.id, { source: event.target.value })}
                      />
                      <Input
                        autoComplete='off'
                        value={row.target}
                        aria-label={t('glossary.translation')}
                        aria-invalid={half && !target}
                        aria-describedby={others.length > 0 ? `${form}-${row.id}` : undefined}
                        placeholder={t('glossary.translation')}
                        className={field}
                        onChange={(event) => change(row.id, { target: event.target.value })}
                        onKeyDown={(event) => {
                          if (event.key === 'Enter' && !event.nativeEvent.isComposing)
                            addAfter(index)
                        }}
                      />
                      <Button
                        variant='ghost'
                        size='icon-xs'
                        className='shrink-0 text-muted-foreground hover:text-foreground'
                        aria-label={t('navigator.delete')}
                        onClick={(event) => {
                          leave(event.currentTarget)
                          setRows(rows.filter(({ id }) => id !== row.id))
                        }}
                      >
                        <X aria-hidden='true' />
                      </Button>
                    </div>
                    {others.length > 0 && (
                      <p
                        id={`${form}-${row.id}`}
                        className='mt-1 px-2.5 text-[10px] [overflow-wrap:anywhere] text-muted-foreground'
                      >
                        {t('glossary.alsoWritten', {
                          spellings: others
                            .map((spelling) => `${spelling.target} ${count(spelling)}`)
                            .join(', '),
                        })}
                      </p>
                    )}
                  </li>
                )
              })}
            </ul>
          </ScrollArea>
        </section>
        <div className='flex min-h-0 min-w-0 flex-col gap-4'>
          {(names.isPending || names.error || left.length > 0) && (
            <section
              aria-labelledby={`${form}-names`}
              className={`flex min-h-0 flex-col gap-2 ${left.length > 0 ? 'flex-[3]' : 'shrink-0'}`}
            >
              <div className='flex h-6 shrink-0 items-center justify-between gap-2'>
                <h3 id={`${form}-names`} className='truncate text-[11px] font-medium'>
                  {t('glossary.names')}
                </h3>
                {left.length > 0 && (
                  <Button
                    variant='outline'
                    size='xs'
                    className='text-[11px]'
                    onClick={() => {
                      add.current?.focus()
                      pick(
                        left.map(({ source, spellings }) => ({
                          source,
                          target: spellings[0].target,
                        })),
                      )
                    }}
                  >
                    {t('glossary.addAll')}
                  </Button>
                )}
              </div>
              {names.isPending && <Working>{t('glossary.reading')}</Working>}
              {names.error && (
                <p role='alert' className='text-[11px] [overflow-wrap:anywhere] text-destructive'>
                  {errorMessage(names.error)}
                </p>
              )}
              {left.length > 0 && (
                <ScrollArea className='-mx-1 min-h-0 flex-1' viewportClassName='pr-3 pl-1'>
                  <ul className='flex flex-col gap-1.5 py-1'>
                    {left.map(({ source, spellings }) => (
                      <li key={source} className='flex items-start gap-2'>
                        <span className='w-24 shrink-0 py-1 text-[11px] leading-4 [overflow-wrap:anywhere]'>
                          {source}
                        </span>
                        <div
                          role='group'
                          aria-label={source}
                          className='flex min-w-0 flex-1 flex-wrap gap-1'
                        >
                          {spellings.map((spelling) => (
                            <Button
                              key={spelling.target}
                              variant='outline'
                              size='xs'
                              className='max-w-full min-w-0 shrink text-[11px] font-normal'
                              title={spelling.target}
                              onClick={(event) => {
                                leave(event.currentTarget)
                                pick([{ source, target: spelling.target }])
                              }}
                            >
                              <span className='truncate'>{spelling.target}</span>
                              <span className='shrink-0 text-muted-foreground tabular-nums'>
                                {count(spelling)}
                              </span>
                            </Button>
                          ))}
                        </div>
                      </li>
                    ))}
                  </ul>
                </ScrollArea>
              )}
            </section>
          )}
          <div className='flex min-h-24 flex-[2] flex-col gap-2'>
            <label htmlFor={`${form}-notes`} className='text-[11px] leading-6 font-medium'>
              {t('glossary.notes')}
            </label>
            <Textarea
              id={`${form}-notes`}
              value={notes}
              placeholder={t('glossary.notesPlaceholder')}
              className='field-sizing-fixed min-h-0 flex-1 resize-none text-[11px]'
              onChange={(event) => setNotes(event.target.value)}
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
