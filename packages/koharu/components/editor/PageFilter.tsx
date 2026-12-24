'use client'

import { ListFilter } from 'lucide-react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { pageStates, statesOf, type ListedPage } from '@/lib/pages'
import { useProject, useStagesLeft } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { Button } from '@koharu/ui/components/button'
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@koharu/ui/components/dropdown-menu'
import { cn } from '@koharu/ui/lib/utils'

/** The filter the page list and the filmstrip share: the states to list pages in, each with how
 * many are in it, and an item that selects the pages `listed`, to run what's left on them. */
export function PageFilter({ listed }: { listed: ListedPage[] }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const pages = useProject().data?.pages ?? []
  const filter = useKoharuStore((state) => state.pageFilter)
  const setPageFilter = useKoharuStore((state) => state.setPageFilter)
  const selectPages = useKoharuStore((state) => state.selectPages)
  const left = useStagesLeft(open).data
  const states = pages.flatMap((page) => statesOf(page, left?.[page.id]))

  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger
        render={
          <Button
            type='button'
            variant='ghost'
            size='icon-xs'
            aria-label={t('navigator.filter.label')}
            className={cn(
              'size-5 shrink-0 text-muted-foreground',
              filter.length > 0 && 'bg-primary/15 text-primary hover:bg-primary/25',
            )}
          />
        }
      >
        <ListFilter />
      </DropdownMenuTrigger>
      <DropdownMenuContent align='start' className='w-auto min-w-44'>
        {pageStates.map((state) => (
          <DropdownMenuCheckboxItem
            key={state}
            disabled={!left}
            checked={filter.includes(state)}
            onCheckedChange={(checked) =>
              setPageFilter(
                checked ? [...filter, state] : filter.filter((other) => other !== state),
              )
            }
          >
            {t(`navigator.state.${state}`)}
            <span className='ml-auto pl-3 text-muted-foreground tabular-nums'>
              {left && states.filter((other) => other === state).length}
            </span>
          </DropdownMenuCheckboxItem>
        ))}
        <DropdownMenuSeparator />
        <DropdownMenuItem disabled={filter.length === 0} onClick={() => setPageFilter([])}>
          {t('navigator.filter.clear')}
        </DropdownMenuItem>
        <DropdownMenuItem
          disabled={listed.length === 0}
          onClick={() => selectPages(listed.map(({ page }) => page.id))}
        >
          {t('navigator.filter.selectListed')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** What shows in place of the pages when the filter lists none. */
export function NoPagesListed({ className }: { className?: string }) {
  const { t } = useTranslation()
  const setPageFilter = useKoharuStore((state) => state.setPageFilter)
  return (
    <div className={cn('flex items-center justify-center gap-2 px-4 text-center', className)}>
      <p className='text-[11px] text-muted-foreground'>{t('navigator.filter.none')}</p>
      <Button
        type='button'
        size='sm'
        variant='outline'
        className='rounded-lg text-[10px]'
        onClick={() => setPageFilter([])}
      >
        {t('navigator.filter.clear')}
      </Button>
    </div>
  )
}
