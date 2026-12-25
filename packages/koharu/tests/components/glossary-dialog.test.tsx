import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'

import { TitleBar } from '@/components/app/TitleBar'
import { GlossaryDialog } from '@/components/start/GlossaryDialog'
import { projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { commands } from '@koharu/ipc/protocol'

const folder = 'Series/Season 1'

function dialog(onClose = vi.fn()) {
  render(
    <QueryClientProvider client={queryClient}>
      <GlossaryDialog folder={folder} onClose={onClose} />
    </QueryClientProvider>,
  )
  return onClose
}

it('adds a term from a spelling found, tells the others, and saves what was written, trimmed', async () => {
  vi.spyOn(commands, 'getGlossary').mockResolvedValue({
    terms: [{ source: '楓', target: 'Kaede' }],
    notes: '',
  })
  vi.spyOn(commands, 'findNames').mockResolvedValue([
    {
      source: '源助',
      spellings: [
        { target: 'Gensuke', texts: 356 },
        { target: 'Genshuke', texts: 71 },
        { target: 'Genzuke', texts: 46 },
      ],
    },
    { source: '楓', spellings: [{ target: 'Kaede', texts: 12 }] },
  ])
  const saved = vi.spyOn(commands, 'setGlossary').mockResolvedValue(null)
  const onClose = dialog()

  const found = await screen.findByRole('group', { name: '源助' })
  // One among the terms already isn't offered again.
  expect(screen.queryByRole('group', { name: '楓' })).not.toBeInTheDocument()
  expect(screen.queryByText(/Also written/)).not.toBeInTheDocument()
  fireEvent.click(within(found).getByRole('button', { name: /Genshuke/ }))
  expect(found).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'Add' })).toHaveFocus()
  expect(screen.getByText('Also written: Gensuke ×356, Genzuke ×46')).toBeInTheDocument()

  // Enter in a row's last input adds the next, which stays blank here.
  const last = screen.getAllByRole('textbox', { name: 'Translation' })[1]
  fireEvent.change(last, { target: { value: ' Gensuke ' } })
  expect(screen.getByText('Also written: Genshuke ×71, Genzuke ×46')).toBeInTheDocument()
  fireEvent.keyDown(last, { key: 'Enter' })
  expect(screen.getAllByRole('textbox', { name: 'Original' })[2]).toHaveFocus()

  fireEvent.change(screen.getByRole('textbox', { name: 'Notes for the translator' }), {
    target: { value: ' Kaede is a boy.\n' },
  })
  fireEvent.click(screen.getByRole('button', { name: 'Save' }))
  await waitFor(() => expect(onClose).toHaveBeenCalled())
  expect(saved.mock.calls).toEqual([
    [
      folder,
      {
        terms: [
          { source: '楓', target: 'Kaede' },
          { source: '源助', target: 'Gensuke' },
        ],
        notes: 'Kaede is a boy.',
      },
    ],
  ])
})

it('keeps a half-filled row from being saved, and works without the names', async () => {
  vi.spyOn(commands, 'getGlossary').mockResolvedValue({ terms: [], notes: '' })
  vi.spyOn(commands, 'findNames').mockRejectedValue('Volume 2 is open in another window')
  const saved = vi.spyOn(commands, 'setGlossary').mockResolvedValue(null)
  const onClose = dialog()

  expect(await screen.findByText('Volume 2 is open in another window')).toBeInTheDocument()
  fireEvent.click(screen.getByRole('button', { name: 'Add' }))
  const source = screen.getByRole('textbox', { name: 'Original' })
  expect(source).toHaveFocus()
  fireEvent.change(source, { target: { value: '楓' } })
  fireEvent.click(screen.getByRole('button', { name: 'Save' }))
  const target = screen.getByRole('textbox', { name: 'Translation' })
  expect(target).toHaveFocus()
  expect(target).toBeInvalid()
  expect(source).toBeValid()
  expect(saved).not.toHaveBeenCalled()
  expect(onClose).not.toHaveBeenCalled()
})

it('asks for a project in no folder to be moved into one', async () => {
  const user = userEvent.setup()
  queryClient.setQueryData<ProjectView>(projectKey, {
    name: 'Book',
    page: null,
    pages: [],
    history: { steps: [], current: 0 },
    meta: {},
    revisions: {},
  })
  vi.spyOn(commands, 'getGlossaryFolder').mockResolvedValue(null)
  const read = vi.spyOn(commands, 'getGlossary')
  render(
    <QueryClientProvider client={queryClient}>
      <TitleBar />
    </QueryClientProvider>,
  )
  await user.click(screen.getByRole('menuitem', { name: 'Edit' }))
  await user.click(await screen.findByRole('menuitem', { name: 'Glossary…' }))
  expect(
    await screen.findByRole('dialog', { name: 'This project isn’t in a folder' }),
  ).toHaveAccessibleDescription(/move it into a folder/)
  expect(read).not.toHaveBeenCalled()
})
