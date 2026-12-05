/**
 * The Changes list's generic badge prop:
 * `originBadge?(connection) => { text, title } | null`. What it answers
 * replaces the "API" badge of that entry; null, or no prop, keeps it.
 */

import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ChangesPanel } from './ChangesPanel'
import type { Scene } from '../wasm/loader'

const scene = (undo: unknown[], redo: unknown[] = []) =>
  ({ history_entries_json: () => JSON.stringify({ undo, redo, savedDepth: null }) }) as unknown as Scene
const entry = (label: string, origin: 'user' | { connection: string }) => ({ label, origin, bookkeeping: false })
const REASONS = new Set<string>()

describe('ChangesPanel originBadge', () => {
  it('draws what it answers, for done and undone entries alike', () => {
    const originBadge = vi.fn((c: string) => (c === 'tag:one' ? { text: 'Given text', title: 'Given title' } : null))
    render(
      <ChangesPanel
        scene={scene([entry('First', { connection: 'tag:one' }), entry('Second', { connection: 'live:7' })], [entry('Third', { connection: 'tag:one' })])}
        docRev={0}
        reasons={REASONS}
        originBadge={originBadge}
      />,
    )
    const given = screen.getAllByText('Given text')
    expect(given).toHaveLength(2)
    for (const g of given) expect(g).toHaveAttribute('title', 'Given title')
    // The one it declines keeps the ordinary badge.
    const api = screen.getByText('API')
    expect(api).toHaveAttribute('title', 'API connection: live:7')
    expect(originBadge).toHaveBeenCalledWith('tag:one')
  })

  it('is not asked about the person’s own entries', () => {
    const originBadge = vi.fn(() => ({ text: 'x', title: 'y' }))
    render(<ChangesPanel scene={scene([entry('Mine', 'user')])} docRev={0} reasons={REASONS} originBadge={originBadge} />)
    expect(originBadge).not.toHaveBeenCalled()
    expect(screen.queryByText('x')).toBeNull()
  })

  it('shows hostile text as text', () => {
    const text = '<img src=x onerror=alert(1)>'
    const { container } = render(
      <ChangesPanel scene={scene([entry('E', { connection: 'c' })])} docRev={0} reasons={REASONS} originBadge={() => ({ text, title: text })} />,
    )
    expect(screen.getByText(text)).toBeInTheDocument()
    expect(container.querySelector('img')).toBeNull()
  })
})
