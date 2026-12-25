'use client'

import { useEffect } from 'react'

import { commands, type Blur, type PageId } from '@koharu/ipc/protocol'

import { send } from './queries'
import { useShortcut } from './shortcuts'
import { useKoharuStore } from './store'

const covers = ({ on, except }: Blur, page: PageId) => on !== except.includes(page)

/** Whether what belongs to `page` is blurred, or, given none, what belongs to no page, such as a
 * project's name. */
export function useBlurred(page?: PageId | null): boolean {
  return useKoharuStore(({ blur }) => (page == null ? blur.on : covers(blur, page)))
}

/** `name` for a sentence that has it, such as a dialog's title, or dots while it's blurred: one of
 * `page`, or, given none, of no page. */
export function useBlurredName(page?: PageId | null): (name: string) => string {
  const blurred = useBlurred(page)
  return (name) => (blurred ? '•••' : name)
}

/** Whether every one of `pages` is blurred, and so whether turning them over shows them. */
export function useAllBlurred(pages: PageId[]): boolean {
  return useKoharuStore(({ blur }) => pages.length > 0 && pages.every((page) => covers(blur, page)))
}

/** The pages Blur Selected Pages is for: those selected, or in the reader, those it shows. */
export function useBlurPages(): PageId[] {
  return useKoharuStore(({ reading, spread, selectedPages }) => (reading ? spread : selectedPages))
}

/** Heard before a field, a menu, or a dialog can keep the key; only a key being recorded in
 * Settings → Keyboard is left alone. */
const anywhere = {
  preventDefault: true,
  enableOnFormTags: true,
  enableOnContentEditable: true,
  eventListenerOptions: { capture: true },
  ignoreEventWhen: ({ target }: KeyboardEvent) =>
    target instanceof Element && target.closest('[data-recording=true]') !== null,
} as const

/** Hears the blur's shortcuts, and tells the canvas, which draws the page, what's blurred. */
export function useBlur(): void {
  const blur = useKoharuStore((state) => state.blur)
  const toggleBlur = useKoharuStore((state) => state.toggleBlur)
  const toggleBlurOf = useKoharuStore((state) => state.toggleBlurOf)
  const pages = useBlurPages()
  useEffect(() => send(commands.setBlur, blur), [blur])
  // A held key repeats.
  useShortcut('blur', (_, { repeat }) => !repeat && toggleBlur(), anywhere)
  useShortcut('blurPages', (_, { repeat }) => !repeat && toggleBlurOf(pages), anywhere)
}
