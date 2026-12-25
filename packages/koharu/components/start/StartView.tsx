'use client'

import {
  DndContext,
  DragOverlay,
  PointerSensor,
  pointerWithin,
  useDraggable,
  useDroppable,
  useSensor,
  useSensors,
} from '@dnd-kit/core'
import { useMutation } from '@tanstack/react-query'
import { useVirtualizer } from '@tanstack/react-virtual'
import {
  BookImage,
  Folder,
  FolderPlus,
  Library,
  MoreHorizontal,
  Plus,
  Settings,
  Tag,
  Trash2,
} from 'lucide-react'
import { Fragment, useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { ListSearch } from '@/components/controls/PickerSearch'
import { Gallery } from '@/components/start/Gallery'
import { MoveDialog, NameDialog, TagsDialog } from '@/components/start/LibraryDialogs'
import { besidePointer } from '@/lib/drag'
import { useGallery } from '@/lib/gallery'
import { canMove, folderOf, isWithin, titleOf, useLibrary } from '@/lib/library'
import { errorMessage, pageKey, projectKey, projectsKey, refresh, useProjects } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type LibraryEntry } from '@koharu/ipc/protocol'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogMedia,
  AlertDialogTitle,
} from '@koharu/ui/components/alert-dialog'
import { Badge } from '@koharu/ui/components/badge'
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from '@koharu/ui/components/breadcrumb'
import { Button } from '@koharu/ui/components/button'
import { useComboboxFilter } from '@koharu/ui/components/combobox'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@koharu/ui/components/dropdown-menu'
import { Input } from '@koharu/ui/components/input'
import { ScrollArea } from '@koharu/ui/components/scroll-area'
import { ToggleGroup, ToggleGroupItem } from '@koharu/ui/components/toggle-group'
import { Tooltip, TooltipContent, TooltipTrigger } from '@koharu/ui/components/tooltip'
import { cn } from '@koharu/ui/lib/utils'

/** What the user asked for that a dialog finishes. */
type Asked =
  | { action: 'newFolder' }
  | { action: 'rename' | 'move' | 'tags' | 'delete'; entry: LibraryEntry }

export function StartView() {
  const { t } = useTranslation()
  const setSettingsOpen = useKoharuStore((state) => state.setSettingsOpen)
  const galleryOpen = useKoharuStore((state) => state.galleryOpen)
  const setGalleryOpen = useKoharuStore((state) => state.setGalleryOpen)
  const setReading = useKoharuStore((state) => state.setReading)
  const list = useProjects()
  const entries = list.data ?? []
  const folders = new Set(
    entries.filter((entry) => entry.kind === 'folder').map(({ name }) => name),
  )
  // One removed outside Koharu leaves the nearest folder that's still there.
  let folder = useLibrary((state) => state.folder)
  while (folder !== '' && !folders.has(folder)) folder = folderOf(folder)
  const [query, setQuery] = useState('')
  const [chosenTags, setChosenTags] = useState<string[]>([])
  const tags = [...new Set(entries.flatMap((entry) => entry.tags))].sort((left, right) =>
    left.localeCompare(right, undefined, { numeric: true }),
  )
  const filterTags = chosenTags.filter((tag) => tags.includes(tag))
  const filter = useComboboxFilter()
  // A search or a tag looks through the whole library, and says where each match is.
  const searching = query.trim() !== '' || filterTags.length > 0
  const matches = entries.filter((entry) =>
    searching
      ? filterTags.every((tag) => entry.tags.includes(tag)) &&
        [entry.name, ...entry.tags].some((text) => filter.contains(text, query))
      : folderOf(entry.name) === folder,
  )
  const [name, setName] = useState('')
  const [asked, setAsked] = useState<Asked | null>(null)
  const enter = (next: string) => {
    useLibrary.setState({ folder: next })
    setQuery('')
    setChosenTags([])
  }
  const creation = useMutation({
    mutationFn: (title: string) => commands.create(folder, title),
    onMutate: () => setReading(false),
    onSuccess: async () => {
      await refresh(projectKey, pageKey)
      setName('')
    },
  })
  const opening = useMutation({
    mutationFn: (projectName: string) => commands.open(projectName),
    onMutate: () => setReading(false),
    onSuccess: () => refresh(projectKey, pageKey),
  })
  const folderCreation = useMutation({
    mutationFn: (title: string) => commands.createFolder(folder, title),
    onSuccess: async () => {
      await refresh(projectsKey)
      setAsked(null)
    },
  })
  const move = useMutation({
    mutationFn: (to: { entry: LibraryEntry; folder: string; title: string }) =>
      commands.moveEntry(to.entry.kind, to.entry.name, to.folder, to.title),
    onSuccess: async (moved, { entry: { kind, name: from } }) => {
      useGallery.getState().move(kind, from, moved)
      if (kind === 'folder' && (folder === from || isWithin(folder, from))) {
        useLibrary.setState({ folder: moved + folder.slice(from.length) })
      }
      await refresh(projectsKey)
      setAsked(null)
    },
  })
  const tagging = useMutation({
    // One after another, so the last one chosen is the one kept.
    scope: { id: 'tags' },
    mutationFn: ({ entry, given }: { entry: LibraryEntry; given: string[] }) =>
      commands.tagEntry(entry.kind, entry.name, given),
    onError: () => setAsked(null),
    onSettled: () => refresh(projectsKey),
  })
  const deletion = useMutation({
    mutationFn: (entry: LibraryEntry) => commands.deleteEntry(entry.kind, entry.name),
    // A folder that stays, for a file Koharu didn't make, has lost its projects all the same.
    onSettled: async () => {
      await refresh(projectsKey)
      setAsked(null)
    },
  })
  const busy =
    list.isFetching ||
    creation.isPending ||
    opening.isPending ||
    folderCreation.isPending ||
    move.isPending ||
    tagging.isPending ||
    deletion.isPending

  const [dragged, setDragged] = useState<LibraryEntry | null>(null)
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }))
  const drop = (target: string | undefined) => {
    setDragged(null)
    if (dragged && target !== undefined && canMove(dragged, target)) {
      move.mutate({ entry: dragged, folder: target, title: titleOf(dragged.name) })
    }
  }

  const createProject = (event: FormEvent) => {
    event.preventDefault()
    const projectName = name.trim()
    if (projectName && !busy) creation.mutate(projectName)
  }

  return (
    <>
      {/* The page scrolls only in a window too short for the panel, which otherwise fills the
          window, its list scrolling inside it. */}
      <main className='min-h-0 flex-1 overflow-y-auto bg-[var(--surface-canvas)]'>
        <section
          className='mx-auto flex min-h-full w-full max-w-[960px] flex-col px-6 py-10 sm:px-10 sm:py-14'
          aria-labelledby='start-title'
        >
          <header className='flex items-start justify-between gap-6'>
            <div>
              <h1 id='start-title' className='text-[24px] font-semibold tracking-[-0.03em]'>
                {t('start.title')}
              </h1>
              <p className='mt-1 text-[12px] leading-5 text-muted-foreground'>
                {t('start.description')}
              </p>
            </div>
            <div className='flex shrink-0 items-center gap-2'>
              <ToggleGroup
                value={[galleryOpen ? 'gallery' : 'projects']}
                onValueChange={([next]) => next && setGalleryOpen(next === 'gallery')}
                aria-label={t('start.views')}
                className='rounded-lg border border-input bg-background p-0.5'
              >
                <ToggleGroupItem
                  value='projects'
                  className='h-7 gap-1.5 px-2.5 text-[10px] text-muted-foreground aria-pressed:bg-primary aria-pressed:text-primary-foreground hover:aria-pressed:bg-primary/90'
                >
                  <Folder className='size-3' /> {t('start.projectList')}
                </ToggleGroupItem>
                <ToggleGroupItem
                  value='gallery'
                  className='h-7 gap-1.5 px-2.5 text-[10px] text-muted-foreground aria-pressed:bg-primary aria-pressed:text-primary-foreground hover:aria-pressed:bg-primary/90'
                >
                  <Library className='size-3' /> {t('gallery.title')}
                </ToggleGroupItem>
              </ToggleGroup>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type='button'
                      variant='ghost'
                      size='icon-sm'
                      className='size-8 shrink-0 text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground'
                      aria-label={t('menu.settings')}
                      onClick={() => setSettingsOpen(true)}
                    />
                  }
                >
                  <Settings className='size-4' />
                </TooltipTrigger>
                <TooltipContent side='bottom'>{t('menu.settings')}</TooltipContent>
              </Tooltip>
            </div>
          </header>

          {/* A 0 px basis, not flex-1's 0 %, which a column of no set height reads as the
              panel's content, so the panel takes the window's height and its list scrolls. */}
          {galleryOpen && <Gallery />}
          <div
            hidden={galleryOpen}
            className='mt-7 grid min-h-[390px] grow basis-0 grid-rows-[auto_minmax(0,1fr)] overflow-hidden rounded-2xl border border-border/80 bg-[var(--surface-panel)] md:grid-cols-[300px_minmax(0,1fr)] md:grid-rows-[minmax(0,1fr)]'
          >
            <aside className='flex flex-col border-b border-border/80 bg-[var(--surface-titlebar)]/55 p-6 md:border-r md:border-b-0'>
              <span className='grid size-10 place-items-center rounded-xl bg-accent text-accent-foreground'>
                <FolderPlus className='size-[18px]' />
              </span>
              <h2 className='mt-5 text-[15px] font-semibold tracking-[-0.02em]'>
                {t('start.newProject')}
              </h2>
              <p className='mt-1 max-w-[30ch] text-[11px] leading-[1.6] text-muted-foreground'>
                {t('start.newDescription')}
              </p>

              <form className='mt-6 grid gap-2.5' onSubmit={createProject}>
                <label htmlFor='project-name' className='text-[10px] font-medium text-foreground'>
                  {t('start.projectName')}
                </label>
                <Input
                  id='project-name'
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder={t('start.projectNamePlaceholder')}
                  aria-label={t('start.projectName')}
                  autoComplete='off'
                  disabled={busy}
                  className='h-9 bg-background text-[11px]'
                />
                <Button
                  type='submit'
                  size='sm'
                  className='h-9 justify-center gap-1.5 text-[11px]'
                  disabled={!name.trim() || busy}
                >
                  <Plus className='size-3.5' />
                  {t('start.create')}
                </Button>
              </form>

              <p className='mt-auto pt-8 text-[10px] leading-4 text-muted-foreground'>
                {t('start.storageHint')}
              </p>
            </aside>

            <section
              className='flex min-h-[320px] min-w-0 flex-col'
              aria-labelledby='project-list-title'
            >
              <DndContext
                sensors={sensors}
                collisionDetection={pointerWithin}
                onDragStart={({ active }) => setDragged(active.data.current?.entry ?? null)}
                onDragCancel={() => setDragged(null)}
                onDragEnd={({ over }) => drop(over?.data.current?.folder)}
              >
                <header className='flex h-14 shrink-0 items-center gap-2 border-b border-border/70 px-5'>
                  <h2 id='project-list-title' className='truncate text-[12px] font-semibold'>
                    {t('start.yourProjects')}
                  </h2>
                  <span className='rounded-full bg-muted px-2 py-0.5 text-[9px] text-muted-foreground tabular-nums'>
                    {countIn(entries, folder)}
                  </span>
                  <div className='ml-auto flex min-w-0 items-center gap-1.5'>
                    {tags.length > 0 && (
                      <TagFilter tags={tags} chosen={filterTags} onChoose={setChosenTags} />
                    )}
                    {entries.length > 0 && (
                      <ListSearch
                        query={query}
                        label={t('start.search')}
                        className='w-48'
                        onChange={setQuery}
                      />
                    )}
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <Button
                            type='button'
                            variant='ghost'
                            size='icon-sm'
                            className='size-7 shrink-0 text-muted-foreground hover:text-foreground'
                            aria-label={t('start.newFolder')}
                            disabled={busy}
                            onClick={() => setAsked({ action: 'newFolder' })}
                          />
                        }
                      >
                        <FolderPlus className='size-3.5' />
                      </TooltipTrigger>
                      <TooltipContent>{t('start.newFolder')}</TooltipContent>
                    </Tooltip>
                  </div>
                </header>
                {folder !== '' && <Trail folder={folder} dragged={dragged} onEnter={enter} />}

                {/* Outside the scroll area, whose content takes only its children's
                    height, so these fill the space under the header; a bottom padding
                    as tall as the header centres them on the whole panel. */}
                {list.isFetching && entries.length === 0 ? (
                  <p
                    className='grid flex-1 place-items-center pb-14 text-[11px] text-muted-foreground'
                    aria-busy
                  >
                    {t('start.loadingProjects')}
                  </p>
                ) : list.isError ? (
                  <Empty
                    title={t('start.listFailed')}
                    description={errorMessage(list.error)}
                    className='break-words select-text'
                  />
                ) : matches.length > 0 ? (
                  // Anew for each folder and search, so each list starts at its top.
                  <EntryList
                    key={JSON.stringify([folder, query, filterTags])}
                    entries={matches}
                    all={entries}
                    located={searching}
                    dragged={dragged}
                    fetching={list.isFetching}
                    busy={busy}
                    onOpen={(entry) => {
                      if (entry.kind === 'folder') enter(entry.name)
                      else if (!busy) opening.mutate(entry.name)
                    }}
                    onAsk={setAsked}
                  />
                ) : searching ? (
                  <p
                    className='grid flex-1 place-items-center px-6 pb-14 text-center text-[11px] text-muted-foreground'
                    role='status'
                  >
                    {t('start.noResults')}
                  </p>
                ) : folder !== '' ? (
                  <Empty
                    title={t('start.emptyFolderTitle')}
                    description={t('start.emptyFolderDescription')}
                  />
                ) : (
                  <Empty title={t('start.emptyTitle')} description={t('start.emptyDescription')} />
                )}
                <DragOverlay dropAnimation={null} modifiers={[besidePointer]}>
                  {dragged && (
                    <div className='w-fit max-w-56 truncate rounded-md border border-border bg-popover px-2 py-1 text-[11px] font-medium shadow-sm'>
                      {titleOf(dragged.name)}
                    </div>
                  )}
                </DragOverlay>
              </DndContext>
            </section>
          </div>
        </section>
      </main>

      {asked?.action === 'newFolder' && (
        <NameDialog
          title={t('start.newFolder')}
          label={t('start.folderName')}
          action={t('start.create')}
          busy={busy}
          onName={(title) => folderCreation.mutate(title)}
          onClose={() => setAsked(null)}
        />
      )}
      {asked?.action === 'rename' && (
        <NameDialog
          title={t('styles.rename')}
          label={t(asked.entry.kind === 'folder' ? 'start.folderName' : 'start.projectName')}
          action={t('styles.rename')}
          name={titleOf(asked.entry.name)}
          busy={busy}
          onName={(title) =>
            move.mutate({ entry: asked.entry, folder: folderOf(asked.entry.name), title })
          }
          onClose={() => setAsked(null)}
        />
      )}
      {asked?.action === 'move' && (
        <MoveDialog
          entry={asked.entry}
          folders={[...folders]}
          busy={busy}
          onMove={(target) =>
            move.mutate({ entry: asked.entry, folder: target, title: titleOf(asked.entry.name) })
          }
          onClose={() => setAsked(null)}
        />
      )}
      {asked?.action === 'tags' && (
        <TagsDialog
          entry={asked.entry}
          known={tags}
          onTag={(given) => tagging.mutate({ entry: asked.entry, given })}
          onClose={() => setAsked(null)}
        />
      )}
      {asked?.action === 'delete' && (
        <AlertDialog open onOpenChange={(open) => !open && !busy && setAsked(null)}>
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogMedia className='bg-destructive/10 text-destructive'>
                <Trash2 className='size-5' />
              </AlertDialogMedia>
              <AlertDialogTitle>
                {t(asked.entry.kind === 'folder' ? 'start.deleteFolderTitle' : 'start.deleteTitle')}
              </AlertDialogTitle>
              <AlertDialogDescription className='min-w-0 [overflow-wrap:anywhere]'>
                {asked.entry.kind === 'folder'
                  ? t('start.deleteFolderDescription', {
                      name: titleOf(asked.entry.name),
                      count: countIn(entries, asked.entry.name),
                    })
                  : t('start.deleteDescription', { name: titleOf(asked.entry.name) })}
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel disabled={busy}>{t('common.cancel')}</AlertDialogCancel>
              <AlertDialogAction
                variant='destructive'
                disabled={busy}
                aria-busy={busy}
                onClick={() => !busy && deletion.mutate(asked.entry)}
              >
                {busy
                  ? t('start.deleting')
                  : t(
                      asked.entry.kind === 'folder'
                        ? 'start.deleteFolderAction'
                        : 'start.deleteAction',
                    )}
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      )}
    </>
  )
}

/** How many projects are in `folder`, however deep. */
function countIn(entries: LibraryEntry[], folder: string): number {
  return entries.filter(({ kind, name }) => kind === 'project' && isWithin(name, folder)).length
}

function Empty({
  title,
  description,
  className,
}: {
  title: string
  description: string
  className?: string
}) {
  return (
    <div className='grid flex-1 place-items-center px-6 pb-14 text-center' role='status'>
      <div className='max-w-full min-w-0'>
        <span className='mx-auto grid size-11 place-items-center rounded-xl bg-muted text-muted-foreground'>
          <Folder className='size-[18px]' />
        </span>
        <p className='mt-3 text-[12px] font-medium'>{title}</p>
        <p className={cn('mt-1 text-[10px] leading-4 text-muted-foreground', className)}>
          {description}
        </p>
      </div>
    </div>
  )
}

/** Picks the tags a folder or project must all have to be listed. */
function TagFilter({
  tags,
  chosen,
  onChoose,
}: {
  tags: string[]
  chosen: string[]
  onChoose: (tags: string[]) => void
}) {
  const { t } = useTranslation()
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            type='button'
            variant='ghost'
            size='sm'
            className={cn(
              'h-7 max-w-36 min-w-7 gap-1.5 px-2 text-[11px] font-normal text-muted-foreground hover:text-foreground',
              chosen.length > 0 && 'bg-accent text-accent-foreground',
            )}
            aria-label={t('start.filterByTag')}
          />
        }
      >
        <Tag className='size-3.5' />
        {chosen.length > 0 && <span className='truncate'>{chosen.join(', ')}</span>}
      </DropdownMenuTrigger>
      <DropdownMenuContent align='end' className='max-h-72 w-auto max-w-64 min-w-32'>
        {tags.map((tag) => (
          <DropdownMenuCheckboxItem
            key={tag}
            checked={chosen.includes(tag)}
            onCheckedChange={(checked) =>
              onChoose(checked ? [...chosen, tag] : chosen.filter((other) => other !== tag))
            }
          >
            <span className='truncate'>{tag}</span>
          </DropdownMenuCheckboxItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** The way to the folder shown, whose steps open on a click and take a dropped row. */
function Trail({
  folder,
  dragged,
  onEnter,
}: {
  folder: string
  dragged: LibraryEntry | null
  onEnter: (folder: string) => void
}) {
  const { t } = useTranslation()
  const parts = folder.split('/')
  return (
    <Breadcrumb
      aria-label={t('start.trail')}
      className='flex h-9 shrink-0 items-center border-b border-border/70 px-4'
    >
      <BreadcrumbList className='min-w-0 flex-nowrap gap-0.5 text-[11px]'>
        <Step folder='' label={t('start.projectList')} dragged={dragged} onEnter={onEnter} />
        {parts.map((part, index) => (
          <Fragment key={index}>
            <BreadcrumbSeparator className='shrink-0 rtl:-scale-x-100 [&>svg]:size-3' />
            {index < parts.length - 1 ? (
              <Step
                folder={parts.slice(0, index + 1).join('/')}
                label={part}
                dragged={dragged}
                onEnter={onEnter}
              />
            ) : (
              <BreadcrumbItem className='min-w-0'>
                <BreadcrumbPage className='truncate px-1 font-medium' title={part}>
                  {part}
                </BreadcrumbPage>
              </BreadcrumbItem>
            )}
          </Fragment>
        ))}
      </BreadcrumbList>
    </Breadcrumb>
  )
}

function Step({
  folder,
  label,
  dragged,
  onEnter,
}: {
  folder: string
  label: string
  dragged: LibraryEntry | null
  onEnter: (folder: string) => void
}) {
  const { setNodeRef, isOver } = useDroppable({ id: `step:${folder}`, data: { folder } })
  return (
    <BreadcrumbItem ref={setNodeRef} className='min-w-0'>
      <BreadcrumbLink
        render={<button type='button' />}
        className={cn(
          'truncate rounded-sm px-1 py-0.5 outline-none focus-visible:ring-2 focus-visible:ring-ring',
          isOver && dragged && canMove(dragged, folder) && 'bg-accent text-accent-foreground',
        )}
        title={label}
        onClick={() => onEnter(folder)}
      >
        {label}
      </BreadcrumbLink>
    </BreadcrumbItem>
  )
}

const rowHeight = 52

/** The folders and projects, each opening on a click. Only the rows in view exist, as a library
 * can hold thousands of projects. They're placed by `top`, as dnd-kit leaves a transform out of
 * where a row takes a drop. */
function EntryList({
  entries,
  all,
  located,
  dragged,
  fetching,
  busy,
  onOpen,
  onAsk,
}: {
  entries: LibraryEntry[]
  /** The whole library, which a folder counts its projects in. */
  all: LibraryEntry[]
  /** Whether each row says where it is, as they aren't all in one folder. */
  located: boolean
  dragged: LibraryEntry | null
  fetching: boolean
  busy: boolean
  onOpen: (entry: LibraryEntry) => void
  onAsk: (asked: Asked) => void
}) {
  const { t } = useTranslation()
  const viewport = useRef<HTMLDivElement>(null)
  const virtualizer = useVirtualizer({
    count: entries.length,
    getScrollElement: () => viewport.current,
    getItemKey: (index) => {
      const entry = entries[index]
      return entry ? `${entry.kind}:${entry.name}` : index
    },
    estimateSize: () => rowHeight,
    gap: 2,
    paddingStart: 8,
    paddingEnd: 8,
    overscan: 8,
  })
  const { startIndex = 0, endIndex = 0 } = virtualizer.range ?? {}

  return (
    <ScrollArea
      viewportRef={viewport}
      className='min-h-0 flex-1'
      viewportClassName='px-2'
      aria-busy={fetching}
    >
      <ul
        aria-label={t('start.projectList')}
        className='relative'
        style={{ height: virtualizer.getTotalSize() }}
      >
        {virtualizer.getVirtualItems().map((row) => {
          const entry = entries[row.index]
          if (entry === undefined) return null
          return (
            <EntryRow
              key={row.key}
              entry={entry}
              detail={
                located
                  ? folderOf(entry.name).replaceAll('/', ' / ') || t('start.projectList')
                  : entry.kind === 'folder'
                    ? t('start.folderProjects', { count: countIn(all, entry.name) })
                    : t('start.projectKind')
              }
              size={entries.length}
              index={row.index}
              top={row.start}
              inView={row.index >= startIndex && row.index <= endIndex}
              dragged={dragged}
              busy={busy}
              onOpen={() => onOpen(entry)}
              onAsk={onAsk}
            />
          )
        })}
      </ul>
    </ScrollArea>
  )
}

/** The tags a row shows before it only counts the rest. */
const shownTags = 3

/** A folder or project, with what can be done to it in its menu. Dragging it onto a folder, or onto
 * a step of the trail, moves it there. */
function EntryRow({
  entry,
  detail,
  size,
  index,
  top,
  inView,
  dragged,
  busy,
  onOpen,
  onAsk,
}: {
  entry: LibraryEntry
  detail: string
  size: number
  index: number
  top: number
  /** Whether it shows, and so takes a drop: the rows kept ready past the list's edges lie under
   * what's around it. */
  inView: boolean
  dragged: LibraryEntry | null
  busy: boolean
  onOpen: () => void
  onAsk: (asked: Asked) => void
}) {
  const { t } = useTranslation()
  const folder = entry.kind === 'folder'
  const id = `${entry.kind}:${entry.name}`
  const { setNodeRef: setDragRef, listeners } = useDraggable({
    id,
    data: { entry },
    disabled: busy,
  })
  const { setNodeRef: setDropRef, isOver } = useDroppable({
    id,
    data: { folder: entry.name },
    disabled: !folder || !inView,
  })
  const title = titleOf(entry.name)
  const Icon = folder ? Folder : BookImage

  return (
    <li
      ref={(row) => {
        setDragRef(row)
        setDropRef(row)
      }}
      aria-setsize={size}
      aria-posinset={index + 1}
      className={cn(
        'group absolute inset-x-0 flex h-13 min-w-0 items-center rounded-lg hover:bg-foreground/[0.045]',
        isOver && dragged && canMove(dragged, entry.name) && 'bg-accent hover:bg-accent',
      )}
      style={{ top }}
    >
      {/* Only this drags the row, whose menu's presses reach the row too. */}
      <button
        type='button'
        {...listeners}
        className='flex h-full min-w-0 flex-1 items-center gap-3 rounded-lg px-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset'
        onClick={onOpen}
        disabled={busy}
      >
        <span
          className={cn(
            'grid size-8 shrink-0 place-items-center rounded-lg',
            folder ? 'bg-accent text-accent-foreground' : 'bg-muted text-muted-foreground',
          )}
        >
          <Icon className='size-4' />
        </span>
        <span className='min-w-0 flex-1'>
          <span className='block truncate text-[11px] font-medium' title={title}>
            {title}
          </span>
          <span className='mt-0.5 block truncate text-[9px] text-muted-foreground'>{detail}</span>
        </span>
        {entry.tags.length > 0 && (
          <span className='flex max-w-[45%] shrink-0 items-center gap-1'>
            {entry.tags.slice(0, shownTags).map((tag) => (
              <Badge
                key={tag}
                variant='secondary'
                className='h-4.5 max-w-24 min-w-0 shrink px-1.5 text-[9px] font-normal'
              >
                <span className='truncate'>{tag}</span>
              </Badge>
            ))}
            {entry.tags.length > shownTags && (
              <span
                className='shrink-0 text-[9px] text-muted-foreground tabular-nums'
                title={entry.tags.slice(shownTags).join(', ')}
              >
                +{entry.tags.length - shownTags}
              </span>
            )}
          </span>
        )}
      </button>
      <DropdownMenu>
        <DropdownMenuTrigger
          render={
            <Button
              type='button'
              size='icon-sm'
              variant='ghost'
              className='mr-2 size-7 shrink-0 text-muted-foreground opacity-0 group-hover:opacity-100 hover:text-foreground focus-visible:opacity-100 aria-expanded:opacity-100'
              aria-label={t('navigator.actionsFor', { page: title })}
              disabled={busy}
            />
          }
        >
          <MoreHorizontal className='size-3.5' />
        </DropdownMenuTrigger>
        <DropdownMenuContent align='end' className='w-auto min-w-32'>
          <DropdownMenuItem onClick={() => onAsk({ action: 'rename', entry })}>
            {t('styles.rename')}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => onAsk({ action: 'move', entry })}>
            {t('start.moveTo')}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => onAsk({ action: 'tags', entry })}>
            {t('start.tags')}
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem
            variant='destructive'
            onClick={() => onAsk({ action: 'delete', entry })}
          >
            {t('navigator.delete')}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </li>
  )
}
