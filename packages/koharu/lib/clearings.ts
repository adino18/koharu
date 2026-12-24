'use client'

import { commands, type ClearingId, type PageId, type RunId } from '@koharu/ipc/protocol'
import { toast } from '@koharu/ui/components/toast'

import i18n from './i18n'
import { projectKey, queryClient, send, type ProjectView } from './queries'

/** The open project's clearings of repeated content, read only while something lists them. */
export const clearingsKey = ['clearings'] as const

/** The numbers of `pages` in the open project, runs of them joined, such as `1–3, 7`. */
function pageNumbers(pages: PageId[]): string {
  const all = queryClient.getQueryData<ProjectView | null>(projectKey)?.pages ?? []
  const runs: { first: number; last: number }[] = []
  all.forEach(({ id }, index) => {
    if (!pages.includes(id)) return
    const run = runs.at(-1)
    if (run?.last === index) run.last = index + 1
    else runs.push({ first: index + 1, last: index + 1 })
  })
  return runs.map(({ first, last }) => (first === last ? first : `${first}–${last}`)).join(', ')
}

/** `pages`, how many and which. */
export const describePages = (pages: PageId[]) =>
  i18n.t('clearings.pages', { total: pages.length, pages: pageNumbers(pages) })

/** Restores `clearing` on all its pages, and tells which a locked layer left as they were. */
async function restoreAll(clearing: ClearingId): Promise<void> {
  const left = await commands.restoreClearing(clearing, null)
  if (left.length === 0) return
  toast.add({ type: 'info', title: i18n.t('clearings.locked'), description: describePages(left) })
}

/** Offers to restore what `run` cleared, once it ended or was stopped, if it's a clearing that
 * cleared any page. */
export async function offerRestore(run: RunId): Promise<void> {
  const made = (await commands.listClearings()).find((clearing) => clearing.run === run)
  if (!made) return
  const id = toast.add({
    type: 'success',
    title: i18n.t('clearings.cleared'),
    description: describePages(made.pages),
    timeout: 15_000,
    actionProps: {
      children: i18n.t('clearings.restore'),
      onClick: () => {
        toast.close(id)
        send(restoreAll, made.id)
      },
    },
  })
}
