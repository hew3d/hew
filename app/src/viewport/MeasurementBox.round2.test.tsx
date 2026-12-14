/** Review round 2, D16: the blocked reason line is announced politely. */
import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { MeasurementBox } from './MeasurementBox'

const BLOCKED = { code: 'RetypeEnded' as const, reason: 'Push/Pull already finished. Click to start again.' }

describe.each(['editor', 'shop'] as const)('MeasurementBox reason line, %s (review D16)', (variant) => {
  it('has role="status" and holds the reason', () => {
    render(<MeasurementBox toolName="Push/Pull" value="50" variant={variant} blocked={BLOCKED} />)
    const status = screen.getByRole('status')
    expect(status.textContent).toContain(BLOCKED.reason)
  })

  it('shows no status element without a blocked reason', () => {
    render(<MeasurementBox toolName="Push/Pull" value="50" variant={variant} />)
    expect(screen.queryByRole('status')).toBeNull()
  })
})
