import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { StartView } from '@/components/start/StartView'
import { useGallery } from '@/lib/gallery'
import { useLibrary } from '@/lib/library'
import { queryClient, useProject } from '@/lib/queries'
import { commands, type LibraryEntry } from '@koharu/ipc/protocol'

const folder = (name: string, ...tags: string[]): LibraryEntry => ({ kind: 'folder', name, tags })
const project = (name: string, ...tags: string[]): LibraryEntry => ({ kind: 'project', name, tags })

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
    const move = vi.spyOn(commands, 'moveEntry').mockResolvedValue('Done/Manga 1')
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
  })
})
