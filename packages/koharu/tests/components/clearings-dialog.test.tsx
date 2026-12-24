import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'

import { ClearingsDialog } from '@/components/editor/ClearingsDialog'
import { projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { commands } from '@koharu/ipc/protocol'

it('restores a clearing on all its pages, or on the ones given', async () => {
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
  ])
  vi.spyOn(commands, 'getClearingPicture').mockResolvedValue(new ArrayBuffer(0))
  const restore = vi.spyOn(commands, 'restoreClearing').mockResolvedValue([])
  const dialog = (only?: string[]) => (
    <QueryClientProvider client={queryClient}>
      <ClearingsDialog pages={only} onClose={() => undefined} />
    </QueryClientProvider>
  )
  const { rerender } = render(dialog())

  expect(await screen.findByText('Pages (3): 1–2, 4')).toBeInTheDocument()
  const button = screen.getByRole('button', { name: /^Restore/ })
  fireEvent.click(button)
  await waitFor(() => expect(restore).toHaveBeenLastCalledWith('c1', null))

  rerender(dialog(['p2']))
  await waitFor(() => expect(button).toBeEnabled())
  fireEvent.click(button)
  await waitFor(() => expect(restore).toHaveBeenLastCalledWith('c1', ['p2']))

  rerender(dialog(['p3']))
  await waitFor(() => expect(button).toBeDisabled())
})
