import { parse } from 'multi-integer-range'

/** The indexes of the pages `typed` names among `count`, in order, as a print dialog takes them:
 * numbers from 1, spans, and open ends, such as `1-50, 60, 72-`. None when it isn't that, or names
 * no page there is. */
export function pagesNamed(typed: string, count: number): number[] | null {
  // An input method may type full-width digits, commas, and dashes.
  const plain = typed
    .normalize('NFKC')
    .replaceAll('、', ',')
    .replace(/[\p{Pd}−~]/gu, '-')
  try {
    const pages = parse(plain, { parseUnbounded: true }).flatMap(([first, last]) => {
      const from = Math.max(first, 1)
      return Array.from(
        { length: Math.max(Math.min(last, count) - from + 1, 0) },
        (_, at) => from + at - 1,
      )
    })
    return pages.length > 0 ? pages : null
  } catch {
    return null
  }
}
