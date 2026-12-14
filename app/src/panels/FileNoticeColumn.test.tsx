import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { FileNoticeColumn } from './FileNoticeColumn'
import { NewerDataBar } from './NewerDataBar'
import { OpenNoticeBar } from './OpenNoticeBar'
import { SkpLossNotice } from './SkpLossNotice'

// jsdom has no layout, so overlap is checked through what decides it: one
// fixed, bottom-anchored flex column holds every card, and no card positions
// itself (a card with its own fixed bottom offset is what overlapped).
describe('FileNoticeColumn', () => {
  const cards = () => (
    <FileNoticeColumn>
      <SkpLossNotice
        notice={{ simplified: ['curves'], writerNotes: [], offerHewCopy: true }}
        onSaveHewCopy={vi.fn()}
        onDismiss={vi.fn()}
      />
      <NewerDataBar bar={{ since: '9.9.0', readonlyOwners: 0, readonlySince: null, approx: false }} onDismiss={vi.fn()} />
      <OpenNoticeBar notes={{ groupsUntangled: 1, itemsInTwoGroups: 2 }} onDismiss={vi.fn()} />
    </FileNoticeColumn>
  )

  it('holds all three cards, in order, in one fixed bottom-anchored column', () => {
    render(cards())
    const column = screen.getByTestId('file-notice-column')
    expect(column.style.position).toBe('fixed')
    expect(column.style.bottom).not.toBe('')
    expect(column.style.display).toBe('flex')
    expect(column.style.flexDirection).toBe('column')
    expect(column.style.gap).not.toBe('')
    const ids = Array.from(column.children).map((c) => (c as HTMLElement).dataset.testid)
    expect(ids).toEqual(['skp-loss-notice', 'newer-data-bar', 'open-notice-bar'])
  })

  it('no card places itself: no fixed position, no bottom offset, no transform', () => {
    render(cards())
    for (const id of ['skp-loss-notice', 'newer-data-bar', 'open-notice-bar']) {
      const card = screen.getByTestId(id)
      expect(card.style.position, id).toBe('')
      expect(card.style.bottom, id).toBe('')
      expect(card.style.transform, id).toBe('')
      // The column ignores the pointer; each card takes it back.
      expect(card.style.pointerEvents, id).toBe('auto')
    }
    expect(screen.getByTestId('file-notice-column').style.pointerEvents).toBe('none')
  })

  it('leaves room for the shadows it would otherwise clip', () => {
    render(cards())
    expect(screen.getByTestId('file-notice-column').style.padding).not.toBe('')
  })
})
