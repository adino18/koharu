import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'

import { ClearingsDialog } from '@/components/editor/ClearingsDialog'
import { projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { commands } from '@koharu/ipc/protocol'

it('restores a clearing on every page, or on those of a typed range it is on', async () => {
  const pages = ['p1', 'p2', 'p3', 'p4'].map((id) => ({
    id,
    size: { width: 100, height: 200 },
    background: null,
    texts: 0,
    translated: 0,
  }))
  queryClient.setQueryData<ProjectView>(projectKey, {
    name: 'Book',
    page: 'p1',
    pages,
    history: { steps: [], current: 0 },
    meta: {},
    revisions: {},
  })
  vi.spyOn(commands, 'listClearings').mockResolvedValue([
    { id: 'c1', at: 0, pages: ['p1', 'p2', 'p4'], run: null },
    { id: 'c2', at: 0, pages: ['p3'], run: null },
  ])
  vi.spyOn(commands, 'getClearingPicture').mockResolvedValue(new ArrayBuffer(0))
  const restore = vi.spyOn(commands, 'restoreClearing').mockResolvedValue([])
  render(
    <QueryClientProvider client={queryClient}>
      <ClearingsDialog onClose={() => undefined} />
    </QueryClientProvider>,
  )

  expect(await screen.findByText('Pages (3): 1–2, 4')).toBeInTheDocument()
  const [first, second] = screen.getAllByRole('button', { name: /^Restore/ })
  fireEvent.click(first)
  await waitFor(() => expect(restore).toHaveBeenLastCalledWith('c1', null))

  fireEvent.click(screen.getByRole('combobox', { name: 'Scope' }))
  const choice = await screen.findByRole('option', { name: 'Page range' })
  fireEvent.mouseMove(choice)
  await waitFor(() => expect(choice).toHaveAttribute('data-highlighted'))
  fireEvent.click(choice)
  const range = await screen.findByRole('textbox', { name: 'Page range' })
  for (const bad of ['', '9', 'one']) {
    fireEvent.change(range, { target: { value: bad } })
    fireEvent.keyDown(range, { key: 'Enter' })
    expect(screen.getByRole('status')).toHaveTextContent('The project has 4 pages.')
    expect(range).toBeInvalid()
    expect(first).toBeDisabled()
    expect(second).toBeDisabled()
  }

  fireEvent.change(range, { target: { value: '2, 4-' } })
  fireEvent.keyDown(range, { key: 'Enter' })
  expect(screen.getByText('Pages (2): 2, 4')).toBeInTheDocument()
  expect(screen.getByText('On none of the chosen pages')).toBeInTheDocument()
  expect(second).toBeDisabled()
  fireEvent.click(first)
  await waitFor(() => expect(restore).toHaveBeenLastCalledWith('c1', ['p2', 'p4']))
})
