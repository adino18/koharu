import { QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { StartView } from '@/components/start/StartView'
import { useGallery } from '@/lib/gallery'
import { useLibrary } from '@/lib/library'
import { queryClient, useProject } from '@/lib/queries'
import { commands, type LibraryEntry, type LibraryLocation } from '@koharu/ipc/protocol'

const folder = (name: string, ...tags: string[]): LibraryEntry => ({ kind: 'folder', name, tags })
const project = (name: string, ...tags: string[]): LibraryEntry => ({ kind: 'project', name, tags })
/** Koharu's own projects folder. */
const own: LibraryLocation = { name: '', path: 'C:\\Koharu\\projects', default: true }

function ProjectFlow() {
  const opened = useProject().data
  return opened ? <p>Opened {opened.name}</p> : <StartView />
}

/** The desktop with `open` as its open project, empty. */
function desktop(open: () => string | null) {
  vi.spyOn(commands, 'getOpenProject').mockImplementation(async () => open())
  vi.spyOn(commands, 'getShownPage').mockResolvedValue(null)
  vi.spyOn(commands, 'query').mockImplementation(async (query) =>
    query.query === 'get_project'
      ? { id: 'project', version: '1', pages: [], meta: {} }
      : { steps: [], current: 0 },
  )
}

function renderProjectFlow() {
  return render(
    <QueryClientProvider client={queryClient}>
      <ProjectFlow />
    </QueryClientProvider>,
  )
}

describe('StartView', () => {
  // jsdom lays nothing out, so the project list, which shows only the rows its height holds,
  // would show none.
  beforeEach(() => {
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(400)
    vi.spyOn(commands, 'listLocations').mockResolvedValue([own])
    useLibrary.setState(useLibrary.getInitialState())
    queryClient.clear()
  })
  afterEach(() => vi.restoreAllMocks())

  it('creates a managed project by name', async () => {
    let opened = false
    desktop(() => (opened ? 'Volume 1' : null))
    vi.spyOn(commands, 'listProjects').mockResolvedValue([])
    const create = vi.spyOn(commands, 'create').mockImplementation(async () => {
      opened = true
      return null
    })
    renderProjectFlow()
    expect(await screen.findByRole('heading', { name: 'Projects' })).toBeInTheDocument()
    fireEvent.change(screen.getByRole('textbox', { name: 'Project name' }), {
      target: { value: 'Volume 1' },
    })
    const createButton = screen.getByRole('button', { name: 'Create' })
    await waitFor(() => expect(createButton).toBeEnabled())
    fireEvent.click(createButton)
    await waitFor(() => expect(create).toHaveBeenCalledWith('', 'Volume 1'))
    expect(await screen.findByText('Opened Volume 1')).toBeInTheDocument()
  })

  it('opens a managed project without reloading the application', async () => {
    let opened = false
    desktop(() => (opened ? 'Blue Archive' : null))
    vi.spyOn(commands, 'listProjects').mockResolvedValue([project('Blue Archive')])
    const open = vi.spyOn(commands, 'open').mockImplementation(async () => {
      opened = true
      return null
    })
    renderProjectFlow()

    const row = (await screen.findByText('Blue Archive')).closest('button')
    if (!row) throw new Error('project row is not interactive')
    await waitFor(() => expect(row).toBeEnabled())
    fireEvent.click(row)

    await waitFor(() => expect(open).toHaveBeenCalledWith('Blue Archive'))
    expect(await screen.findByText('Opened Blue Archive')).toBeInTheDocument()
  })

  /** Shows the library `entries` and answers what picks an item of a row's menu. */
  function renderLibrary(entries: LibraryEntry[]) {
    vi.spyOn(commands, 'listProjects').mockResolvedValue(entries)
    render(
      <QueryClientProvider client={queryClient}>
        <StartView />
      </QueryClientProvider>,
    )
    return async (row: string, item: string) => {
      const menu = await screen.findByRole('button', { name: `Actions for ${row}` })
      await waitFor(() => expect(menu).toBeEnabled())
      fireEvent.click(menu)
      fireEvent.click(await screen.findByRole('menuitem', { name: item }))
    }
  }

  it('confirms before deleting a folder, with how many projects go', async () => {
    const pick = renderLibrary([
      folder('Manga 1'),
      folder('Manga 1/Extras'),
      project('Manga 1/Volume 1'),
      project('Manga 1/Extras/Volume 0'),
      project('Manga 10'),
    ])
    const remove = vi.spyOn(commands, 'deleteEntry').mockResolvedValue(null)
    await pick('Manga 1', 'Delete')

    expect(await screen.findByRole('alertdialog')).toHaveTextContent(
      'the folder “Manga 1” and every project in it (2)',
    )
    expect(remove).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'Delete folder' }))
    await waitFor(() => expect(remove).toHaveBeenCalledWith('folder', 'Manga 1'))
  })

  it('opens a folder, and creates a project in it', async () => {
    renderLibrary([folder('Manga 1'), project('Manga 1/Volume 1'), project('Loose')])
    const create = vi.spyOn(commands, 'create').mockResolvedValue(null)
    const row = (await screen.findByText('Manga 1')).closest('button')
    await waitFor(() => expect(row).toBeEnabled())
    expect(screen.queryByText('Volume 1')).not.toBeInTheDocument()
    fireEvent.click(row!)
    expect(await screen.findByText('Volume 1')).toBeInTheDocument()
    expect(screen.queryByText('Loose')).not.toBeInTheDocument()

    fireEvent.change(screen.getByRole('textbox', { name: 'Project name' }), {
      target: { value: 'Volume 2' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Create' }))
    await waitFor(() => expect(create).toHaveBeenCalledWith('Manga 1', 'Volume 2'))
  })

  it('finds projects anywhere by path and tag, without their accents', async () => {
    renderLibrary([
      folder('Truyện hoàn'),
      project('Truyện hoàn/Tập 1'),
      project('Loose', 'Hành động'),
      project('Other'),
    ])
    const search = await screen.findByRole('searchbox', { name: 'Search projects' })
    fireEvent.change(search, { target: { value: 'truyen hoan' } })
    const hit = (await screen.findByText('Tập 1')).closest('button')
    expect(hit).toHaveTextContent('Truyện hoàn')
    expect(screen.queryByText('Other')).not.toBeInTheDocument()

    fireEvent.change(search, { target: { value: 'hanh' } })
    expect(await screen.findByText('Loose')).toBeInTheDocument()
    expect(screen.queryByText('Tập 1')).not.toBeInTheDocument()
  })

  it('moves a folder, and how its chapters read with it', async () => {
    const pick = renderLibrary([
      folder('Done'),
      folder('Manga 1'),
      folder('Manga 1/Extras'),
      project('Manga 1/Volume 1'),
    ])
    const reading = { direction: 'vertical', firstPage: null } as const
    useGallery.setState({
      readings: { 'Manga 1/Volume 1': reading, 'Manga 1': reading, 'Manga 10/Volume 1': reading },
    })
    useLibrary.setState({ turned: ['Manga 1', 'Manga 1/Extras'] })
    const move = vi
      .spyOn(commands, 'moveEntry')
      .mockResolvedValue({ name: 'Done/Manga 1', kept: null })
    await pick('Manga 1', 'Move to…')

    // Neither where it is nor inside itself.
    const targets = within(await screen.findByRole('list', { name: 'Folders' }))
    expect(targets.getAllByRole('button').map((target) => target.textContent)).toEqual(['Done'])
    fireEvent.click(targets.getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(move).toHaveBeenCalledWith('folder', 'Manga 1', 'Done', 'Manga 1'))
    await waitFor(() =>
      expect(Object.keys(useGallery.getState().readings).sort()).toEqual([
        'Done/Manga 1/Volume 1',
        // A project of the folder's name isn't in it.
        'Manga 1',
        'Manga 10/Volume 1',
      ]),
    )
    expect(useLibrary.getState().turned).toEqual(['Done/Manga 1', 'Done/Manga 1/Extras'])
  })

  describe('with several locations', () => {
    const drive: LibraryLocation = {
      name: '1a2b3c4d:',
      path: 'D:\\Other\\projects',
      default: false,
    }
    const gone: LibraryLocation = { name: '5e6f7a8b:', path: 'E:\\Manga', default: false }

    beforeEach(() => {
      vi.spyOn(commands, 'listLocations').mockResolvedValue([own, gone, drive])
      vi.spyOn(commands, 'listProjects').mockImplementation(async (location) => {
        if (location === gone.name) throw new Error('E:\\Manga is gone')
        return [folder(`${location}Series`), project(`${location}Series/Volume 1`)]
      })
      render(
        <QueryClientProvider client={queryClient}>
          <StartView />
        </QueryClientProvider>,
      )
    })

    it('lists each location over its own first level', async () => {
      const list = await screen.findByRole('list', { name: 'Projects folders' })
      await waitFor(() =>
        expect(
          within(list)
            .getAllByRole('listitem')
            .map((row) => row.textContent),
        ).toEqual([
          'projectsDefaultC:\\Koharu\\projectsProjects: 1',
          'SeriesProjects: 1',
          // The one that's gone says why, and the next still lists.
          'MangaE:\\MangaUnavailable: E:\\Manga is gone',
          'projectsD:\\Other\\projectsProjects: 1',
          'SeriesProjects: 1',
        ]),
      )
    })

    it('folds a location up, and unfolds a folder in place', async () => {
      const arrow = (name: string, at = 0) =>
        screen.getAllByRole('button', { name: `Contents of ${name}` })[at]
      const titles = () =>
        within(screen.getByRole('list', { name: 'Projects folders' }))
          .getAllByRole('listitem')
          .map((row) => /projects|Series|Manga|Volume 1/.exec(row.textContent)?.[0])
      await waitFor(() =>
        expect(titles()).toEqual(['projects', 'Series', 'Manga', 'projects', 'Series']),
      )
      // The one that can't be read has nothing to fold.
      expect(screen.queryByRole('button', { name: 'Contents of E:\\Manga' })).toBeNull()

      expect(arrow('Series')).toHaveAttribute('aria-expanded', 'false')
      fireEvent.click(arrow('Series'))
      expect(titles()).toEqual(['projects', 'Series', 'Volume 1', 'Manga', 'projects', 'Series'])
      expect(arrow('Series')).toHaveAttribute('aria-expanded', 'true')

      fireEvent.click(arrow('C:\\Koharu\\projects'))
      expect(titles()).toEqual(['projects', 'Manga', 'projects', 'Series'])
      // What was unfolded in it still is.
      fireEvent.click(arrow('C:\\Koharu\\projects'))
      expect(titles()).toEqual(['projects', 'Series', 'Volume 1', 'Manga', 'projects', 'Series'])
    })

    it('makes a folder in the location or folder whose menu asked, or else in the default one', async () => {
      const create = vi.spyOn(commands, 'createFolder').mockResolvedValue(null)
      const make = async (title: string, ...at: [string, string]) => {
        fireEvent.change(await screen.findByRole('textbox', { name: 'Folder name' }), {
          target: { value: title },
        })
        fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Create' }))
        await waitFor(() => expect(create).toHaveBeenLastCalledWith(...at))
        await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
      }
      fireEvent.click(
        await screen.findByRole('button', { name: 'Actions for D:\\Other\\projects' }),
      )
      fireEvent.click(await screen.findByRole('menuitem', { name: 'New folder' }))
      await make('Done', '1a2b3c4d:', 'Done')

      fireEvent.click(screen.getAllByRole('button', { name: 'Actions for Series' })[1])
      fireEvent.click(await screen.findByRole('menuitem', { name: 'New folder' }))
      await make('Extras', '1a2b3c4d:Series', 'Extras')

      fireEvent.click(screen.getByRole('button', { name: 'New folder' }))
      await make('Later', '', 'Later')
    })

    it('moves between the locations by their own names', async () => {
      // Both hits are named alike, so each says where it is.
      fireEvent.change(await screen.findByRole('searchbox', { name: 'Search projects' }), {
        target: { value: 'volume' },
      })
      const hits = await screen.findAllByText('Volume 1')
      expect(hits.map((hit) => hit.closest('li')?.textContent)).toEqual([
        'Volume 1Koharu\\projects\u00a0/ Series',
        'Volume 1Other\\projects\u00a0/ Series',
      ])

      const move = vi
        .spyOn(commands, 'moveEntry')
        .mockResolvedValue({ name: '1a2b3c4d:Volume 1', kept: null })
      fireEvent.click(screen.getAllByRole('button', { name: 'Actions for Volume 1' })[0])
      fireEvent.click(await screen.findByRole('menuitem', { name: 'Move to…' }))
      const targets = within(await screen.findByRole('list', { name: 'Folders' }))
      // Every folder but its own, and none of the location that's gone.
      expect(targets.getAllByRole('button')).toHaveLength(3)
      fireEvent.click(targets.getByRole('button', { name: 'Other\\projects' }))
      await waitFor(() =>
        expect(move).toHaveBeenCalledWith('project', 'Series/Volume 1', '1a2b3c4d:', 'Volume 1'),
      )
    })

    it('shows a location, folder, or project in the file manager', async () => {
      const show = vi.spyOn(commands, 'showInFiles').mockResolvedValue(null)
      const item = async (row: string, at = 0) => {
        fireEvent.click((await screen.findAllByRole('button', { name: `Actions for ${row}` }))[at])
        return screen.findByRole('menuitem', { name: 'Show in File Manager' })
      }
      const shown = (...entry: Parameters<typeof commands.showInFiles>) =>
        waitFor(() => expect(show).toHaveBeenLastCalledWith(...entry))
      const button = () => screen.getByRole('button', { name: 'Show in File Manager' })

      // The list of the locations is no folder itself.
      await screen.findAllByText('Series')
      expect(screen.queryByRole('button', { name: 'Show in File Manager' })).not.toBeInTheDocument()
      const unreadable = await item('E:\\Manga')
      expect(unreadable).toHaveAttribute('aria-disabled', 'true')
      fireEvent.keyDown(unreadable, { key: 'Escape' })
      await waitFor(() => expect(unreadable).not.toBeInTheDocument())

      fireEvent.click(await item('D:\\Other\\projects'))
      await shown('folder', '1a2b3c4d:')
      fireEvent.click(await item('Series', 1))
      await shown('folder', '1a2b3c4d:Series')

      act(() => useLibrary.setState({ folder: '' }))
      fireEvent.click(button())
      await shown('folder', '')
      act(() => useLibrary.setState({ folder: '1a2b3c4d:Series' }))
      fireEvent.click(button())
      await shown('folder', '1a2b3c4d:Series')
      fireEvent.click(await item('Volume 1'))
      await shown('project', '1a2b3c4d:Series/Volume 1')
    })

    it('forgets a location once it said the files stay', async () => {
      const remove = vi.spyOn(commands, 'removeLocation').mockResolvedValue(null)
      const actions = await screen.findByRole('button', { name: 'Actions for D:\\Other\\projects' })
      fireEvent.click(actions)
      fireEvent.click(await screen.findByRole('menuitem', { name: 'Remove from the list' }))
      expect(await screen.findByRole('alertdialog')).toHaveTextContent(
        'Its files stay where they are',
      )
      expect(remove).not.toHaveBeenCalled()

      vi.spyOn(commands, 'listLocations').mockResolvedValue([own])
      fireEvent.click(screen.getByRole('button', { name: 'Remove from the list' }))
      await waitFor(() => expect(remove).toHaveBeenCalledWith('1a2b3c4d:'))
      // Koharu's own folder alone is the top again.
      expect(await screen.findByText('Series')).toBeInTheDocument()
    })
  })
})
