import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { NewerDataBar } from './NewerDataBar'
import { LeftoverDialog } from './LeftoverDialog'

describe('NewerDataBar', () => {
  const bar = { since: '9.9.0', readonlyOwners: 2, readonlySince: '9.9.0', approx: true }

  it('says what the save keeps, the read-only count and approximation, and dismisses', () => {
    const onDismiss = vi.fn()
    render(<NewerDataBar bar={bar} onDismiss={onDismiss} />)
    expect(screen.getByTestId('newer-data-bar').textContent).toContain('features from a newer Hew (9.9)')
    expect(screen.getByTestId('newer-data-readonly').textContent).toBe('2 items need Hew 9.9 to edit')
    expect(screen.getByTestId('newer-data-approx').textContent).toBe('Some are shown approximately.')
    fireEvent.click(screen.getByTestId('newer-data-dismiss'))
    expect(onDismiss).toHaveBeenCalledTimes(1)
  })

  it('omits the lines that do not apply, and Escape dismisses', () => {
    const onDismiss = vi.fn()
    render(<NewerDataBar bar={{ since: null, readonlyOwners: 0, readonlySince: null, approx: false }} onDismiss={onDismiss} />)
    expect(screen.queryByTestId('newer-data-readonly')).toBeNull()
    expect(screen.queryByTestId('newer-data-approx')).toBeNull()
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onDismiss).toHaveBeenCalledTimes(1)
  })
})

describe('LeftoverDialog', () => {
  const leftovers = [
    { feature: 'future-a', labelKey: 'k', ownerSid: '7' },
    { feature: 'future-a', labelKey: 'k', ownerSid: null },
  ]

  it('lists the features with counts; Keep is the default and Escape', () => {
    const onKeep = vi.fn()
    const onCleanUp = vi.fn()
    render(<LeftoverDialog leftovers={leftovers} onKeep={onKeep} onCleanUp={onCleanUp} />)
    expect(screen.getByRole('dialog').getAttribute('aria-label')).toBe('Leftover data from a newer Hew')
    expect(screen.getByText('2 items in this file no longer match the model:')).toBeTruthy()
    expect(screen.getByText('future-a: 2 items')).toBeTruthy()
    expect(document.activeElement).toBe(screen.getByTestId('leftover-keep'))
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onKeep).toHaveBeenCalledTimes(1)
    expect(onCleanUp).not.toHaveBeenCalled()
  })

  it('Clean up asks the app to remove them', () => {
    const onCleanUp = vi.fn()
    render(<LeftoverDialog leftovers={leftovers} onKeep={vi.fn()} onCleanUp={onCleanUp} />)
    fireEvent.click(screen.getByTestId('leftover-clean-up'))
    expect(onCleanUp).toHaveBeenCalledTimes(1)
  })
})
