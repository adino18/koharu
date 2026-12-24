import { QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { PageRail } from '@/components/editor/PageRail'
import { StatusBar } from '@/components/editor/StatusBar'
import type { PageState } from '@/lib/pages'
import { projectKey, queryClient, stagesLeftKey } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type PageSummary, type Stage } from '@koharu/ipc/protocol'

const all: Stage[] = ['detect', 'recognize', 'inpaint', 'translate']
/** Each page's stages left, and how many of its texts are translated. */
const book: Record<string, [Stage[], number]> = {
  p1: [['translate'], 0],
  p2: [[], 2],
  p3: [['translate'], 0],
  p4: [['translate'], 1],
  p5: [all, 0],
}

function open(shown = 'p1') {
  const pages = Object.entries(book).map(([id, [, translated]]): PageSummary => ({
    id,
    size: { width: 100, height: 100 },
    background: null,
    texts: 2,
    translated,
  }))
  queryClient.setQueryData(projectKey, {
    name: 'Book',
    page: shown,
    pages,
    history: { steps: [], current: 0 },
    meta: {},
    revisions: {},
  })
  queryClient.setQueryData(['page'], { id: shown, size: pages[0].size, layers: [] })
  tellLeft(book)
  useKoharuStore.setState({ selectedPages: [shown] })
}

function tellLeft(left: Record<string, [Stage[], number]>) {
  const stages = Object.fromEntries(Object.entries(left).map(([id, [stages]]) => [id, stages]))
  queryClient.setQueryData(stagesLeftKey, stages)
}

function show(ui: ReactNode) {
  return render(<QueryClientProvider client={queryClient}>{ui}</QueryClientProvider>)
}

const filter = (...pageFilter: PageState[]) => act(() => useKoharuStore.setState({ pageFilter }))
const listed = () =>
  [...document.querySelectorAll('[data-page]')].map((page) => page.getAttribute('data-page'))
const page = (id: string) => document.querySelector(`[data-page=${id}]`)!
const selected = () => useKoharuStore.getState().selectedPages

beforeEach(() => {
  vi.spyOn(commands, 'show').mockResolvedValue(null as never)
  vi.spyOn(commands, 'edit').mockResolvedValue(null as never)
})

describe('the page field', () => {
  const field = () => screen.getByRole<HTMLInputElement>('textbox', { name: 'Go to page' })

  it('goes to the page typed on Enter, or the nearest there is', async () => {
    const user = userEvent.setup()
    open()
    show(<StatusBar onZoomChange={() => undefined} />)
    for (const [typed, shown] of [
      ['4', 'p4'],
      ['99', 'p5'],
      ['３', 'p3'],
    ]) {
      await user.click(field())
      await user.clear(field())
      await user.type(field(), `${typed}{Enter}`)
      await waitFor(() => expect(commands.show).toHaveBeenLastCalledWith(shown, null))
      expect(field()).not.toHaveFocus()
    }
  })

  it('puts the number back on Escape and when it is left', async () => {
    const user = userEvent.setup()
    open('p2')
    show(<StatusBar onZoomChange={() => undefined} />)
    await user.type(field(), '4{Escape}')
    expect(field()).toHaveValue('2')
    await user.type(field(), '4')
    await user.tab()
    expect(field()).toHaveValue('2')
    expect(commands.show).not.toHaveBeenCalled()
  })

  it('takes the focus on its shortcut', () => {
    open()
    show(<StatusBar onZoomChange={() => undefined} />)
    fireEvent.keyDown(document, { key: 'N', code: 'KeyN', ctrlKey: true, shiftKey: true })
    expect(field()).toHaveFocus()
  })
})

describe('the page filter', () => {
  it('counts each state, and lists the pages in any it has', async () => {
    const user = userEvent.setup()
    open()
    show(<PageRail />)
    await user.click(screen.getByRole('button', { name: 'Filter pages' }))
    const items = await screen.findAllByRole('menuitemcheckbox')
    expect(items.map((item) => item.textContent)).toEqual([
      'Not processed1',
      'Not read (OCR)1',
      'Not cleaned1',
      'Not translated3',
      'Partly translated1',
      'Done1',
    ])
    await user.click(items[4])
    await user.click(items[5])
    expect(listed()).toEqual(['p2', 'p4'])
    // Each keeps its number in the project.
    expect(within(page('p4') as HTMLElement).getByText('Page 4')).toBeInTheDocument()
  })

  it('selects a range of the listed pages only', () => {
    open()
    show(<PageRail />)
    filter('untranslated')
    expect(listed()).toEqual(['p1', 'p3', 'p5'])
    fireEvent.click(page('p1'))
    fireEvent.click(page('p5'), { shiftKey: true })
    expect(selected()).toEqual(['p1', 'p3', 'p5'])
  })

  it('drops the pages that leave the list from the selection, but not the page shown', async () => {
    open()
    show(<PageRail />)
    filter('untranslated')
    act(() => useKoharuStore.setState({ selectedPages: ['p1', 'p3', 'p5'] }))
    act(() => tellLeft({ ...book, p1: [[], 2], p3: [[], 2] }))
    await waitFor(() => expect(selected()).toEqual(['p5']))
    act(() => tellLeft({ ...book, p1: [[], 2], p3: [[], 2], p5: [[], 2] }))
    await waitFor(() => expect(selected()).toEqual(['p1']))
    fireEvent.click(screen.getByRole('button', { name: 'Show all pages' }))
    expect(listed()).toEqual(['p1', 'p2', 'p3', 'p4', 'p5'])
  })

  it('moves a page by a drag only while every page shows', () => {
    open()
    show(<PageRail />)
    const drag = () => {
      const at = { button: 0, isPrimary: true, clientX: 0 }
      fireEvent.pointerDown(page('p1'), { ...at, clientY: 0 })
      fireEvent.pointerMove(document, { ...at, clientY: 40 })
      const dragged = page('p1').classList.contains('opacity-50')
      fireEvent.pointerUp(document, { ...at, clientY: 40 })
      return dragged
    }
    expect(drag()).toBe(true)
    filter('untranslated')
    expect(drag()).toBe(false)
  })
})
