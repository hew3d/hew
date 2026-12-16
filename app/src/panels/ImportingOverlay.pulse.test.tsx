import { act, render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { pulseBusy } from '../api/busyState'
import { ImportingOverlay } from './ImportingOverlay'

/**
 * A command held while a file is being opened is answered on the open's own
 * overlay: the card plays the same
 * emphasis a held plugin command's notice plays, with no new text.
 */
describe('ImportingOverlay answers a held command', () => {
  it('pulses its card each time a blocked attempt is made', () => {
    render(<ImportingOverlay fileName="big.skp" opening />)
    const card = screen.getByRole('status')
    expect(card).toHaveAttribute('data-pulse', '0')
    act(() => pulseBusy())
    expect(card).toHaveAttribute('data-pulse', '1')
    expect(card.className).toMatch(/open-overlay-pulse-a/)
    act(() => pulseBusy())
    expect(card).toHaveAttribute('data-pulse', '2')
    expect(card.className).toMatch(/open-overlay-pulse-b/)
  })

  it('does not count pulses from before it appeared', () => {
    act(() => pulseBusy())
    render(<ImportingOverlay fileName="big.skp" opening />)
    expect(screen.getByRole('status')).toHaveAttribute('data-pulse', '0')
  })
})
