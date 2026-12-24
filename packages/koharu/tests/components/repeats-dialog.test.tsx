import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, expect, it, vi } from 'vitest'

import { RepeatsDialog } from '@/components/editor/RepeatsDialog'
import { projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type Repeat } from '@koharu/ipc/protocol'

const repeat = (page: string, y: number, recognised = true): Repeat => ({
  page,
  rect: { x: 10, y, width: 30, height: 10 },
  score: 0.9,
  recognised,
})
/** What each page has: `p1` and `p3` the mark, `p2` art where it would be, and `p4` nothing. */
const found: Record<string, Repeat[]> = {
  p1: [repeat('p1', 5)],
  p2: [repeat('p2', 5, false)],
  p3: [repeat('p3', 5), repeat('p3', 150)],
  p4: [],
}

beforeEach(() => {
  queryClient.setQueryData<ProjectView>(projectKey, {
    name: 'Book',
    page: 'p1',
    pages: Object.keys(found).map((id) => ({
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
  vi.spyOn(commands, 'seekRepeats').mockResolvedValue(true)
  vi.spyOn(commands, 'findRepeats').mockImplementation(async (page) => found[page] ?? [])
  vi.spyOn(commands, 'getPageThumbnail').mockResolvedValue(new ArrayBuffer(0))
  vi.spyOn(commands, 'clearRepeats').mockResolvedValue(1)
})

function open(onClose = vi.fn()) {
  return render(
    <QueryClientProvider client={queryClient}>
      <RepeatsDialog onClose={onClose} />
    </QueryClientProvider>,
  )
}
const box = (name: string) => screen.getByRole('checkbox', { name })
const clear = () => fireEvent.click(screen.getByRole('button', { name: 'Clear' }))

it('clears where the mark is recognised, and elsewhere only what is ticked by hand', async () => {
  const close = vi.fn()
  open(close)

  expect(await screen.findByText('Found on 2 of 4 pages')).toBeInTheDocument()
  expect(commands.findRepeats).toHaveBeenCalledWith('p2', 'place')
  expect(box('Page 1')).toBeChecked()
  expect(box('Page 2')).not.toBeChecked()

  fireEvent.click(box('Recognised'))
  expect(box('Page 1')).not.toBeChecked()
  fireEvent.click(box('Page 3'))
  fireEvent.click(box('Page 2'))
  clear()

  await waitFor(() => expect(commands.clearRepeats).toHaveBeenCalledOnce())
  expect(commands.clearRepeats).toHaveBeenCalledWith([...found.p3, ...found.p2])
  expect(close).toHaveBeenCalled()
})

it('searches and clears only the pages of a typed range, and none for one it cannot read', async () => {
  useKoharuStore.setState({ repeatsWithin: 'page' })
  open()
  await screen.findByText('Found on 2 of 4 pages')
  vi.mocked(commands.findRepeats).mockClear()

  fireEvent.click(screen.getByRole('combobox', { name: 'Scope' }))
  const choice = await screen.findByRole('option', { name: 'Page range' })
  fireEvent.mouseMove(choice)
  await waitFor(() => expect(choice).toHaveAttribute('data-highlighted'))
  fireEvent.click(choice)
  const range = await screen.findByRole('textbox', { name: 'Page range' })
  for (const bad of ['9', 'one']) {
    fireEvent.change(range, { target: { value: bad } })
    fireEvent.keyDown(range, { key: 'Enter' })
    expect(screen.getByRole('status')).toHaveTextContent('The project has 4 pages.')
  }
  fireEvent.change(range, { target: { value: '3-' } })
  expect(commands.findRepeats).not.toHaveBeenCalled()
  expect(screen.getByRole('button', { name: 'Clear' })).toBeDisabled()

  fireEvent.keyDown(range, { key: 'Enter' })
  expect(await screen.findByText('Found on 1 of 2 pages')).toBeInTheDocument()
  expect(vi.mocked(commands.findRepeats).mock.calls).toEqual([
    ['p3', 'page'],
    ['p4', 'page'],
  ])
  clear()
  await waitFor(() => expect(commands.clearRepeats).toHaveBeenCalledWith(found.p3))
})

it('stops searching once it closes', async () => {
  const first = Promise.withResolvers<Repeat[]>()
  vi.mocked(commands.findRepeats).mockImplementationOnce(() => first.promise)
  const view = open()
  await waitFor(() => expect(commands.findRepeats).toHaveBeenCalledOnce())

  view.unmount()
  first.resolve([])
  await new Promise((resolve) => setTimeout(resolve, 20))
  expect(commands.findRepeats).toHaveBeenCalledOnce()
})
