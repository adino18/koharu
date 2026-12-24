import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'

import { RepeatsDialog } from '@/components/editor/RepeatsDialog'
import { projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { commands, type Repeat } from '@koharu/ipc/protocol'

it('clears what was found on every page but the ones left out', async () => {
  const pages = ['p1', 'p2', 'p3'].map((id) => ({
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
  const repeat = (page: string, y: number): Repeat => ({
    page,
    rect: { x: 10, y, width: 30, height: 10 },
    score: 0.9,
  })
  const found = [repeat('p1', 5), repeat('p3', 5), repeat('p3', 150)]
  const find = vi.spyOn(commands, 'findRepeats').mockResolvedValue(found)
  vi.spyOn(commands, 'getPageThumbnail').mockResolvedValue(new ArrayBuffer(0))
  const clear = vi.spyOn(commands, 'clearRepeats').mockResolvedValue(1)
  const close = vi.fn()
  render(
    <QueryClientProvider client={queryClient}>
      <RepeatsDialog onClose={close} />
    </QueryClientProvider>,
  )

  expect(await screen.findByText('Found on 2 of 3 pages')).toBeInTheDocument()
  expect(find).toHaveBeenCalledWith(['p1', 'p2', 'p3'])
  fireEvent.click(screen.getByRole('checkbox', { name: 'Page 1' }))
  fireEvent.click(screen.getByRole('button', { name: 'Clear' }))

  await waitFor(() => expect(clear).toHaveBeenCalledWith([found[1], found[2]]))
  expect(close).toHaveBeenCalled()
})
