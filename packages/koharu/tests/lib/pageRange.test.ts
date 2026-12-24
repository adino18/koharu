import { expect, it } from 'vitest'

import { pagesNamed } from '@/lib/pageRange'

it('takes pages as a print dialog does', () => {
  const pages = (typed: string) => pagesNamed(typed, 80)?.map((index) => index + 1)
  expect(pages('1-3, 60, 78-')).toEqual([1, 2, 3, 60, 78, 79, 80])
  expect(pages(' 5 , 2 - 3,3,5 ')).toEqual([2, 3, 5])
  expect(pages('２−４、７')).toEqual([2, 3, 4, 7])
  expect(pages('79-200')).toEqual([79, 80])
  expect(pages('70, 900')).toEqual([70])
})

it('names none rather than guessing', () => {
  for (const typed of ['', ' ', 'all', '1-2-3', '3 to 5', '1.5', '0', '81', '900-']) {
    expect(pagesNamed(typed, 80), typed).toBeNull()
  }
})
