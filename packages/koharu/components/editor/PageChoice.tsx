'use client'

import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Choice } from '@/components/controls/Choice'
import { pagesNamed } from '@/lib/pageRange'
import { useProject } from '@/lib/queries'
import { useKoharuStore, type PipelineScope } from '@/lib/store'
import { Input } from '@koharu/ui/components/input'

type Scope = PipelineScope | 'range'

/** The pages a dialog works on, which its `PageChoice` sets: every page each time it opens, so a
 * range typed for something else isn't taken unnoticed. */
export function usePageChoice() {
  const pages = useProject().data?.pages ?? []
  const selected = useKoharuStore((state) => state.selectedPages)
  const [scope, setScope] = useState<Scope>('project')
  const [typed, setTyped] = useState('')
  // The range asked for with Enter or by leaving the field; none while another is typed.
  const [asked, setAsked] = useState<string | null>(null)
  const named = asked === null ? [] : pagesNamed(asked, pages.length)
  const chosen = {
    project: pages,
    'selected-pages': pages.filter((page) => selected.includes(page.id)),
    range: (named ?? []).flatMap((index) => pages[index] ?? []),
  }[scope].map((page) => page.id)
  return {
    /** In the project's order; empty for a range that names no page. */
    chosen,
    /** Whether the range asked for can't be read, or names no page there is. */
    invalid: scope === 'range' && named === null,
    selecting: selected.length > 0,
    scope,
    setScope,
    typed,
    setTyped,
    setAsked,
  }
}

/** The whole project, the selected pages if there are any, or a typed range, whose problem the
 * element `describedBy` tells. */
export function PageChoice({
  choice: { invalid, selecting, scope, setScope, typed, setTyped, setAsked },
  describedBy,
}: {
  choice: ReturnType<typeof usePageChoice>
  describedBy: string
}) {
  const { t } = useTranslation()
  return (
    <>
      <Choice
        size='sm'
        value={scope}
        choices={
          {
            project: t('inference.entireProject'),
            ...(selecting && { 'selected-pages': t('inference.selectedPages') }),
            range: t('repeats.range'),
          } as Record<Scope, string>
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
          aria-invalid={invalid}
          aria-describedby={describedBy}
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
    </>
  )
}
