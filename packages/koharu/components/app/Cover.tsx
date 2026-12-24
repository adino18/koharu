'use client'

import { Eye, EyeOff } from 'lucide-react'
import Image from 'next/image'
import { useEffect, useId, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'

import { useMacOS, WindowControls } from '@/components/app/WindowChrome'
import { send } from '@/lib/queries'
import { useKeyboard, useShortcut } from '@/lib/shortcuts'
import { useKoharuStore } from '@/lib/store'
import { commands } from '@koharu/ipc/protocol'
import { Button } from '@koharu/ui/components/button'
import { Tooltip, TooltipContent, TooltipTrigger } from '@koharu/ui/components/tooltip'

const PRESSES = ['pointerdown', 'pointerup', 'mousedown', 'mouseup', 'click'] as const
const FOCUSES = ['focus', 'blur', 'focusin', 'focusout'] as const

const toggle = () => {
  const { hidden, setHidden } = useKoharuStore.getState()
  setHidden(!hidden)
}

/** The hide shortcut's options. It hears the key before a field, a menu, or the feedback form can
 * keep it, and before the cover stops every other one; only a key being recorded in Settings →
 * Keyboard is left alone. */
const anywhere = {
  preventDefault: true,
  enableOnFormTags: true,
  enableOnContentEditable: true,
  eventListenerOptions: { capture: true },
  ignoreEventWhen: ({ target }: KeyboardEvent) =>
    target instanceof Element && target.closest('[data-recording=true]') !== null,
} as const

/** Hides everything in the window behind an opaque cover, and shows it again as it was: what's
 * under it stays mounted, never hears that it lost the focus, and never sees the presses that hide
 * and show it, so no typing is dropped, no popover closes, and runs go on. */
export function Cover() {
  const hidden = useKoharuStore((state) => state.hidden)
  // The native canvas takes the keys while it types, whatever covers it.
  useEffect(() => send(commands.setHidden, hidden), [hidden])
  // A held key repeats.
  useShortcut('hide', (_, { repeat }) => !repeat && toggle(), anywhere)
  // Heard at the window, before the document, where a press outside a popover closes it.
  useEffect(() => {
    // Whether the press going on began on the cover or a button of its own. One that began under
    // it, such as a drag of a row, still hears that it ended.
    let own = false
    const press = (event: Event) => {
      const target = event.target instanceof Element ? event.target : null
      const button = target?.closest('[data-hides]')
      const on = Boolean(button ?? target?.closest('[data-cover]'))
      if (event.type === 'pointerdown') own = on
      if (!on || (!own && event.type.endsWith('up'))) return
      event.stopImmediatePropagation()
      // A press would move the focus.
      if (event.type === 'mousedown') event.preventDefault()
      if (button && event.type === 'click') toggle()
    }
    for (const type of PRESSES) window.addEventListener(type, press, true)
    return () => {
      for (const type of PRESSES) window.removeEventListener(type, press, true)
    }
  }, [])
  return hidden ? createPortal(<Covering />, document.body) : null
}

/** The title bar's button that hides everything, and on the cover's, shows it again. `Cover` hears
 * its press. */
export function HideButton() {
  const { t } = useTranslation()
  const keyboard = useKeyboard()
  const hidden = useKoharuStore((state) => state.hidden)
  const label = hidden ? t('hidden.show') : t('menu.hideContent')
  const button = (
    <button
      type='button'
      data-hides
      aria-label={label}
      className='relative z-10 mr-2 grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground transition-colors outline-none hover:bg-primary/10 hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50'
    />
  )
  const Icon = hidden ? Eye : EyeOff
  return (
    <Tooltip>
      <TooltipTrigger render={button}>
        <Icon className='size-3.5' />
      </TooltipTrigger>
      {/* One would open under the cover. */}
      {!hidden && (
        <TooltipContent side='bottom'>
          {label}
          <span className='ml-2 opacity-60'>{keyboard.label('hide')}</span>
        </TooltipContent>
      )}
    </Tooltip>
  )
}

/** The cover: a modal dialog, which the browser draws over every popover, dialog, and toast, those
 * that open later too, and beside which nothing in the page can be pressed, focused, or read. It
 * has a title bar of its own, without the project's and the page's names, so the window can still
 * be moved and closed. It's opaque, as the native canvas shows wherever the page isn't. */
function Covering() {
  const { t } = useTranslation()
  const keyboard = useKeyboard()
  const macOS = useMacOS()
  const title = useId()
  const dialog = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const cover = dialog.current
    if (!cover) return
    // The window's own focus, as when another app comes forward, is still told.
    const focus = (event: Event) => {
      if (event.target instanceof Element) event.stopImmediatePropagation()
    }
    const key = (event: KeyboardEvent) => {
      event.stopPropagation()
      const { key, target } = event
      const pressed = (key === 'Enter' || key === ' ') && target !== cover
      if (key !== 'Tab' && !(pressed && cover.contains(target as Node))) event.preventDefault()
    }
    for (const type of FOCUSES) window.addEventListener(type, focus, true)
    // Under the document, where the hide shortcut hears its key first. A key let go is still
    // told, so one held as the cover came, such as Space's Hand tool, ends.
    document.documentElement.addEventListener('keydown', key, true)
    cover.showModal()
    // Not on its button, which the next Space or Enter of what was being typed would press.
    cover.focus()
    return () => {
      // Closing gives the focus back to what had it.
      cover.close()
      document.documentElement.removeEventListener('keydown', key, true)
      for (const type of FOCUSES) window.removeEventListener(type, focus, true)
    }
  }, [])

  return (
    <dialog
      ref={dialog}
      tabIndex={-1}
      aria-labelledby={title}
      className='fixed inset-0 m-0 flex h-dvh max-h-none w-dvw max-w-none flex-col overflow-hidden border-0 bg-[var(--surface-titlebar)] p-0 text-foreground outline-none select-none'
    >
      <div
        data-tauri-drag-region='deep'
        className='relative flex h-10 shrink-0 items-center text-[12px]'
      >
        {macOS ? (
          <div className='w-[84px] shrink-0' />
        ) : (
          <div className='grid h-full w-10 shrink-0 place-items-center'>
            <Image src='/icon.png' alt='' width={16} height={16} draggable={false} />
          </div>
        )}
        <span className='pointer-events-none absolute left-1/2 -translate-x-1/2 text-[11px] text-muted-foreground'>
          Koharu
        </span>
        <div className='flex-1' />
        <HideButton />
        {!macOS && <WindowControls />}
      </div>
      <div
        data-cover
        className='grid min-h-0 flex-1 place-content-center justify-items-center gap-3 rounded-t-2xl bg-[var(--surface-canvas)] p-6 text-center'
      >
        <EyeOff className='size-8 text-muted-foreground/60' strokeWidth={1.5} />
        <p id={title} className='text-[13px] text-muted-foreground'>
          {t('hidden.title')}
        </p>
        <Button type='button' variant='outline' size='sm' data-hides>
          <Eye />
          {t('hidden.show')}
          <span className='text-muted-foreground'>{keyboard.label('hide')}</span>
        </Button>
      </div>
    </dialog>
  )
}
