import type { Virtualizer } from '@tanstack/react-virtual'
import { useEffect, useEffectEvent, useMemo } from 'react'

import { useProject, useStagesLeft } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import type { PageId, PageSummary, Stage } from '@koharu/ipc/protocol'

/** What the page list filters by, in the pipeline's order: what's left to do on a page, its
 * translation apart by whether any of the page is translated, or that nothing is. */
export const pageStates = [
  'unprocessed',
  'unread',
  'uncleaned',
  'untranslated',
  'partlyTranslated',
  'done',
] as const
export type PageState = (typeof pageStates)[number]

/** A page as the page list and the filmstrip show it: `index` is its place in the project,
 * whichever pages the filter lists. */
export interface ListedPage {
  page: PageSummary
  index: number
}

/** The states `page` is in with the stages `left` on it; none before those are read, as for a page
 * just added. */
export function statesOf(page: PageSummary, left: Stage[] | undefined): PageState[] {
  if (left?.length === 0) return ['done']
  const states = {
    detect: 'unprocessed',
    recognize: 'unread',
    inpaint: 'uncleaned',
    translate: page.translated > 0 ? 'partlyTranslated' : 'untranslated',
  } as const
  return left?.map((stage) => states[stage]) ?? []
}

/** The project's pages in any of the filter's states, or every page while it has none. */
export function useListedPages(): { listed: ListedPage[]; filtered: boolean } {
  const pages = useProject().data?.pages
  const filter = useKoharuStore((state) => state.pageFilter)
  const left = useStagesLeft(filter.length > 0).data
  return useMemo(() => {
    const listed = pages?.map((page, index) => ({ page, index })) ?? []
    if (filter.length === 0 || !left) return { listed, filtered: false }
    const matches = ({ page }: ListedPage) =>
      statesOf(page, left[page.id]).some((state) => filter.includes(state))
    return { listed: listed.filter(matches), filtered: true }
  }, [pages, filter, left])
}

/** Scrolls `list` to the page `shown`, at `position` in it, when another page is shown or the
 * filter changes, but not as pages leave the list around it during a run. */
export function useShownInView(
  list: Virtualizer<HTMLDivElement, Element>,
  shown: PageId | null,
  position: number,
) {
  const filter = useKoharuStore((state) => state.pageFilter)
  const scroll = useEffectEvent(() => list.scrollToIndex(position))
  const listed = position >= 0
  useEffect(() => {
    if (listed) scroll()
  }, [shown, filter, listed])
}
