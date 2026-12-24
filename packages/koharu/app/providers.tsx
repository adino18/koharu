'use client'

import { QueryClientProvider } from '@tanstack/react-query'
import { useEffect, useRef, type ReactNode } from 'react'
import { I18nextProvider } from 'react-i18next'

import { StartupView } from '@/components/app/StartupView'
import { Updater } from '@/components/app/Updater'
import ClientOnly from '@/components/ClientOnly'
import { hear } from '@/lib/events'
import i18n from '@/lib/i18n'
import { queryClient, useProject } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { Toaster, useToastManager } from '@koharu/ui/components/toast'
import { TooltipProvider } from '@koharu/ui/components/tooltip'

export function Providers({ children }: { children: ReactNode }) {
  const runtime = useRef({ active: false, bound: false })

  useEffect(() => {
    const lifecycle = runtime.current
    lifecycle.active = true
    if (!lifecycle.bound) {
      lifecycle.bound = true
      void hear(() => lifecycle.active).catch(() => undefined)
    }

    return () => {
      lifecycle.active = false
    }
  }, [])

  useEffect(() => {
    const setLanguage = (language: string) => {
      document.documentElement.lang = language
    }
    setLanguage(i18n.language)
    i18n.on('languageChanged', setLanguage)
    return () => i18n.off('languageChanged', setLanguage)
  }, [])

  return (
    <QueryClientProvider client={queryClient}>
      <I18nextProvider i18n={i18n}>
        <TooltipProvider delay={0}>
          <ClientOnly>
            <StartupBoundary>{children}</StartupBoundary>
            <Toaster>
              <HeldToasts />
            </Toaster>
          </ClientOnly>
        </TooltipProvider>
      </I18nextProvider>
    </QueryClientProvider>
  )
}

/** Shows the starting screen until the open project is read, which waits for the desktop to be
 * heard, so no change is missed in between. */
function StartupBoundary({ children }: { children: ReactNode }) {
  const initialized = useKoharuStore((state) => state.initialized)
  const project = useProject(initialized).data
  if (!initialized || project === undefined) return <StartupView />

  return (
    <>
      {children}
      <Updater />
    </>
  )
}

/** Keeps the toasts from timing out while the cover hides them, those that come meanwhile too, and
 * gives each its whole time once it can be read. */
function HeldToasts() {
  const hidden = useKoharuStore((state) => state.hidden)
  const { toasts, update } = useToastManager()
  useEffect(() => {
    for (const { id, timeout } of toasts) {
      if (hidden !== (timeout === 0)) update(id, { timeout: hidden ? 0 : undefined })
    }
  }, [hidden, toasts, update])
  return null
}

export default Providers
