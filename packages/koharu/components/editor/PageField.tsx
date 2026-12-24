'use client'

import { ChevronLeft, ChevronRight } from 'lucide-react'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useShortcut } from '@/lib/shortcuts'
import { Button } from '@koharu/ui/components/button'
import { Input } from '@koharu/ui/components/input'

/** The page shown among `count`, as Acrobat's page box, between buttons that turn to the ones
 * beside it: a number typed there and Enter goes to that page, or the nearest there is, and Escape
 * or leaving the field drops it. */
export function PageField({
  shown,
  count,
  first,
  last,
  rtl = false,
  onGo,
  onTurn,
}: {
  /** The number of the page shown, or a spread's, such as 4–5. */
  shown: string
  count: number
  /** Whether nothing comes before what's shown, and after it. */
  first: boolean
  last: boolean
  /** Whether pages turn right to left, so the next one's button is on the left. */
  rtl?: boolean
  /** Goes to the page at an index. */
  onGo: (index: number) => void
  onTurn: (by: 1 | -1) => void
}) {
  const { t } = useTranslation()
  const input = useRef<HTMLInputElement>(null)
  const [typed, setTyped] = useState<string | null>(null)
  // From another field too, as Find's.
  useShortcut('goToPage', () => input.current?.focus(), {
    preventDefault: true,
    enableOnFormTags: true,
  })

  const button = (by: 1 | -1, Icon: typeof ChevronLeft) => (
    <Button
      type='button'
      variant='ghost'
      size='icon-xs'
      className='size-5 rounded-md text-muted-foreground hover:text-foreground'
      aria-label={by > 0 ? t('reader.next') : t('reader.previous')}
      disabled={by > 0 ? last : first}
      onClick={() => onTurn(by)}
    >
      <Icon className='size-3' />
    </Button>
  )

  return (
    <div className='flex shrink-0 items-center gap-0.5 tabular-nums'>
      {button(rtl ? 1 : -1, ChevronLeft)}
      <Input
        ref={input}
        aria-label={t('status.goToPage')}
        inputMode='numeric'
        value={typed ?? shown}
        className='h-5 rounded-md px-1 py-0 text-center text-[10px] text-foreground'
        style={{ width: `calc(${Math.max(shown.length, String(count).length)}ch + 14px)` }}
        onFocus={(event) => event.currentTarget.select()}
        onChange={(event) => setTyped(event.target.value)}
        onBlur={() => setTyped(null)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return
          if (event.key === 'Enter') {
            // An input method may type full-width digits.
            const number = Number.parseInt((typed ?? '').normalize('NFKC'), 10)
            if (!Number.isNaN(number)) onGo(Math.min(Math.max(number, 1), count) - 1)
          } else if (event.key !== 'Escape') return
          event.currentTarget.blur()
        }}
      />
      <span className='px-0.5'>/ {count}</span>
      {button(rtl ? -1 : 1, ChevronRight)}
    </div>
  )
}
