import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, expect, it, vi } from 'vitest'

import { unsaved } from '@/components/controls/GlossaryFields'
import { GlossaryPanel } from '@/components/editor/GlossaryPanel'
import { useFind } from '@/lib/find'
import { projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type Glossary } from '@koharu/ipc/protocol'

const folder = 'Series/Season 1'
const kaede = { source: '楓', target: 'Kaede' }
const gensuke = { source: '源助', target: 'Gensuke' }

/** What the folder holds, as the desktop keeps it. */
let kept: Glossary
const saves = () => vi.mocked(commands.setGlossary).mock.calls

beforeEach(() => {
  kept = { terms: [kaede], notes: 'Kaede is a boy.' }
  unsaved.clear()
  useFind.setState(useFind.getInitialState())
  queryClient.setQueryData<ProjectView>(projectKey, {
    name: `${folder}/Volume 1`,
    page: null,
    pages: [],
    history: { steps: [], current: 0 },
    meta: {},
    revisions: {},
  })
  vi.spyOn(commands, 'getGlossaryFolder').mockResolvedValue(folder)
  vi.spyOn(commands, 'getGlossary').mockImplementation(async () => kept)
  vi.spyOn(commands, 'setGlossary').mockImplementation(async (_folder, next) => {
    kept = next
    return null
  })
  vi.spyOn(commands, 'findNames').mockResolvedValue([
    {
      source: '源助',
      spellings: [
        { target: 'Gensuke', texts: 356 },
        { target: 'Genshuke', texts: 71 },
      ],
    },
    { source: '百合子', spellings: [{ target: 'Yuriko', texts: 90 }] },
  ])
})

const panel = () =>
  render(
    <QueryClientProvider client={queryClient}>
      <GlossaryPanel />
    </QueryClientProvider>,
  )
const originals = () => screen.getAllByRole('textbox', { name: 'Original' })
const translations = () => screen.getAllByRole('textbox', { name: 'Translation' })
const type = (field: HTMLElement, value: string) => fireEvent.change(field, { target: { value } })

it('saves a pick, all the rest of the names, and a removal at once', async () => {
  panel()
  const found = await screen.findByRole('group', { name: '源助' })
  expect(screen.getByText('Season 1')).toBeInTheDocument()
  fireEvent.click(within(found).getByRole('button', { name: /Gensuke/ }))
  const { notes } = kept
  await waitFor(() => expect(saves()).toEqual([[folder, { terms: [kaede, gensuke], notes }]]))

  fireEvent.click(screen.getByRole('button', { name: 'Add all' }))
  const yuriko = { source: '百合子', target: 'Yuriko' }
  await waitFor(() =>
    expect(saves()[1]).toEqual([folder, { terms: [kaede, gensuke, yuriko], notes }]),
  )

  fireEvent.click(screen.getAllByRole('button', { name: 'Delete' })[0])
  await waitFor(() => expect(saves()[2]).toEqual([folder, { terms: [gensuke, yuriko], notes }]))
  expect(saves()).toHaveLength(3)
})

it('saves what was typed as its field is left, and as the tab is', async () => {
  const { unmount } = panel()
  await screen.findByDisplayValue('Kaede')
  const [field] = translations()
  type(field, 'Kaedé ')
  expect(saves()).toEqual([])
  fireEvent.blur(field)
  const terms = [{ source: '楓', target: 'Kaedé' }]
  await waitFor(() => expect(saves()).toEqual([[folder, { terms, notes: 'Kaede is a boy.' }]]))
  // As it was typed, not as it was saved.
  expect(field).toHaveValue('Kaedé ')

  // Both changes, neither field left.
  type(field, 'Kaede')
  type(screen.getByRole('textbox', { name: 'Notes for the translator' }), 'He is blunt.')
  unmount()
  await waitFor(() => expect(saves()).toHaveLength(2))
  expect(saves()[1]).toEqual([folder, { terms: [kaede], notes: 'He is blunt.' }])
})

it('keeps a half-filled row as it is, here and after the tab was away', async () => {
  const { unmount } = panel()
  await screen.findByDisplayValue('Kaede')
  fireEvent.click(screen.getByRole('button', { name: 'Add' }))
  expect(originals()[1]).toHaveFocus()
  type(originals()[1], '猫又')
  // Cleared to be written anew, its term isn't lost either.
  type(translations()[0], '')
  fireEvent.blur(translations()[0])
  await waitFor(() => expect(saves()).toHaveLength(1))
  expect(translations()[0]).toBeValid()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()

  unmount()
  // Read again, not shown from before.
  await waitFor(() =>
    expect(queryClient.getQueryCache().findAll({ queryKey: ['project-glossary'] })).toEqual([]),
  )
  panel()
  await screen.findByDisplayValue('猫又')
  expect(originals().map((field) => (field as HTMLInputElement).value)).toEqual(['楓', '猫又'])
  expect(translations().map((field) => (field as HTMLInputElement).value)).toEqual(['', ''])
})

it('keeps what was typed when it can’t be saved', async () => {
  vi.mocked(commands.setGlossary).mockRejectedValueOnce('The disk is full')
  const { unmount } = panel()
  await screen.findByDisplayValue('Kaede')
  type(translations()[0], 'Kaedé')
  unmount()
  await waitFor(() => expect(saves()).toHaveLength(1))
  panel()
  const field = await screen.findByDisplayValue('Kaedé')
  // The next change saves it all.
  type(screen.getByRole('textbox', { name: 'Notes for the translator' }), '')
  fireEvent.blur(field)
  await waitFor(() => expect(kept).toEqual({ terms: [{ ...kaede, target: 'Kaedé' }], notes: '' }))
  await waitFor(() => expect(unsaved.size).toBe(0))
})

it('opens Find to replace another spelling by the term’s translation', async () => {
  kept = { terms: [gensuke, { source: '百合子', target: '' }], notes: '' }
  panel()
  fireEvent.click(await screen.findByRole('button', { name: 'Genshuke ×71' }))
  expect(useFind.getState()).toEqual({
    opened: 1,
    find: 'Genshuke',
    replacing: true,
    replacement: 'Gensuke',
    within: 'lettering',
    everywhere: true,
    matchCase: true,
    wholeWord: true,
  })
  expect(useKoharuStore.getState().panel).toBe('story')
  // With no translation yet, it would be replaced by nothing.
  expect(screen.getByText('Yuriko ×90')).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: 'Yuriko ×90' })).not.toBeInTheDocument()
})

it('asks for a project in no folder to be moved into one', async () => {
  vi.mocked(commands.getGlossaryFolder).mockResolvedValue(null)
  panel()
  expect(await screen.findByText('This project isn’t in a folder')).toBeInTheDocument()
  expect(screen.getByText(/move it into a folder/)).toBeInTheDocument()
  expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  expect(commands.getGlossary).not.toHaveBeenCalled()
  expect(commands.findNames).not.toHaveBeenCalled()
})
