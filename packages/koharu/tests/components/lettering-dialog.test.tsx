import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'

import { LetteringDialog } from '@/components/editor/LetteringDialog'
import { projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { commands, type PageId } from '@koharu/ipc/protocol'

const dialog = () =>
  render(
    <QueryClientProvider client={queryClient}>
      <LetteringDialog onClose={() => undefined} />
    </QueryClientProvider>,
  )

it('fixes the kinds ticked on every page or a typed range, one run at a time, and tells which it changed', async () => {
  queryClient.setQueryData<ProjectView>(projectKey, {
    name: 'Book',
    page: 'p1',
    pages: ['p1', 'p2', 'p3', 'p4'].map((id) => ({
      id,
      size: { width: 100, height: 200 },
      background: null,
      texts: 0,
      translated: 0,
    })),
    history: { steps: [], current: 0 },
    meta: {},
    revisions: {},
  })
  const first = Promise.withResolvers<PageId[]>()
  const refit = vi.spyOn(commands, 'refitTranslations').mockReturnValueOnce(first.promise)
  const closed = dialog()
  fireEvent.click(screen.getByRole('button', { name: 'Fix' }))
  await waitFor(() =>
    expect(refit).toHaveBeenLastCalledWith(null, ['covered', 'small', 'large', 'column']),
  )

  // Closed while it works, and opened again, it still can't start another.
  closed.unmount()
  dialog()
  const fix = screen.getByRole('button', { name: 'Fix' })
  expect(fix).toBeDisabled()
  first.resolve([])
  await waitFor(() => expect(fix).toBeEnabled())

  refit.mockResolvedValueOnce(['p2', 'p4'])
  fireEvent.click(screen.getByRole('combobox', { name: 'Scope' }))
  const choice = await screen.findByRole('option', { name: 'Page range' })
  fireEvent.mouseMove(choice)
  await waitFor(() => expect(choice).toHaveAttribute('data-highlighted'))
  fireEvent.click(choice)
  const range = await screen.findByRole('textbox', { name: 'Page range' })
  expect(fix).toBeDisabled()
  fireEvent.change(range, { target: { value: '2-' } })
  fireEvent.keyDown(range, { key: 'Enter' })
  const kinds = screen.getAllByRole('checkbox')
  for (const kind of kinds) fireEvent.click(kind)
  expect(fix).toBeDisabled()
  fireEvent.click(kinds[3])
  fireEvent.click(fix)
  expect(await screen.findByText('Pages (2): 2, 4')).toBeInTheDocument()
  expect(refit).toHaveBeenLastCalledWith(['p2', 'p3', 'p4'], ['column'])
})
