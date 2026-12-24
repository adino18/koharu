import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render as testingRender, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { StrictMode, type ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { TitleBar } from '@/components/app/TitleBar'
import { WindowControls } from '@/components/app/WindowChrome'
import { projectKey, queryClient } from '@/lib/queries'
import { commands } from '@koharu/ipc/protocol'

const nativeWindow = vi.hoisted(() => ({
  close: vi.fn(async () => undefined),
  isMaximized: vi.fn(async () => false),
  minimize: vi.fn(async () => undefined),
  onResized: vi.fn(async () => () => undefined),
  startResizeDragging: vi.fn(async () => undefined),
  toggleMaximize: vi.fn(async () => undefined),
}))
const nativeOpenUrl = vi.hoisted(() => vi.fn(async () => undefined))
const nativeGetVersion = vi.hoisted(() => vi.fn(async () => '0.62.0'))

vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => nativeWindow }))
vi.mock('@tauri-apps/api/app', () => ({ getVersion: nativeGetVersion }))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: nativeOpenUrl }))

function render(ui: ReactNode) {
  return testingRender(<QueryClientProvider client={queryClient}>{ui}</QueryClientProvider>)
}

describe('window chrome', () => {
  it('registers one native resize listener in React strict mode', async () => {
    const unlisten = vi.fn()
    nativeWindow.onResized.mockClear()
    nativeWindow.onResized.mockResolvedValueOnce(unlisten)

    const view = render(
      <StrictMode>
        <WindowControls />
      </StrictMode>,
    )

    await waitFor(() => expect(nativeWindow.onResized).toHaveBeenCalledTimes(1))
    view.unmount()
    await waitFor(() => expect(unlisten).toHaveBeenCalledTimes(1))
  })

  it('starts native resize dragging from every frameless window edge', () => {
    nativeWindow.startResizeDragging.mockClear()
    const view = render(<WindowControls />)
    const directions = [
      'North',
      'South',
      'East',
      'West',
      'NorthEast',
      'NorthWest',
      'SouthEast',
      'SouthWest',
    ]

    for (const direction of directions) {
      fireEvent.pointerDown(
        view.container.querySelector(`[data-window-resize-handle="${direction}"]`)!,
        { button: 0 },
      )
    }

    expect(nativeWindow.startResizeDragging.mock.calls).toEqual(
      directions.map((direction) => [direction]),
    )
  })

  it('removes resize handles while the window is maximized', async () => {
    nativeWindow.isMaximized.mockResolvedValueOnce(true)
    const view = render(<WindowControls />)

    await waitFor(() =>
      expect(view.container.querySelector('[data-window-resize-handle]')).not.toBeInTheDocument(),
    )
  })

  it('opens community links through the Tauri opener plugin', async () => {
    nativeOpenUrl.mockClear()
    const user = userEvent.setup()
    render(<TitleBar />)

    await user.click(screen.getByRole('menuitem', { name: 'Help' }))
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Discord' }))
    expect(nativeOpenUrl).toHaveBeenLastCalledWith('https://discord.gg/mHvHkxGnUY')

    await user.click(screen.getByRole('menuitem', { name: 'Help' }))
    fireEvent.click(await screen.findByRole('menuitem', { name: 'GitHub' }))
    expect(nativeOpenUrl).toHaveBeenLastCalledWith('https://github.com/koharu-rs/koharu')
  })

  it('shows the current version and author in About', async () => {
    const user = userEvent.setup()
    render(<TitleBar />)

    await user.click(screen.getByRole('menuitem', { name: 'Help' }))
    await user.click(await screen.findByRole('menuitem', { name: 'About' }))

    expect(await screen.findByRole('heading', { name: 'Koharu' })).toBeInTheDocument()
    expect(await screen.findByText('0.62.0')).toBeInTheDocument()
    expect(screen.getByText('Mayo Takanashi')).toBeInTheDocument()
    expect(nativeGetVersion).toHaveBeenCalledTimes(1)
  })
})

describe('the page field', () => {
  const field = () => screen.getByRole<HTMLInputElement>('textbox', { name: 'Go to page' })

  /** Shows the title bar over a project of five pages, with the second shown. */
  function open() {
    const size = { width: 100, height: 100 }
    const pages = ['p1', 'p2', 'p3', 'p4', 'p5'].map((id) => ({
      id,
      size,
      background: null,
      texts: 0,
      translated: 0,
    }))
    queryClient.setQueryData(projectKey, {
      name: 'Book',
      page: 'p2',
      pages,
      history: { steps: [], current: 0 },
      meta: {},
      revisions: {},
    })
    queryClient.setQueryData(['page'], { id: 'p2', size, layers: [] })
    render(<TitleBar />)
  }

  beforeEach(() => {
    vi.spyOn(commands, 'show')
      .mockReset()
      .mockResolvedValue(null as never)
  })

  it('goes to the page typed on Enter, or the nearest there is', async () => {
    const user = userEvent.setup()
    open()
    for (const [typed, shown] of [
      ['4', 'p4'],
      ['99', 'p5'],
      ['0', 'p1'],
      ['３', 'p3'],
    ]) {
      await user.click(field())
      await user.clear(field())
      await user.type(field(), `${typed}{Enter}`)
      await waitFor(() => expect(commands.show).toHaveBeenLastCalledWith(shown, null))
      expect(field()).not.toHaveFocus()
    }
  })

  it('keeps the page shown on Escape and when it is left', async () => {
    const user = userEvent.setup()
    open()
    await user.type(field(), '4{Escape}')
    expect(field()).toHaveValue('2')
    await user.type(field(), '4')
    await user.tab()
    expect(field()).toHaveValue('2')
    expect(commands.show).not.toHaveBeenCalled()
  })

  it('leaves Enter to an input method while it composes', () => {
    open()
    fireEvent.change(field(), { target: { value: '４' } })
    fireEvent.keyDown(field(), { key: 'Enter', isComposing: true })
    expect(field()).toHaveValue('４')
    expect(commands.show).not.toHaveBeenCalled()
  })
})
