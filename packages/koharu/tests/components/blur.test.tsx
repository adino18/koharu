import { QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'

import { PageRail } from '@/components/editor/PageRail'
import { StatusBar } from '@/components/editor/StatusBar'
import { useBlur } from '@/lib/blur'
import { projectKey, queryClient } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type PageSummary } from '@koharu/ipc/protocol'

const size = { width: 100, height: 100 }

function Window() {
  useBlur()
  return (
    <>
      <PageRail />
      <StatusBar onZoomChange={() => undefined} />
      <input aria-label='Field' />
      <button data-recording='true'>Record</button>
    </>
  )
}

/** Three pages, the first shown, and the numbers of those whose picture is blurred. */
async function show() {
  const pages = ['p1', 'p2', 'p3'].map((id): PageSummary => ({
    id,
    size,
    background: { file: id, visible: true, region: null },
    texts: 0,
    translated: 0,
  }))
  queryClient.setQueryData(projectKey, {
    name: 'Book',
    page: 'p1',
    pages,
    history: { steps: [], current: 0 },
    meta: {},
    revisions: {},
  })
  queryClient.setQueryData(['page'], { id: 'p1', size, layers: [] })
  render(
    <QueryClientProvider client={queryClient}>
      <Window />
    </QueryClientProvider>,
  )
  await waitFor(() => expect(screen.getAllByRole('img', { name: /^Page/ })).toHaveLength(3))
  return () =>
    screen
      .getAllByRole('img', { name: /^Page/ })
      .flatMap((picture, at) => (picture.classList.contains('blurred-picture') ? [at + 1] : []))
}

const f9 = (more: KeyboardEventInit = {}) =>
  fireEvent.keyDown(document.activeElement ?? document.body, { key: 'F9', code: 'F9', ...more })
const select = (...selectedPages: string[]) => act(() => useKoharuStore.setState({ selectedPages }))

beforeEach(() => {
  useKoharuStore.setState({ blur: { on: false, except: [] }, selectedPages: ['p1'] })
  vi.spyOn(commands, 'getPageThumbnail').mockResolvedValue(new ArrayBuffer(1))
  URL.createObjectURL = vi.fn(() => 'blob:page')
  URL.revokeObjectURL = vi.fn()
})

it('blurs everything on F9 and shows it on the next, whatever single pages were', async () => {
  const setBlur = vi.spyOn(commands, 'setBlur').mockResolvedValue(null)
  const blurred = await show()
  await waitFor(() => expect(setBlur).toHaveBeenLastCalledWith({ on: false, except: [] }))
  select('p2')
  f9({ shiftKey: true })
  expect(blurred()).toEqual([2])

  // From a field too, but not while a key is being recorded.
  screen.getByRole('textbox', { name: 'Field' }).focus()
  f9()
  expect(blurred()).toEqual([1, 2, 3])
  await waitFor(() => expect(setBlur).toHaveBeenLastCalledWith({ on: true, except: [] }))
  screen.getByRole('button', { name: 'Record' }).focus()
  f9()
  expect(blurred()).toEqual([1, 2, 3])

  screen.getByRole('textbox', { name: 'Field' }).focus()
  f9({ shiftKey: true })
  expect(blurred()).toEqual([1, 3])
  f9()
  expect(blurred()).toEqual([])
})

it('turns only the pages asked for: all to blurred, unless they are', async () => {
  vi.spyOn(commands, 'setBlur').mockResolvedValue(null)
  const user = userEvent.setup()
  const blurred = await show()
  select('p2')
  f9({ shiftKey: true })
  select('p2', 'p3')
  f9({ shiftKey: true })
  expect(blurred()).toEqual([2, 3])
  f9({ shiftKey: true })
  expect(blurred()).toEqual([])

  // A page's own menu is for that page, whichever are selected.
  await user.click(screen.getByRole('button', { name: 'Actions for Page 1' }))
  await user.click(await screen.findByRole('menuitemcheckbox', { name: 'Blur' }))
  expect(blurred()).toEqual([1])
  const bar = within(screen.getByRole('contentinfo'))
  await user.click(bar.getByRole('button', { name: 'Blur' }))
  expect(blurred()).toEqual([])
  expect(bar.queryByRole('button', { name: 'Blur' })).not.toBeInTheDocument()

  // The reader shows its own pages, whatever is selected behind it.
  act(() => useKoharuStore.setState({ reading: true, spread: ['p1', 'p2'] }))
  f9({ shiftKey: true })
  expect(blurred()).toEqual([1, 2])
  act(() => useKoharuStore.setState({ reading: false }))
})
