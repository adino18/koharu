import { QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'

import { LayersPanel } from '@/components/editor/LayersPanel'
import { StoryPanel } from '@/components/editor/StoryPanel'
import { StartView } from '@/components/start/StartView'
import { pageKey, pagesKey, projectKey, queryClient, type ProjectView } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type Blur, type Layer, type Page } from '@koharu/ipc/protocol'

const base = { visible: true, locked: false, opacity: 1, blend: 'normal', attributes: {} } as const

const text = (id: string, insert: string): Layer => ({
  ...base,
  id,
  name: '',
  kind: 'text',
  content: insert ? [{ insert }] : [],
})

const page = (id: string, ...layers: Layer[]): Page => ({
  id,
  size: { width: 9, height: 9 },
  background: null,
  layers,
})

function show(children: ReactNode, blur: Blur) {
  useKoharuStore.setState({ blur })
  render(<QueryClientProvider client={queryClient}>{children}</QueryClientProvider>)
}

const blur = (blur: Blur) => act(() => useKoharuStore.setState({ blur }))

describe('blurred words', () => {
  it('follow their page in Story, whichever way it was turned', () => {
    const pages = [page('p1', text('a', 'Kaito')), page('p2', text('b', 'Rin'))]
    const project: ProjectView = {
      name: 'Book',
      page: 'p1',
      pages: pages.map(({ id, size }) => ({ id, size, background: null, texts: 1, translated: 1 })),
      history: { steps: [], current: 0 },
      meta: {},
      revisions: {},
    }
    queryClient.setQueryData(projectKey, project)
    for (const page of pages) {
      const story = page.layers.map(({ id }) => id)
      queryClient.setQueryData([...pagesKey, page.id], { page, story })
    }
    show(<StoryPanel />, { on: true, except: ['p1'] })

    expect(screen.getByDisplayValue('Kaito')).not.toHaveClass('blurred')
    expect(screen.getByDisplayValue('Rin')).toHaveClass('blurred')
    blur({ on: false, except: ['p1'] })
    expect(screen.getByDisplayValue('Kaito')).toHaveClass('blurred')
    expect(screen.getByDisplayValue('Rin')).not.toHaveClass('blurred')
  })

  it('leave a layer that only its kind names, and dots in its tooltip', async () => {
    queryClient.setQueryData(pageKey, page('p1', text('empty', ''), text('a', 'Kaito')))
    useKoharuStore.setState({ selectedLayers: ['a'] })
    show(<LayersPanel />, { on: true, except: [] })

    expect(screen.getByText('Kaito')).toHaveClass('blurred')
    expect(screen.getByText('Text 2')).not.toHaveClass('blurred')
    fireEvent.focus(screen.getByLabelText('Delete Kaito'))
    expect(await screen.findByText('Delete •••')).toBeInTheDocument()
  })
})

describe('blurred names', () => {
  it('follow the blur alone, with no sentence that gives them away', async () => {
    // jsdom lays nothing out, so the list would show no row.
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(400)
    vi.spyOn(commands, 'listProjects').mockResolvedValue(['Volume 1'])
    show(<StartView />, { on: false, except: ['p1'] })

    expect(await screen.findByText('Volume 1')).not.toHaveClass('blurred')
    blur({ on: true, except: ['p1'] })
    expect(screen.getByText('Volume 1')).toHaveClass('blurred')

    fireEvent.click(screen.getByLabelText('Delete Volume 1'))
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText(/“•••”/)).toBeInTheDocument()
    expect(dialog).not.toHaveTextContent('Volume 1')
  })
})
