import { QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { useState } from 'react'
import { useHotkeys } from 'react-hotkeys-hook'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { Cover, HideButton } from '@/components/app/Cover'
import { queryClient } from '@/lib/queries'
import { useShortcut } from '@/lib/shortcuts'
import { useKoharuStore } from '@/lib/store'
import { commands } from '@koharu/ipc/protocol'
import { Popover, PopoverContent, PopoverTrigger } from '@koharu/ui/components/popover'

const undo = vi.fn()
const escape = vi.fn()

/** A window with a field that drops its typing when it's left, a popover, and the editor's keys. */
function Editor() {
  const [typed, setTyped] = useState<string | null>(null)
  useShortcut('undo', undo)
  useHotkeys('escape', escape)
  return (
    <>
      <HideButton />
      <input
        aria-label='Number'
        value={typed ?? '1'}
        onChange={(event) => setTyped(event.target.value)}
        onBlur={() => setTyped(null)}
      />
      <Popover>
        <PopoverTrigger>Open</PopoverTrigger>
        <PopoverContent>
          <input aria-label='Name' />
        </PopoverContent>
      </Popover>
      <Cover />
    </>
  )
}

function show() {
  vi.spyOn(commands, 'getKeyboard').mockResolvedValue({})
  const hide = vi.spyOn(commands, 'setHidden').mockResolvedValue(null)
  render(
    <QueryClientProvider client={queryClient}>
      <Editor />
    </QueryClientProvider>,
  )
  return hide
}

const cover = () => screen.queryByRole('dialog', { name: 'Content hidden' })
const press = (key: string, more: KeyboardEventInit = {}) =>
  fireEvent.keyDown(document.activeElement ?? document.body, { key, code: key, ...more })
/** A press as the mouse makes it: the focus moves unless the press is prevented. */
const click = (button: HTMLElement) => {
  fireEvent.pointerDown(button)
  if (fireEvent.mouseDown(button)) button.focus()
  fireEvent.pointerUp(button)
  fireEvent.mouseUp(button)
  fireEvent.click(button)
}

beforeEach(() => {
  undo.mockClear()
  escape.mockClear()
  useKoharuStore.setState({ hidden: false })
})

describe('the cover', () => {
  it('keeps what is under it mounted with its typing and focus, and shows it after one press', async () => {
    const told = show()
    const field = screen.getByRole<HTMLInputElement>('textbox', { name: 'Number' })
    act(() => field.focus())
    fireEvent.change(field, { target: { value: '7' } })
    // From the field, with the shortcut and with each of the buttons.
    const ways = [
      () => press('F9'),
      () => click(within(cover() ?? document.body).getAllByRole('button')[0]!),
      () => click(screen.getByText('Show again')),
    ]
    for (const [hide, reveal] of [
      [ways[0]!, ways[0]!],
      [ways[1]!, ways[2]!],
      [ways[0]!, ways[1]!],
    ] as const) {
      hide()
      expect(cover()).toBeVisible()
      expect(field).not.toHaveFocus()
      reveal()
      expect(cover()).toBeNull()
      expect(screen.getByRole('textbox', { name: 'Number' })).toBe(field)
      expect(field).toHaveFocus()
      expect(field).toHaveValue('7')
    }
    await waitFor(() => expect(told).toHaveBeenLastCalledWith(false))
  })

  it('takes every key but its own shortcut, and leaves an open popover open', async () => {
    show()
    fireEvent.click(screen.getByText('Open'))
    const name = await screen.findByLabelText('Name')
    act(() => name.focus())
    press('F9')
    press('z', { code: 'KeyZ', ctrlKey: true })
    press('Escape')
    press('Enter')
    press(' ', { code: 'Space' })
    expect(undo).not.toHaveBeenCalled()
    expect(escape).not.toHaveBeenCalled()
    expect(cover()).toBeVisible()
    // Held, the key doesn't show it again.
    press('F9', { repeat: true })
    expect(cover()).toBeVisible()
    press('F9')
    await waitFor(() => expect(name).toHaveFocus())
    expect(name).toBeInTheDocument()
    expect(screen.getByText('Open')).toHaveAttribute('aria-expanded', 'true')
    act(() => name.blur())
    press('z', { code: 'KeyZ', ctrlKey: true })
    expect(undo).toHaveBeenCalledTimes(1)
  })

  it('lets a drag that began under it hear that it ended', () => {
    show()
    const ended = vi.fn()
    document.addEventListener('pointerup', ended)
    fireEvent.pointerDown(screen.getByText('Open'))
    press('F9')
    fireEvent.pointerUp(screen.getByText('Content hidden'))
    expect(ended).toHaveBeenCalledTimes(1)
    fireEvent.pointerDown(screen.getByText('Content hidden'))
    fireEvent.pointerUp(screen.getByText('Content hidden'))
    expect(ended).toHaveBeenCalledTimes(1)
    document.removeEventListener('pointerup', ended)
  })
})
