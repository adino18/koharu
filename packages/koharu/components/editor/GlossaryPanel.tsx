'use client'

import { useMutation, useQuery } from '@tanstack/react-query'
import { useCallback, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useDebouncedCallback } from 'use-debounce'

import {
  draftOf,
  glossaryOf,
  GlossaryNames,
  GlossaryTerms,
  unsaved,
  useFoundNames,
  Working,
  type Edit,
} from '@/components/controls/GlossaryFields'
import { useBlurred } from '@/lib/blur'
import { openFind, useFind } from '@/lib/find'
import { titleOf } from '@/lib/library'
import { errorMessage, useProject } from '@/lib/queries'
import { commands, type Glossary } from '@koharu/ipc/protocol'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { Textarea } from '@koharu/ui/components/textarea'
import { cn } from '@koharu/ui/lib/utils'

/** The glossary the open project is translated with, saved as it's written. */
export function GlossaryPanel() {
  const { t } = useTranslation()
  const project = useProject().data?.name
  const { data, error } = useQuery({
    queryKey: ['project-glossary', project],
    queryFn: async () => {
      const folder = await commands.getGlossaryFolder()
      if (folder === null) return null
      return { folder, glossary: unsaved.get(folder) ?? (await commands.getGlossary(folder)) }
    },
    gcTime: 0,
    meta: { shown: true },
  })
  if (data) return <GlossaryEditor key={data.folder} {...data} />
  return (
    <div className='flex flex-col gap-1 px-3 py-4 text-[11px]'>
      {data === null ? (
        <>
          <p className='font-medium'>{t('glossary.noFolder')}</p>
          <p className='text-muted-foreground'>{t('glossary.moveFirst')}</p>
        </>
      ) : error ? (
        <p role='alert' className='[overflow-wrap:anywhere] text-destructive'>
          {errorMessage(error)}
        </p>
      ) : (
        <Working>{t('common.loading')}</Working>
      )}
    </div>
  )
}

function GlossaryEditor({ folder, glossary }: { folder: string; glossary: Glossary }) {
  const { t } = useTranslation()
  const id = useId()
  const blurred = useBlurred()
  const names = useFoundNames(folder)
  const add = useRef<HTMLButtonElement>(null)
  const [draft, setDraft] = useState(() => draftOf(glossary))
  // What's written so far, for a save as the panel goes away, and what was last sent to be saved.
  const written = useRef(draft)
  const sent = useRef(unsaved.has(folder) ? '' : JSON.stringify(glossary))
  const composing = useRef(false)
  const { mutate } = useMutation({
    // One after another, so the last one is the one kept.
    scope: { id: 'glossary' },
    mutationFn: (next: Glossary) => commands.setGlossary(folder, next),
    onSuccess: (_answer, next) => {
      if (unsaved.get(folder) === next) unsaved.delete(folder)
    },
    onError: () => {
      sent.current = ''
    },
  })
  // As Story's fields: once typing pauses, or as the focus leaves or the panel goes away.
  const save = useDebouncedCallback(
    () => {
      const next = glossaryOf(written.current)
      const text = JSON.stringify(next)
      if (text === sent.current) return
      sent.current = text
      unsaved.set(folder, next)
      mutate(next)
    },
    360,
    { flushOnExit: true },
  )
  const edit = useCallback<Edit>(
    (change, typing) => {
      written.current = typeof change === 'function' ? change(written.current) : change
      setDraft(written.current)
      if (composing.current) return
      save()
      if (!typing) save.flush()
    },
    [save],
  )
  const find = useCallback((spelling: string, translation: string) => {
    useFind.setState({
      find: spelling,
      replacement: translation,
      replacing: true,
      within: 'lettering',
      everywhere: true,
      wholeWord: true,
      matchCase: true,
    })
    openFind()
  }, [])

  return (
    <div
      className='flex min-h-0 flex-1 flex-col'
      onBlur={() => save.flush()}
      onCompositionStart={() => {
        composing.current = true
      }}
      onCompositionEnd={() => {
        composing.current = false
        save()
      }}
    >
      <p
        className={cn(
          'shrink-0 truncate px-3 pt-2 text-[10px] text-muted-foreground',
          blurred && 'blurred',
        )}
        title={blurred ? undefined : titleOf(folder)}
      >
        {titleOf(folder)}
      </p>
      <ScrollArea className='min-h-0 flex-1' viewportClassName='px-3'>
        <div className='flex flex-col gap-3 pb-3'>
          <GlossaryTerms
            rows={draft.rows}
            names={names.data}
            add={add}
            edit={edit}
            onSpelling={find}
          />
          <GlossaryNames names={names} rows={draft.rows} add={add} edit={edit} />
        </div>
      </ScrollArea>
      {/* Under the lists, in reach however long they are. */}
      <div className='flex shrink-0 flex-col gap-1 border-t border-border/80 px-3 pt-1.5 pb-3'>
        <label htmlFor={id} className='text-[11px] leading-6 font-medium'>
          {t('glossary.notes')}
        </label>
        <Textarea
          id={id}
          value={draft.notes}
          placeholder={t('glossary.notesPlaceholder')}
          className={cn('field-sizing-fixed h-20 resize-none text-[11px]', blurred && 'blurred')}
          onChange={(event) => {
            const notes = event.target.value
            edit((draft) => ({ ...draft, notes }), true)
          }}
        />
      </div>
    </div>
  )
}
