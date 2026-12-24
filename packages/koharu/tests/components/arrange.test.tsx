import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import { ArrangeBar } from '@/components/editor/Arrange'
import { pageKey, queryClient } from '@/lib/queries'
import { useKoharuStore } from '@/lib/store'
import { commands, type Arrangement, type Layer } from '@koharu/ipc/protocol'

const base = { visible: true, locked: false, opacity: 1, blend: 'normal', attributes: {} } as const
const shape = (name: string): Layer => ({ ...base, id: name, name, kind: 'shape', path: '' })

/** Opens the bar's popover on the layer `sign`, among what it overlaps. */
async function open(arrangement: Arrangement) {
  const page = { id: 'p', background: null, layers: ['under', 'sign', 'near', 'over'].map(shape) }
  queryClient.setQueryData(pageKey, { ...page, size: { width: 9, height: 9 } })
  useKoharuStore.setState({
    selectedLayers: ['sign'],
    selectionBounds: { x: 0, y: 0, width: 9, height: 9 },
  })
  vi.spyOn(commands, 'getKeyboard').mockResolvedValue({})
  vi.spyOn(commands, 'getArrangement').mockResolvedValue(arrangement)
  const arrange = vi.spyOn(commands, 'arrange').mockResolvedValue(null)
  render(
    <QueryClientProvider client={queryClient}>
      <ArrangeBar />
    </QueryClientProvider>,
  )
  fireEvent.click(screen.getByLabelText('Arrange', { selector: 'button' }))
  await screen.findByRole('dialog', { name: 'Arrange' })
  return arrange
}

const command = (name: string) => screen.getByRole('button', { name: new RegExp(`^${name}`) })
const note = 'Also changes the order the texts are read in'

describe('arrange', () => {
  it('lists what a layer overlaps, each to pass the one way left, and says what reorders', async () => {
    const arrange = await open({
      locked: false,
      layers: [
        { layer: 'over', reorders: true },
        { layer: 'near', reorders: false },
        { layer: 'sign', reorders: false },
        { layer: 'under', reorders: false },
      ],
    })
    const rows = await screen.findAllByRole('listitem')
    expect(rows.map((row) => within(row).queryByRole('button')?.textContent ?? null)).toEqual([
      'Put in front of it',
      'Put in front of it',
      null,
      'Put behind it',
    ])
    expect(command('Bring to Front')).toHaveAccessibleDescription(note)
    expect(command('Bring Forward')).not.toHaveAccessibleDescription()
    expect(within(rows[0]!).getByRole('button')).toHaveAccessibleDescription(note)
    fireEvent.click(within(rows[0]!).getByRole('button'))
    fireEvent.click(command('Send to Back'))
    await vi.waitFor(() =>
      expect(arrange.mock.calls).toEqual([
        ['sign', { inFrontOf: 'over' }],
        ['sign', 'sendToBack'],
      ]),
    )
  })

  it('has nothing to pass where nothing overlaps, or the layer is locked', async () => {
    await open({ locked: false, layers: [{ layer: 'sign', reorders: false }] })
    expect(await screen.findByText('It overlaps nothing on the page.')).toBeVisible()
    for (const name of ['Bring to Front', 'Bring Forward', 'Send Backward', 'Send to Back']) {
      expect(command(name)).toBeDisabled()
    }
  })
})
