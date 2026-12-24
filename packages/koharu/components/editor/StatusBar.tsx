'use client'

import { useTranslation } from 'react-i18next'

import { PageField } from '@/components/editor/PageField'
import { send, showPage, usePage, useProject } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { Slider } from '@koharu/ui/components/slider'

interface StatusBarProps {
  onZoomChange: (zoom: number) => void
}

export function StatusBar({ onZoomChange }: StatusBarProps) {
  const { t } = useTranslation()
  const page = usePage().data
  const project = useProject().data
  const pages = project?.pages ?? []
  const index = pages.findIndex(({ id }) => id === project?.page)
  const go = (to: number) => {
    const page = pages[to]
    if (page && to !== index) send(showPage, page.id)
  }
  // Selects the displayed percentage so translation-only camera changes do not re-render the bar.
  const zoom = useKoharuStore((state) => state.camera && Math.round(state.camera.zoom * 100))

  return (
    <footer className='flex h-7 shrink-0 items-center gap-3 border-t border-border/80 bg-[var(--surface-toolbar)] px-2.5 text-[10px] text-muted-foreground'>
      <div className='flex w-36 shrink-0 items-center gap-2'>
        {zoom !== null && (
          <>
            <Slider
              aria-label={t('status.zoom')}
              min={10}
              max={800}
              step={5}
              value={Math.min(800, Math.max(10, zoom))}
              className='w-24 shrink-0 [&_[data-slot=slider-thumb]]:size-2'
              onValueChange={(value) => onZoomChange(value / 100)}
            />
            <span className='w-9 shrink-0 text-right text-foreground tabular-nums'>{zoom}%</span>
          </>
        )}
      </div>
      <div className='flex min-w-0 flex-1 justify-center'>
        {index >= 0 && (
          <PageField
            shown={String(index + 1)}
            count={pages.length}
            first={index === 0}
            last={index === pages.length - 1}
            onGo={go}
            onTurn={(by) => go(index + by)}
          />
        )}
      </div>
      {page && (
        <span className='min-w-36 text-right tabular-nums'>
          {page.size.width} × {page.size.height} px
        </span>
      )}
    </footer>
  )
}
