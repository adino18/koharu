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
  BookA,
  BookImage,
  ChevronRight,
  Folder,
  FolderOpen,
  FolderPlus,
  HardDrive,
  Library,
  LoaderCircle,
  MoreHorizontal,
  Plus,
  Settings,
  Tag,
  Trash2,
  TriangleAlert,
  type LucideIcon,
} from 'lucide-react'
import { Fragment, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { ListSearch } from '@/components/controls/PickerSearch'
import { Gallery } from '@/components/start/Gallery'
import { GlossaryDialog } from '@/components/start/GlossaryDialog'
import { MoveDialog, NameDialog, TagsDialog } from '@/components/start/LibraryDialogs'
import { useBlurred, useBlurredName } from '@/lib/blur'
import { besidePointer } from '@/lib/drag'
import { useGallery } from '@/lib/gallery'
import {
  canMove,
  folderOf,
  isUnfolded,
  isWithin,
  locationOf,
  setUnfolded,
  titleOf,
  useLibrary,
} from '@/lib/library'
import {
  errorMessage,
  locationsKey,
  pageKey,
  projectKey,
  projectsKey,
  refresh,
  send,
  showError,
  useLocations,
  useProjects,
} from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type LibraryEntry, type LibraryLocation } from '@koharu/ipc/protocol'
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
  | { action: 'newFolder'; folder: string }
  | { action: 'rename' | 'move' | 'tags' | 'delete'; entry: LibraryEntry }
  | { action: 'removeLocation'; location: Location }
  | { action: 'glossary'; folder: string }

/** A projects folder, with what's in it as far as it's been read. */
interface Location extends LibraryLocation {
  /** What it's called: the end of its path, as much as sets it apart from the others. */
  label: string
  entries: LibraryEntry[]
  reading: boolean
  /** Why it can't be read, as on an unplugged drive. */
  error: string | null
}

/** The last `count` parts of a location's path: with one, its folder's name. */
function tailOf({ path }: LibraryLocation, count = 1): string {
  const separator = path.includes('\\') ? '\\' : '/'
  return path.split(separator).filter(Boolean).slice(-count).join(separator) || path
}

/** The library's locations, Koharu's own first. */
function useLibraryLocations(): Location[] {
  const locations = useLocations().data ?? []
  const lists = useProjects(locations.map(({ name }) => name))
  return locations.map((location, index) => {
    const list = lists[index]
    const others = locations.filter((other) => other !== location)
    let parts = 1
    while (
      tailOf(location, parts) !== tailOf(location, parts + 1) &&
      others.some((other) => tailOf(other, parts) === tailOf(location, parts))
    ) {
      parts += 1
    }
    return {
      ...location,
      label: tailOf(location, parts),
      entries: list.isError ? [] : (list.data ?? []),
      reading: list.isFetching,
      error: list.isError ? errorMessage(list.error) : null,
    }
  })
}

export function StartView() {
  const { t } = useTranslation()
  const setSettingsOpen = useKoharuStore((state) => state.setSettingsOpen)
  const galleryOpen = useKoharuStore((state) => state.galleryOpen)
  const setGalleryOpen = useKoharuStore((state) => state.setGalleryOpen)
  const setReading = useKoharuStore((state) => state.setReading)
  const blurred = useBlurred()
  const blurredName = useBlurredName()
  const locations = useLibraryLocations()
  const several = locations.length > 1
  const entries = locations.flatMap((location) => location.entries)
  const folders = new Set(
    entries.filter((entry) => entry.kind === 'folder').map(({ name }) => name),
  )
  // One removed outside Koharu leaves the nearest folder that's still there, and Koharu's own is
  // the top while it's the only location.
  let folder = useLibrary((state) => state.folder)
  while (folder && folder !== locationOf(folder) && !folders.has(folder)) folder = folderOf(folder)
  const location = locations.find(({ name }) => folder !== null && name === locationOf(folder))
  if (!location || !several) folder = several ? null : (folder ?? '')
  // Where a new project goes with no folder shown to put it in.
  const into = folder ?? locations.find((location) => location.default)?.name ?? ''
  const [query, setQuery] = useState('')
  const [chosenTags, setChosenTags] = useState<string[]>([])
  const tags = [...new Set(entries.flatMap((entry) => entry.tags))].sort((left, right) =>
    left.localeCompare(right, undefined, { numeric: true }),
  )
  const filterTags = chosenTags.filter((tag) => tags.includes(tag))
  const filter = useComboboxFilter()
  // A search or a tag looks through the whole library, and says where each match is.
  const searching = query.trim() !== '' || filterTags.length > 0
  const turned = useLibrary((state) => state.turned)
  const inside = Map.groupBy(entries, (entry) => folderOf(entry.name))
  /** What's in `name`, each folder that's unfolded with what's in it under it. */
  const listed = (name: string): LibraryEntry[] =>
    (inside.get(name) ?? []).flatMap((entry) =>
      entry.kind === 'folder' && isUnfolded(turned, entry.name)
        ? [entry, ...listed(entry.name)]
        : [entry],
    )
  const rows = searching
    ? entries.filter(
        (entry) =>
          filterTags.every((tag) => entry.tags.includes(tag)) &&
          [entry.name, ...entry.tags].some((text) => filter.contains(text, query)),
      )
    : folder === null
      ? locations.flatMap((location) => [
          location,
          ...(isUnfolded(turned, location.name) ? listed(location.name) : []),
        ])
      : listed(folder)
  const [name, setName] = useState('')
  const [asked, setAsked] = useState<Asked | null>(null)
  const enter = (next: string | null) => {
    useLibrary.setState({ folder: next })
    setQuery('')
    setChosenTags([])
  }
  const creation = useMutation({
    mutationFn: (title: string) => commands.create(into, title),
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
    mutationFn: (to: { folder: string; title: string }) =>
      commands.createFolder(to.folder, to.title),
    onSuccess: async (_answer, { folder }) => {
      await refresh(projectsKey(locationOf(folder)))
      setUnfolded(folder, true)
      setAsked(null)
    },
  })
  const move = useMutation({
    mutationFn: (to: { entry: LibraryEntry; folder: string; title: string }) =>
      commands.moveEntry(to.entry.kind, to.entry.name, to.folder, to.title),
    onSuccess: async ({ name: to, kept }, { entry: { kind, name: from } }) => {
      useGallery.getState().move(kind, from, to)
      if (kind === 'folder') {
        const moved = (name: string) =>
          name === from || isWithin(name, from) ? to + name.slice(from.length) : name
        useLibrary.setState({ folder: folder && moved(folder), turned: turned.map(moved) })
      }
      await refresh(projectsKey(locationOf(from)), projectsKey(locationOf(to)))
      setAsked(null)
      if (kept !== null) showError(t('start.movedPartly'), kept)
    },
  })
  const tagging = useMutation({
    // One after another, so the last one chosen is the one kept.
    scope: { id: 'tags' },
    mutationFn: ({ entry, given }: { entry: LibraryEntry; given: string[] }) =>
      commands.tagEntry(entry.kind, entry.name, given),
    onError: () => setAsked(null),
    onSettled: (_answer, _error, { entry }) => refresh(projectsKey(locationOf(entry.name))),
  })
  const deletion = useMutation({
    mutationFn: (entry: LibraryEntry) => commands.deleteEntry(entry.kind, entry.name),
    // A folder that stays, for a file Koharu didn't make, has lost its projects all the same.
    onSettled: async (_answer, _error, entry) => {
      await refresh(projectsKey(locationOf(entry.name)))
      setAsked(null)
    },
  })
  const addition = useMutation({
    mutationFn: () => commands.addLocation(),
    onSuccess: async (added) => {
      if (added === null) return
      await refresh(locationsKey)
      enter(null)
    },
  })
  const removal = useMutation({
    mutationFn: ({ name }: LibraryLocation) => commands.removeLocation(name),
    onSuccess: async () => {
      await refresh(locationsKey)
      setAsked(null)
    },
  })
  const choice = useMutation({
    mutationFn: ({ name }: LibraryLocation) => commands.setDefaultLocation(name),
    onSuccess: () => refresh(locationsKey),
  })
  const busy =
    creation.isPending ||
    opening.isPending ||
    folderCreation.isPending ||
    move.isPending ||
    tagging.isPending ||
    deletion.isPending ||
    addition.isPending ||
    removal.isPending ||
    choice.isPending
  // What's shown isn't all read yet.
  const reading = (location ? [location] : locations).some((location) => location.reading)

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
                  className={cn('h-9 bg-background text-[11px]', blurred && 'blurred')}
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
                    {folder === null
                      ? entries.filter(({ kind }) => kind === 'project').length
                      : countIn(entries, folder)}
                  </span>
                  {move.isPending && (
                    <span
                      role='status'
                      className='flex min-w-0 items-center gap-1.5 text-[10px] text-muted-foreground'
                    >
                      <LoaderCircle className='size-3 shrink-0 animate-spin' />
                      <span className='truncate'>{t('start.moving')}</span>
                    </span>
                  )}
                  <div className='ml-auto flex min-w-0 items-center gap-1.5'>
                    {tags.length > 0 && (
                      <TagFilter tags={tags} chosen={filterTags} onChoose={setChosenTags} />
                    )}
                    {entries.length > 0 && (
                      <ListSearch
                        query={query}
                        label={t('start.search')}
                        blurred={blurred}
                        className='w-48'
                        onChange={setQuery}
                      />
                    )}
                    <HeaderButton
                      label={t('start.newFolder')}
                      icon={FolderPlus}
                      disabled={busy}
                      onClick={() => setAsked({ action: 'newFolder', folder: into })}
                    />
                    {folder !== null && folder !== locationOf(folder) && (
                      <HeaderButton
                        label={t('menu.glossary')}
                        icon={BookA}
                        disabled={busy}
                        onClick={() => setAsked({ action: 'glossary', folder })}
                      />
                    )}
                    {folder !== null && (
                      <HeaderButton
                        label={t('start.showInFiles')}
                        icon={FolderOpen}
                        disabled={busy || location?.error != null}
                        onClick={() => send(commands.showInFiles, 'folder', folder)}
                      />
                    )}
                    {folder === (several ? null : '') && (
                      <HeaderButton
                        label={t('start.addLocation')}
                        icon={HardDrive}
                        disabled={busy}
                        onClick={() => addition.mutate()}
                      />
                    )}
                  </div>
                </header>
                {folder !== null && (several || folder !== '') && (
                  <Trail
                    folder={folder}
                    location={several ? location : undefined}
                    dragged={dragged}
                    onEnter={enter}
                  />
                )}

                {/* Outside the scroll area, whose content takes only its children's
                    height, so these fill the space under the header; a bottom padding
                    as tall as the header centres them on the whole panel. */}
                {(reading || locations.length === 0) && rows.length === 0 ? (
                  <p
                    className='grid flex-1 place-items-center pb-14 text-[11px] text-muted-foreground'
                    aria-busy
                  >
                    {t('start.loadingProjects')}
                  </p>
                ) : location && location.error !== null && !searching ? (
                  <Empty
                    title={t('start.listFailed')}
                    description={location.error}
                    className='break-words select-text'
                  />
                ) : rows.length > 0 ? (
                  // Anew for each folder and search, so each list starts at its top.
                  <EntryList
                    key={JSON.stringify([folder, query, filterTags])}
                    rows={rows}
                    all={entries}
                    under={folder}
                    located={searching}
                    locations={several ? locations : []}
                    dragged={dragged}
                    fetching={reading}
                    busy={busy}
                    onOpen={(row) => {
                      if ('path' in row) {
                        enter(row.name)
                        // It may be back.
                        if (row.error !== null) void refresh(projectsKey(row.name))
                      } else if (row.kind === 'folder') enter(row.name)
                      else if (!busy) opening.mutate(row.name)
                    }}
                    onDefault={(location) => choice.mutate(location)}
                    onAsk={setAsked}
                  />
                ) : searching ? (
                  <p
                    className='grid flex-1 place-items-center px-6 pb-14 text-center text-[11px] text-muted-foreground'
                    role='status'
                  >
                    {t('start.noResults')}
                  </p>
                ) : several || folder !== '' ? (
                  <Empty
                    title={t('start.emptyFolderTitle')}
                    description={t('start.emptyFolderDescription')}
                  />
                ) : (
                  <Empty title={t('start.emptyTitle')} description={t('start.emptyDescription')} />
                )}
                <DragOverlay dropAnimation={null} modifiers={[besidePointer]}>
                  {dragged && (
                    <div className='w-fit max-w-56 rounded-md border border-border bg-popover px-2 py-1 text-[11px] font-medium shadow-sm'>
                      <span className={cn('block truncate', blurred && 'blurred')}>
                        {titleOf(dragged.name)}
                      </span>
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
          onName={(title) => folderCreation.mutate({ folder: asked.folder, title })}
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
          folders={[
            ...locations.filter(({ error }) => error === null).map(({ name }) => name),
            ...folders,
          ]}
          labels={several ? new Map(locations.map(({ name, label }) => [name, label])) : null}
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
      {asked?.action === 'glossary' && (
        <GlossaryDialog folder={asked.folder} onClose={() => setAsked(null)} />
      )}
      {asked?.action === 'removeLocation' && (
        <AlertDialog open onOpenChange={(open) => !open && !busy && setAsked(null)}>
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogTitle>{t('start.removeLocationTitle')}</AlertDialogTitle>
              <AlertDialogDescription className='min-w-0 [overflow-wrap:anywhere]'>
                {t('start.removeLocationDescription', { path: asked.location.path })}
              </AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel disabled={busy}>{t('common.cancel')}</AlertDialogCancel>
              <AlertDialogAction
                disabled={busy}
                onClick={() => !busy && removal.mutate(asked.location)}
              >
                {t('start.removeLocation')}
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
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
                      name: blurredName(titleOf(asked.entry.name)),
                      count: countIn(entries, asked.entry.name),
                    })
                  : t('start.deleteDescription', {
                      name: blurredName(titleOf(asked.entry.name)),
                    })}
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

/** A button of the list's header, which its tooltip names. */
function HeaderButton({
  label,
  icon: Icon,
  disabled,
  onClick,
}: {
  label: string
  icon: LucideIcon
  disabled: boolean
  onClick: () => void
}) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            type='button'
            variant='ghost'
            size='icon-sm'
            className='size-7 shrink-0 text-muted-foreground hover:text-foreground'
            aria-label={label}
            disabled={disabled}
            onClick={onClick}
          />
        }
      >
        <Icon className='size-3.5' />
      </TooltipTrigger>
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  )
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
  const blurred = useBlurred()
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
        {chosen.length > 0 && (
          <span className={cn('truncate', blurred && 'blurred')}>{chosen.join(', ')}</span>
        )}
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
            <span className={cn('truncate', blurred && 'blurred')}>{tag}</span>
          </DropdownMenuCheckboxItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** The way to the folder shown, whose steps open on a click and take a dropped row. It starts at
 * the locations when there are several, whose `location` is the folder's. */
function Trail({
  folder,
  location,
  dragged,
  onEnter,
}: {
  folder: string
  location: Location | undefined
  dragged: LibraryEntry | null
  onEnter: (folder: string | null) => void
}) {
  const { t } = useTranslation()
  const blurred = useBlurred()
  // A folder's name is blurred, and where the locations are isn't.
  const steps: { folder: string | null; label: string; title?: string; blurred?: boolean }[] = []
  for (let at = folder; at !== locationOf(at); at = folderOf(at)) {
    const label = titleOf(at)
    steps.unshift({ folder: at, label, title: blurred ? undefined : label, blurred })
  }
  if (location) {
    steps.unshift({ folder: location.name, label: location.label, title: location.path })
  }
  const top = t('start.projectList')
  steps.unshift({ folder: location ? null : '', label: top, title: top })
  return (
    <Breadcrumb
      aria-label={t('start.trail')}
      className='flex h-9 shrink-0 items-center border-b border-border/70 px-4'
    >
      <BreadcrumbList className='min-w-0 flex-nowrap gap-0.5 text-[11px]'>
        {steps.map((step, index) => (
          <Fragment key={step.folder}>
            {index > 0 && (
              <BreadcrumbSeparator className='shrink-0 rtl:-scale-x-100 [&>svg]:size-3' />
            )}
            {index < steps.length - 1 ? (
              <Step {...step} dragged={dragged} onEnter={onEnter} />
            ) : (
              <BreadcrumbItem className='min-w-0'>
                <BreadcrumbPage
                  className={cn('truncate px-1 font-medium', step.blurred && 'blurred')}
                  title={step.title}
                >
                  {step.label}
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
  title,
  blurred = false,
  dragged,
  onEnter,
}: {
  folder: string | null
  label: string
  title?: string
  blurred?: boolean
  dragged: LibraryEntry | null
  onEnter: (folder: string | null) => void
}) {
  const { setNodeRef, isOver } = useDroppable({
    id: `step:${folder}`,
    data: { folder },
    // The locations are no folder.
    disabled: folder === null,
  })
  return (
    <BreadcrumbItem ref={setNodeRef} className='min-w-0'>
      <BreadcrumbLink
        render={<button type='button' />}
        className={cn(
          'truncate rounded-sm px-1 py-0.5 outline-none focus-visible:ring-2 focus-visible:ring-ring',
          isOver &&
            dragged &&
            folder !== null &&
            canMove(dragged, folder) &&
            'bg-accent text-accent-foreground',
          blurred && 'blurred',
        )}
        title={title}
        onClick={() => onEnter(folder)}
      >
        {label}
      </BreadcrumbLink>
    </BreadcrumbItem>
  )
}

/** How far in `name` is, from its location. */
const depthOf = (name: string) => (name === locationOf(name) ? 0 : name.split('/').length)

const rowHeight = 52
/** The height of a location's row with a line more, for why it can't be read. */
const unreadableHeight = 68

/** The folders and projects, each opening on a click, under their locations' rows where those are
 * among them, and what's in an unfolded folder under its row. Only the rows in view exist, as a
 * library can hold thousands of projects. They're placed by `top`, as dnd-kit leaves a transform
 * out of where a row takes a drop. */
function EntryList({
  rows,
  all,
  under,
  located,
  locations,
  dragged,
  fetching,
  busy,
  onOpen,
  onDefault,
  onAsk,
}: {
  rows: (Location | LibraryEntry)[]
  /** The whole library, which a folder counts its projects in. */
  all: LibraryEntry[]
  /** The folder whose rows these are; none when they're the locations'. */
  under: string | null
  /** Whether each row says where it is, as they aren't all in one folder. */
  located: boolean
  /** The locations a row's own is named among, when there are several. */
  locations: Location[]
  dragged: LibraryEntry | null
  fetching: boolean
  busy: boolean
  onOpen: (row: Location | LibraryEntry) => void
  onDefault: (location: Location) => void
  onAsk: (asked: Asked) => void
}) {
  const { t } = useTranslation()
  const viewport = useRef<HTMLDivElement>(null)
  const headed = rows.some((row) => 'path' in row)
  const turned = useLibrary((state) => state.turned)
  const holders = new Set(all.map(({ name }) => folderOf(name)))
  const folds = (row: Location | LibraryEntry) =>
    !located && ('path' in row || row.kind === 'folder') && holders.has(row.name)
  const folding = rows.some(folds)
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => viewport.current,
    getItemKey: (index) => {
      const row = rows[index]
      return row ? `${'path' in row ? 'location' : row.kind}:${row.name}` : index
    },
    estimateSize: (index) => {
      const row = rows[index]
      return row && 'path' in row && row.error !== null ? unreadableHeight : rowHeight
    },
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
        aria-label={t(headed ? 'start.locations' : 'start.projectList')}
        className='relative'
        style={{ height: virtualizer.getTotalSize() }}
      >
        {virtualizer.getVirtualItems().map(({ key, index, start, size: height }) => {
          const row = rows[index]
          if (row === undefined) return null
          const unfolded = isUnfolded(turned, row.name)
          const place = {
            // Rows that don't fold line up with those that do.
            fold: folding && (
              <span className='ms-1.5 size-5 shrink-0'>
                {folds(row) && (
                  <Button
                    type='button'
                    size='icon-xs'
                    variant='ghost'
                    className='size-5 text-muted-foreground hover:text-foreground aria-expanded:not-hover:bg-transparent'
                    aria-label={t('start.contentsOf', {
                      name: 'path' in row ? row.path : titleOf(row.name),
                    })}
                    aria-expanded={unfolded}
                    onClick={() => setUnfolded(row.name, !unfolded)}
                  >
                    <ChevronRight className={cn('size-3.5', unfolded && 'rotate-90')} />
                  </Button>
                )}
              </span>
            ),
            size: rows.length,
            index,
            top: start,
            inView: index >= startIndex && index <= endIndex,
            dragged,
            busy,
            onOpen: () => onOpen(row),
            onAsk,
          }
          return 'path' in row ? (
            <LocationRow
              key={key}
              location={row}
              height={height}
              onDefault={() => onDefault(row)}
              {...place}
            />
          ) : (
            <EntryRow
              key={key}
              entry={row}
              location={
                located ? locations.find(({ name }) => name === locationOf(row.name)) : undefined
              }
              detail={
                located
                  ? folderOf(row.name).slice(locationOf(row.name).length).replaceAll('/', ' / ') ||
                    (locations.length > 0 ? '' : t('start.projectList'))
                  : row.kind === 'folder'
                    ? t('start.folderProjects', { count: countIn(all, row.name) })
                    : t('start.projectKind')
              }
              nested={located && folderOf(row.name) !== locationOf(row.name)}
              depth={located ? 0 : depthOf(row.name) - (under === null ? 0 : depthOf(under) + 1)}
              {...place}
            />
          )
        })}
      </ul>
    </ScrollArea>
  )
}

/** A projects folder, over its own first level, with its path, and why when it can't be read. It
 * opens on a click, and dropping a row on it moves that there. */
function LocationRow({
  location,
  fold,
  size,
  index,
  top,
  height,
  inView,
  dragged,
  busy,
  onOpen,
  onDefault,
  onAsk,
}: {
  location: Location
  /** What folds it up, or its room; none where no row folds, as an entry's row has. */
  fold: ReactNode
  size: number
  index: number
  top: number
  height: number
  /** Whether it shows, and so takes a drop, as an entry's row does. */
  inView: boolean
  dragged: LibraryEntry | null
  busy: boolean
  onOpen: () => void
  onDefault: () => void
  onAsk: (asked: Asked) => void
}) {
  const { t } = useTranslation()
  const { setNodeRef, isOver } = useDroppable({
    id: `location:${location.name}`,
    data: { folder: location.name },
    disabled: location.error !== null || !inView,
  })
  const reason = location.error !== null && t('start.unavailable', { reason: location.error })

  return (
    <li
      ref={setNodeRef}
      aria-setsize={size}
      aria-posinset={index + 1}
      className={cn(
        'group absolute inset-x-0 flex min-w-0 items-center rounded-lg hover:bg-foreground/[0.045]',
        isOver && dragged && canMove(dragged, location.name) && 'bg-accent hover:bg-accent',
      )}
      style={{ height, top }}
    >
      {fold}
      <button
        type='button'
        className='flex h-full min-w-0 flex-1 items-center gap-3 rounded-lg px-3 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset'
        onClick={onOpen}
      >
        <span
          className={cn(
            'grid size-8 shrink-0 place-items-center rounded-lg',
            location.error === null
              ? 'bg-accent text-accent-foreground'
              : 'bg-destructive/10 text-destructive',
          )}
        >
          {location.error === null ? (
            <HardDrive className='size-4' />
          ) : (
            <TriangleAlert className='size-4' />
          )}
        </span>
        <span className='min-w-0 flex-1'>
          <span className='flex items-center gap-1.5'>
            <span className='truncate text-[11px] font-medium'>{tailOf(location)}</span>
            {location.default && (
              <Badge variant='secondary' className='h-4.5 shrink-0 px-1.5 text-[9px] font-normal'>
                {t('start.defaultLocation')}
              </Badge>
            )}
          </span>
          <span
            className='mt-0.5 block truncate text-[9px] text-muted-foreground'
            title={location.path}
          >
            {location.path}
          </span>
          {reason && (
            <span className='mt-0.5 block truncate text-[9px] text-destructive' title={reason}>
              {reason}
            </span>
          )}
        </span>
        {location.error === null && (
          <span className='shrink-0 text-[9px] text-muted-foreground tabular-nums'>
            {location.reading && location.entries.length === 0
              ? t('common.loading')
              : t('start.folderProjects', { count: countIn(location.entries, location.name) })}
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
              aria-label={t('navigator.actionsFor', { page: location.path })}
              disabled={busy}
            />
          }
        >
          <MoreHorizontal className='size-3.5' />
        </DropdownMenuTrigger>
        <DropdownMenuContent align='end' className='w-auto min-w-32'>
          <DropdownMenuItem
            disabled={location.error !== null}
            onClick={() => onAsk({ action: 'newFolder', folder: location.name })}
          >
            {t('start.newFolder')}
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={location.error !== null}
            onClick={() => send(commands.showInFiles, 'folder', location.name)}
          >
            {t('start.showInFiles')}
          </DropdownMenuItem>
          {!location.default && (
            <DropdownMenuItem onClick={onDefault}>{t('start.setDefaultLocation')}</DropdownMenuItem>
          )}
          {location.name !== '' && (
            <DropdownMenuItem onClick={() => onAsk({ action: 'removeLocation', location })}>
              {t('start.removeLocation')}
            </DropdownMenuItem>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
    </li>
  )
}

/** The tags a row shows before it only counts the rest. */
const shownTags = 3

/** A folder or project, with what can be done to it in its menu. Dragging it onto a folder, a
 * location, or a step of the trail moves it there. */
function EntryRow({
  entry,
  location,
  detail,
  nested,
  fold,
  size,
  index,
  top,
  inView,
  depth,
  dragged,
  busy,
  onOpen,
  onAsk,
}: {
  entry: LibraryEntry
  /** The location it's in, when the row says which. */
  location: Location | undefined
  detail: string
  /** Whether `detail` names the folders it's in, which blur as its own name does. */
  nested: boolean
  fold: ReactNode
  size: number
  index: number
  top: number
  /** Whether it shows, and so takes a drop: the rows kept ready past the list's edges lie under
   * what's around it. */
  inView: boolean
  /** How many rows it's under, its location's and its folders'. */
  depth: number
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
  const blurred = useBlurred()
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
      style={{ top, paddingInlineStart: `${depth * 1.5}rem` }}
    >
      {fold}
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
          <span
            className={cn('block truncate text-[11px] font-medium', blurred && 'blurred')}
            title={blurred ? undefined : title}
          >
            {title}
          </span>
          <span className='mt-0.5 flex text-[9px] text-muted-foreground'>
            {location !== undefined && (
              <span className='truncate' title={location.path}>
                {location.label}
              </span>
            )}
            {/* The folder keeps its place beside a long path. */}
            <span
              className={cn(
                'truncate',
                location !== undefined && 'max-w-1/2 shrink-0',
                blurred && nested && 'blurred',
              )}
            >
              {location !== undefined && detail !== '' ? `\u00a0/ ${detail}` : detail}
            </span>
          </span>
        </span>
        {entry.tags.length > 0 && (
          <span className='flex max-w-[45%] shrink-0 items-center gap-1'>
            {entry.tags.slice(0, shownTags).map((tag) => (
              <Badge
                key={tag}
                variant='secondary'
                className='h-4.5 max-w-24 min-w-0 shrink px-1.5 text-[9px] font-normal'
              >
                <span className={cn('truncate', blurred && 'blurred')}>{tag}</span>
              </Badge>
            ))}
            {entry.tags.length > shownTags && (
              <span
                className='shrink-0 text-[9px] text-muted-foreground tabular-nums'
                title={blurred ? undefined : entry.tags.slice(shownTags).join(', ')}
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
          {folder && (
            <DropdownMenuItem onClick={() => onAsk({ action: 'newFolder', folder: entry.name })}>
              {t('start.newFolder')}
            </DropdownMenuItem>
          )}
          <DropdownMenuItem onClick={() => onAsk({ action: 'rename', entry })}>
            {t('styles.rename')}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => onAsk({ action: 'move', entry })}>
            {t('start.moveTo')}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={() => onAsk({ action: 'tags', entry })}>
            {t('start.tags')}
          </DropdownMenuItem>
          {folder && (
            <DropdownMenuItem onClick={() => onAsk({ action: 'glossary', folder: entry.name })}>
              {t('menu.glossary')}
            </DropdownMenuItem>
          )}
          <DropdownMenuItem onClick={() => send(commands.showInFiles, entry.kind, entry.name)}>
            {t('start.showInFiles')}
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
