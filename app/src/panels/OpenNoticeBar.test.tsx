/**
 * OpenNoticeBar (S14): the notice after Open about what Hew changed while
 * opening the file. Same card as NewerDataBar: a persistent, dismissible,
 * non-modal `role="status"` bar that stays until dismissed (a toast would
 * vanish before it can be read). Contract this oracle pins:
 *   <OpenNoticeBar notes={{ groupsUntangled, itemsInTwoGroups }} onDismiss />
 *   test ids: open-notice-bar, open-notice-untangled, open-notice-two-groups,
 *   open-notice-dismiss. A count of zero renders nothing at all.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { OpenNoticeBar } from './OpenNoticeBar'

const UNTANGLE_ONE = '1 group was nested inside itself, so Hew moved it to the top level. Nothing was deleted.'
const UNTANGLE_MANY = '3 groups were nested inside themselves, so Hew moved them to the top level. Nothing was deleted.'
const TWO_ONE = '1 item was listed more than once in the file’s groups, so Hew kept it in one place. Nothing was deleted.'
const TWO_MANY = '4 items were listed more than once in the file’s groups, so Hew kept each in one place. Nothing was deleted.'

afterEach(() => {
  vi.useRealTimers()
})

describe('OpenNoticeBar', () => {
  it('renders nothing for zeros', () => {
    const { container } = render(<OpenNoticeBar notes={{ groupsUntangled: 0, itemsInTwoGroups: 0 }} onDismiss={vi.fn()} />)
    expect(container.innerHTML).toBe('')
    expect(screen.queryByTestId('open-notice-bar')).toBeNull()
  })

  it('says the untangle sentence in its one and other forms, and not the other sentence', () => {
    const { rerender } = render(<OpenNoticeBar notes={{ groupsUntangled: 1, itemsInTwoGroups: 0 }} onDismiss={vi.fn()} />)
    expect(screen.getByTestId('open-notice-untangled').textContent).toBe(UNTANGLE_ONE)
    expect(screen.queryByTestId('open-notice-two-groups')).toBeNull()
    rerender(<OpenNoticeBar notes={{ groupsUntangled: 3, itemsInTwoGroups: 0 }} onDismiss={vi.fn()} />)
    expect(screen.getByTestId('open-notice-untangled').textContent).toBe(UNTANGLE_MANY)
  })

  it('says the two-groups sentence in its one and other forms, and not the other sentence', () => {
    const { rerender } = render(<OpenNoticeBar notes={{ groupsUntangled: 0, itemsInTwoGroups: 1 }} onDismiss={vi.fn()} />)
    expect(screen.getByTestId('open-notice-two-groups').textContent).toBe(TWO_ONE)
    expect(screen.queryByTestId('open-notice-untangled')).toBeNull()
    rerender(<OpenNoticeBar notes={{ groupsUntangled: 0, itemsInTwoGroups: 4 }} onDismiss={vi.fn()} />)
    expect(screen.getByTestId('open-notice-two-groups').textContent).toBe(TWO_MANY)
  })

  it('shows both sentences, untangle first', () => {
    render(<OpenNoticeBar notes={{ groupsUntangled: 3, itemsInTwoGroups: 4 }} onDismiss={vi.fn()} />)
    const bar = screen.getByTestId('open-notice-bar')
    const text = bar.textContent ?? ''
    expect(text).toContain(UNTANGLE_MANY)
    expect(text).toContain(TWO_MANY)
    expect(text.indexOf(UNTANGLE_MANY)).toBeLessThan(text.indexOf(TWO_MANY))
  })

  it('is a status region with a name, never a modal dialog', () => {
    render(<OpenNoticeBar notes={{ groupsUntangled: 1, itemsInTwoGroups: 0 }} onDismiss={vi.fn()} />)
    const bar = screen.getByRole('status')
    expect(bar.getAttribute('aria-label')).toBe('File notice')
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('stays until dismissed: no timer removes it', () => {
    vi.useFakeTimers()
    const onDismiss = vi.fn()
    render(<OpenNoticeBar notes={{ groupsUntangled: 1, itemsInTwoGroups: 1 }} onDismiss={onDismiss} />)
    act(() => {
      vi.advanceTimersByTime(10 * 60 * 1000)
    })
    expect(screen.getByTestId('open-notice-bar')).toBeTruthy()
    expect(onDismiss).not.toHaveBeenCalled()
  })

  it('the button and Escape dismiss', () => {
    const onDismiss = vi.fn()
    render(<OpenNoticeBar notes={{ groupsUntangled: 1, itemsInTwoGroups: 0 }} onDismiss={onDismiss} />)
    fireEvent.click(screen.getByTestId('open-notice-dismiss'))
    expect(onDismiss).toHaveBeenCalledTimes(1)
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onDismiss).toHaveBeenCalledTimes(2)
  })
})
