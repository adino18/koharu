'use client'

import { useQuery } from '@tanstack/react-query'
import { LoaderCircle, Plus, X } from 'lucide-react'
import {
  Fragment,
  memo,
  useId,
  useMemo,
  type ReactNode,
  type RefObject,
  type SetStateAction,
} from 'react'
import { useTranslation } from 'react-i18next'

import { useBlurred } from '@/lib/blur'
import { errorMessage } from '@/lib/queries'
import {
  commands,
  type FoundName,
  type Glossary,
  type Spelling,
  type Term,
} from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import { Input } from '@koharu/ui/components/input'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { cn } from '@koharu/ui/lib/utils'

/** A term being written. */
interface Row extends Term {
  id: string
  /** Whether it was added here, and so is brought into view. */
  added: boolean
}

/** A glossary being written, as it's typed, blank rows too. */
export interface Draft {
  rows: Row[]
  notes: string
}

/** Changes a glossary being written, `typing` when more of it is likely to come. */
export type Edit = (change: SetStateAction<Draft>, typing?: boolean) => void

/** The glossaries the editor's tab hasn't saved yet, or couldn't, by their folders, so what was
 * typed is still there when the tab comes back. */
export const unsaved = new Map<string, Glossary>()

const rowOf = (term: Term, added: boolean): Row => ({ ...term, id: crypto.randomUUID(), added })
const trimmed = ({ source, target }: Term) => ({ source: source.trim(), target: target.trim() })
const reveal = (row: HTMLElement | null) => row?.scrollIntoView({ block: 'nearest' })
const count = ({ texts }: Spelling) => `×${texts}`
const none: Spelling[] = []

export const isHalf = ({ source, target }: Term) => !source.trim() !== !target.trim()

export const draftOf = ({ terms, notes }: Glossary): Draft => ({
  rows: terms.map((term) => rowOf(term, false)),
  notes,
})

/** What `draft` keeps: its terms and notes trimmed, without the blank rows. */
export const glossaryOf = ({ rows, notes }: Draft): Glossary => ({
  terms: rows.map(trimmed).filter(({ source, target }) => source || target),
  notes: notes.trim(),
})

/** `draft` with an empty row after the one named, or at its end, whose first input takes the
 * focus. */
const withRow = (draft: Draft, after?: string): Draft => {
  const at = draft.rows.findIndex(({ id }) => id === after)
  const row = rowOf({ source: '', target: '' }, true)
  return { ...draft, rows: draft.rows.toSpliced(at < 0 ? draft.rows.length : at + 1, 0, row) }
}

/** Adds `picked` to a draft, brought into view or not. */
const withTerms =
  (picked: Term[], added: boolean) =>
  (draft: Draft): Draft => ({
    ...draft,
    rows: [...draft.rows, ...picked.map((term) => rowOf(term, added))],
  })

/** Moves the focus from a list's item that's about to go to the one beside it, or else to `add`. */
function leave(from: HTMLElement, add: RefObject<HTMLElement | null>): void {
  const item = from.closest('li')
  const beside = item?.nextElementSibling ?? item?.previousElementSibling
  const next = beside?.querySelector('button') ?? add.current
  next?.focus()
}

/** The names in `folder`'s translated volumes. Reading them goes through every volume, so the last
 * ones found show until it's done. */
export function useFoundNames(folder: string) {
  return useQuery({
    queryKey: ['glossary-names', folder],
    queryFn: () => commands.findNames(folder),
    staleTime: 0,
    gcTime: Number.POSITIVE_INFINITY,
    meta: { shown: true },
  })
}

export function Working({ children }: { children: string }) {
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

/** A part's heading and its button, over its list, which scrolls by itself or stays under the
 * heading as the whole scrolls. */
function Section({
  title,
  action,
  scrolls,
  className,
  children,
  list,
}: {
  title: string
  action: ReactNode
  scrolls: boolean
  className?: string
  children: ReactNode
  list: ReactNode
}) {
  const id = useId()
  return (
    <section
      aria-labelledby={id}
      className={cn('flex min-w-0 flex-col', scrolls && 'gap-2', className)}
    >
      <div
        className={cn(
          'flex h-6 shrink-0 items-center justify-between gap-2',
          !scrolls && 'sticky top-0 z-10 h-8 bg-[var(--surface-panel)]',
        )}
      >
        <h3 id={id} className='truncate text-[11px] font-medium'>
          {title}
        </h3>
        {action}
      </div>
      {children}
      {scrolls && list ? (
        // Set out by its padding, which leaves room for the focus ring.
        <ScrollArea className='-mx-1 min-h-0 flex-1' viewportClassName='pr-3 pl-1'>
          {list}
        </ScrollArea>
      ) : (
        list
      )}
    </section>
  )
}

/** The names and terms, each with the other spellings of it found in the translated volumes. */
export function GlossaryTerms({
  rows,
  names,
  checked = false,
  scrolls = false,
  add,
  list,
  edit,
  onSpelling,
}: {
  rows: Row[]
  names: FoundName[] | undefined
  /** Whether a half-filled row is marked as wrong. */
  checked?: boolean
  scrolls?: boolean
  add: RefObject<HTMLButtonElement | null>
  list?: RefObject<HTMLUListElement | null>
  edit: Edit
  /** Makes another spelling of a term a button. */
  onSpelling?: (spelling: string, translation: string) => void
}) {
  const { t } = useTranslation()
  const found = useMemo(
    () => new Map(names?.map(({ source, spellings }) => [source, spellings])),
    [names],
  )
  return (
    <Section
      title={t('glossary.terms')}
      scrolls={scrolls}
      className={scrolls ? 'min-h-0' : undefined}
      action={
        <Button
          ref={add}
          variant='outline'
          size='xs'
          className='text-[11px]'
          onClick={() => edit((draft) => withRow(draft))}
        >
          <Plus aria-hidden='true' />
          {t('start.addTag')}
        </Button>
      }
      list={
        <ul ref={list} className='flex flex-col gap-1.5 py-1'>
          {rows.map((row) => (
            <TermRow
              key={row.id}
              row={row}
              spellings={found.get(row.source.trim()) ?? none}
              wrong={checked && isHalf(row)}
              add={add}
              edit={edit}
              onSpelling={onSpelling}
            />
          ))}
        </ul>
      }
    >
      {rows.length === 0 && (
        <p className='text-[11px] text-muted-foreground'>{t('glossary.empty')}</p>
      )}
    </Section>
  )
}

/** Drawn again only as it changes, so a long glossary doesn't slow typing down. */
const TermRow = memo(function TermRow({
  row,
  spellings,
  wrong,
  add,
  edit,
  onSpelling,
}: {
  row: Row
  spellings: Spelling[]
  wrong: boolean
  add: RefObject<HTMLButtonElement | null>
  edit: Edit
  onSpelling?: (spelling: string, translation: string) => void
}) {
  const { t } = useTranslation()
  const blurred = useBlurred()
  const id = useId()
  const { source, target } = trimmed(row)
  const others = spellings.filter((spelling) => spelling.target !== target)
  const field = cn('h-7 min-w-0 flex-1 text-[11px] md:text-[11px]', blurred && 'blurred')
  const change = (next: Partial<Term>) =>
    edit(
      (draft) => ({
        ...draft,
        rows: draft.rows.map((other) => (other.id === row.id ? { ...other, ...next } : other)),
      }),
      true,
    )
  return (
    <li ref={row.added ? reveal : undefined}>
      <div className='flex items-center gap-1.5'>
        <Input
          autoFocus={row.added && !row.source}
          autoComplete='off'
          value={row.source}
          aria-label={t('glossary.original')}
          aria-invalid={wrong && !source}
          placeholder={t('glossary.original')}
          className={field}
          onChange={(event) => change({ source: event.target.value })}
        />
        <Input
          autoComplete='off'
          value={row.target}
          aria-label={t('glossary.translation')}
          aria-invalid={wrong && !target}
          aria-describedby={others.length > 0 ? id : undefined}
          placeholder={t('glossary.translation')}
          className={field}
          onChange={(event) => change({ target: event.target.value })}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && !event.nativeEvent.isComposing)
              edit((draft) => withRow(draft, row.id))
          }}
        />
        <Button
          variant='ghost'
          size='icon-xs'
          className='shrink-0 text-muted-foreground hover:text-foreground'
          aria-label={t('navigator.delete')}
          onClick={(event) => {
            leave(event.currentTarget, add)
            edit((draft) => ({ ...draft, rows: draft.rows.filter((other) => other.id !== row.id) }))
          }}
        >
          <X aria-hidden='true' />
        </Button>
      </div>
      {others.length > 0 && (
        <p
          id={id}
          className='mt-1 px-2.5 text-[10px] [overflow-wrap:anywhere] text-muted-foreground'
        >
          {/* The spellings end the sentence in every language. */}
          {t('glossary.alsoWritten', { spellings: '' })}
          {others.map((spelling, index) => (
            <Fragment key={spelling.target}>
              {index > 0 && ', '}
              {/* With no translation yet, there's nothing to replace it by. */}
              {onSpelling && target ? (
                <button
                  type='button'
                  className={cn(
                    'rounded-sm text-left underline decoration-dotted underline-offset-2 outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring',
                    blurred && 'blurred',
                  )}
                  onClick={() => onSpelling(spelling.target, target)}
                >
                  {spelling.target} {count(spelling)}
                </button>
              ) : (
                <span className={cn(blurred && 'blurred')}>
                  {spelling.target} {count(spelling)}
                </span>
              )}
            </Fragment>
          ))}
        </p>
      )}
    </li>
  )
})

/** The names found in the translated volumes that aren't terms yet, each spelling a button that
 * adds it. */
export function GlossaryNames({
  names,
  rows,
  scrolls = false,
  add,
  edit,
}: {
  names: ReturnType<typeof useFoundNames>
  rows: Row[]
  scrolls?: boolean
  add: RefObject<HTMLButtonElement | null>
  edit: Edit
}) {
  const { t } = useTranslation()
  const { data, isPending, error } = names
  // The same list until an original changes, so it isn't drawn again as anything else is typed.
  const sources = JSON.stringify(rows.map(({ source }) => source.trim()))
  const left = useMemo(() => {
    const given = new Set<string>(JSON.parse(sources))
    return (data ?? []).filter(({ source }) => !given.has(source))
  }, [data, sources])
  if (!isPending && !error && left.length === 0) return null
  return (
    <Section
      title={t('glossary.names')}
      scrolls={scrolls}
      className={scrolls ? (left.length > 0 ? 'min-h-0 flex-[3]' : 'shrink-0') : undefined}
      action={
        left.length > 0 && (
          <Button
            variant='outline'
            size='xs'
            className='text-[11px]'
            onClick={() => {
              add.current?.focus()
              edit(
                withTerms(
                  left.map(({ source, spellings }) => ({ source, target: spellings[0].target })),
                  scrolls,
                ),
              )
            }}
          >
            {t('glossary.addAll')}
          </Button>
        )
      }
      list={left.length > 0 && <FoundNames left={left} reveals={scrolls} add={add} edit={edit} />}
    >
      {isPending && <Working>{t('glossary.reading')}</Working>}
      {error && (
        <p role='alert' className='text-[11px] [overflow-wrap:anywhere] text-destructive'>
          {errorMessage(error)}
        </p>
      )}
    </Section>
  )
}

const FoundNames = memo(function FoundNames({
  left,
  reveals,
  add,
  edit,
}: {
  left: FoundName[]
  /** Whether a term it adds is brought into view, as where the terms scroll by themselves. */
  reveals: boolean
  add: RefObject<HTMLButtonElement | null>
  edit: Edit
}) {
  const blurred = useBlurred()
  return (
    <ul className='flex flex-col gap-1.5 py-1'>
      {left.map(({ source, spellings }) => (
        <li key={source} className='flex items-start gap-2'>
          <span
            className={cn(
              'w-24 shrink-0 py-1 text-[11px] leading-4 [overflow-wrap:anywhere]',
              blurred && 'blurred',
            )}
          >
            {source}
          </span>
          <div role='group' aria-label={source} className='flex min-w-0 flex-1 flex-wrap gap-1'>
            {spellings.map((spelling) => (
              <Button
                key={spelling.target}
                variant='outline'
                size='xs'
                className='max-w-full min-w-0 shrink text-[11px] font-normal'
                title={blurred ? undefined : spelling.target}
                onClick={(event) => {
                  leave(event.currentTarget, add)
                  edit(withTerms([{ source, target: spelling.target }], reveals))
                }}
              >
                <span className={cn('truncate', blurred && 'blurred')}>{spelling.target}</span>
                <span className='shrink-0 text-muted-foreground tabular-nums'>
                  {count(spelling)}
                </span>
              </Button>
            ))}
          </div>
        </li>
      ))}
    </ul>
  )
})
