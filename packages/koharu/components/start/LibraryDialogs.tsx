'use client'

import { Folder, LoaderCircle } from 'lucide-react'
import { useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { ListSearch } from '@/components/controls/PickerSearch'
import { useBlurred, useBlurredName } from '@/lib/blur'
import { canMove, folderOf, locationOf, titleOf } from '@/lib/library'
import type { LibraryEntry } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import { useComboboxFilter } from '@koharu/ui/components/combobox'
import { Dialog, DialogContent, DialogHeader, DialogTitle } from '@koharu/ui/components/dialog'
import { Input } from '@koharu/ui/components/input'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { ToggleGroup, ToggleGroupItem } from '@koharu/ui/components/toggle-group'
import { cn } from '@koharu/ui/lib/utils'

const field = 'h-8 min-w-0 flex-1 text-[11px] md:text-[11px]'

/** Asks for a name, for a new folder or in place of `name`. */
export function NameDialog({
  title,
  label,
  action,
  name = '',
  busy,
  onName,
  onClose,
}: {
  title: string
  label: string
  action: string
  name?: string
  busy: boolean
  onName: (name: string) => void
  onClose: () => void
}) {
  const [draft, setDraft] = useState(name)
  const blurred = useBlurred()
  const next = draft.trim()
  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (next === name) onClose()
    else if (next && !busy) onName(next)
  }

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle className='text-[13px]'>{title}</DialogTitle>
        </DialogHeader>
        <form className='flex gap-2' onSubmit={submit}>
          <Input
            autoFocus
            autoComplete='off'
            value={draft}
            aria-label={label}
            placeholder={label}
            className={cn(field, blurred && 'blurred')}
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => setDraft(event.target.value)}
          />
          <Button type='submit' size='sm' className='h-8 text-[11px]' disabled={!next || busy}>
            {action}
          </Button>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Moves `entry` to the folder the user picks, of the ones it isn't in or part of. */
export function MoveDialog({
  entry,
  folders,
  labels,
  busy,
  onMove,
  onClose,
}: {
  entry: LibraryEntry
  folders: string[]
  /** What each location is called, when there are several. */
  labels: Map<string, string> | null
  busy: boolean
  onMove: (folder: string) => void
  onClose: () => void
}) {
  const { t } = useTranslation()
  const blurred = useBlurred()
  const blurredName = useBlurredName()
  const [query, setQuery] = useState('')
  const filter = useComboboxFilter()
  const labelOf = (folder: string) => labels?.get(locationOf(folder)) ?? t('start.projectList')
  /** A folder's way from its location, which it names when there are several. */
  const pathOf = (folder: string) => {
    const path = folder.slice(locationOf(folder).length)
    return [(labels || !path) && labelOf(folder), ...path.split('/')].filter(Boolean).join(' / ')
  }
  const matches = folders.filter(
    (folder) => canMove(entry, folder) && filter.contains(pathOf(folder), query),
  )

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle className='truncate pr-7 text-[13px] leading-5'>
            {t('start.moveTitle', { name: blurredName(titleOf(entry.name)) })}
          </DialogTitle>
        </DialogHeader>
        <div className='min-w-0'>
          <ListSearch
            query={query}
            label={t('start.searchFolders')}
            blurred={blurred}
            onChange={setQuery}
          />
          <ScrollArea className='mt-2' viewportClassName='max-h-72'>
            <ul aria-label={t('start.folders')} className='grid gap-px'>
              {matches.map((folder) => (
                <li key={folder} className='min-w-0'>
                  <button
                    type='button'
                    disabled={busy}
                    className='flex h-9 w-full items-center gap-2 rounded-md px-2 text-left outline-none hover:bg-accent focus-visible:bg-accent'
                    onClick={() => onMove(folder)}
                  >
                    <Folder className='size-3.5 shrink-0 text-muted-foreground' />
                    <span
                      className='grid min-w-0'
                      title={blurred && titleOf(folder) ? undefined : pathOf(folder)}
                    >
                      <span
                        className={cn(
                          'truncate text-[11px] leading-4',
                          blurred && titleOf(folder) && 'blurred',
                        )}
                      >
                        {titleOf(folder) || labelOf(folder)}
                      </span>
                      {titleOf(folder) && (labels || folderOf(folder)) && (
                        <span
                          className={cn(
                            'truncate text-[9px] leading-3 text-muted-foreground',
                            blurred && titleOf(folderOf(folder)) && 'blurred',
                          )}
                        >
                          {pathOf(folderOf(folder))}
                        </span>
                      )}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </ScrollArea>
          {matches.length === 0 && (
            <p role='status' className='py-4 text-center text-[11px] text-muted-foreground'>
              {t('start.noFolders')}
            </p>
          )}
          {/* Another drive takes a copy, which can take minutes. */}
          {busy && (
            <p
              role='status'
              className='mt-2 flex items-center gap-1.5 text-[11px] text-muted-foreground'
            >
              <LoaderCircle className='size-3 animate-spin' />
              {t('start.moving')}
            </p>
          )}
        </div>
      </DialogContent>
    </Dialog>
  )
}

/** Gives `entry` tags: any of the ones the library knows, each kept as it's chosen, or a new one. */
export function TagsDialog({
  entry,
  known,
  onTag,
  onClose,
}: {
  entry: LibraryEntry
  known: string[]
  onTag: (tags: string[]) => void
  onClose: () => void
}) {
  const { t } = useTranslation()
  const blurred = useBlurred()
  const blurredName = useBlurredName()
  // A tag let go of by the last thing that had it stays to choose again until this closes.
  const [all, setAll] = useState(known)
  const [tags, setTags] = useState(entry.tags)
  const [draft, setDraft] = useState('')
  const choose = (next: string[]) => {
    setTags(next)
    onTag(next)
  }
  const add = (event: FormEvent) => {
    event.preventDefault()
    const typed = draft.trim().normalize()
    if (!typed) return
    // One that differs only in case is the same tag.
    const same = all.find(
      (tag) => tag.localeCompare(typed, undefined, { sensitivity: 'accent' }) === 0,
    )
    const tag = same ?? typed
    if (!same) setAll([...all, tag])
    if (!tags.includes(tag)) choose([...tags, tag])
    setDraft('')
  }

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle className='truncate pr-7 text-[13px] leading-5'>
            {t('start.tagsTitle', { name: blurredName(titleOf(entry.name)) })}
          </DialogTitle>
        </DialogHeader>
        {all.length > 0 && (
          <ScrollArea viewportClassName='max-h-48'>
            <ToggleGroup
              multiple
              spacing={1}
              variant='outline'
              value={tags}
              onValueChange={choose}
              aria-label={t('start.tags')}
              className='w-full flex-wrap'
            >
              {all.map((tag) => (
                <ToggleGroupItem
                  key={tag}
                  value={tag}
                  className='h-6 max-w-full min-w-0 shrink rounded-full px-2.5 text-[11px] font-normal aria-pressed:border-primary aria-pressed:bg-primary aria-pressed:text-primary-foreground'
                >
                  <span className={cn('truncate', blurred && 'blurred')}>{tag}</span>
                </ToggleGroupItem>
              ))}
            </ToggleGroup>
          </ScrollArea>
        )}
        <form className='flex gap-2' onSubmit={add}>
          <Input
            autoFocus
            autoComplete='off'
            value={draft}
            aria-label={t('start.newTag')}
            placeholder={t('start.newTag')}
            className={cn(field, blurred && 'blurred')}
            onChange={(event) => setDraft(event.target.value)}
          />
          <Button type='submit' size='sm' className='h-8 text-[11px]' disabled={!draft.trim()}>
            {t('start.addTag')}
          </Button>
        </form>
      </DialogContent>
    </Dialog>
  )
}
