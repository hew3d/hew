import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { pulseBusy, setBusy, type BusyState } from '../api/busyState'
import { BusyNotice } from './BusyNotice'

const CSS = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), '../index.css'), 'utf8')

const busyState = (over: Partial<BusyState> = {}): BusyState => ({
  plugin: 'com.example.parts',
  pluginName: null,
  label: null,
  startedAt: performance.now(),
  cancel: () => {},
  ...over,
})

const hold = (over: Partial<BusyState> = {}): void => act(() => setBusy(busyState(over)))
const notice = (): HTMLElement => screen.getByTestId('busy-notice')

describe('BusyNotice pulse under reduced motion (D19)', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    act(() => setBusy(null))
    vi.useRealTimers()
  })

  it('shows a visible change on every pulse, not only the first', () => {
    render(<BusyNotice />)
    hold({ label: 'Cut list' })
    // Reduced motion removes the animation, so the only per-pulse feedback
    // is the class the strip carries: it must change on each pulse.
    const seen: string[] = []
    for (let i = 0; i < 4; i++) {
      act(() => pulseBusy())
      seen.push(notice().className)
    }
    for (let i = 1; i < seen.length; i++) {
      expect(seen[i], `pulse ${i + 1} looks the same as pulse ${i}`).not.toBe(seen[i - 1])
    }
  })

  it('gives each pulse variant its own rule inside the reduced-motion block', () => {
    // index.css has several reduced-motion blocks: select the one that
    // carries the busy notice rules, not the first one in the file.
    const bodies = [...CSS.matchAll(/@media \(prefers-reduced-motion: reduce\)\s*\{([\s\S]*?)\n\}/g)].map((m) => m[1])
    const body = bodies.find((b) => b.includes('busy-notice'))
    expect(body, 'index.css has no reduced-motion block for busy-notice').toBeDefined()
    const block = body as string
    // Both variants must still be selected there: with one shared selector
    // the second pulse looks like the first.
    expect(block).toContain('.busy-notice-pulse-a')
    expect(block).toContain('.busy-notice-pulse-b')
    // And the two variants must get different rules.
    // A variant may also appear in the shared selector list (which sets no
    // box-shadow), so take the rule of its own that declares one.
    const shadowOf = (name: string): string | undefined => {
      for (const m of block.matchAll(new RegExp(`\\.${name}\\s*\\{([^}]*)\\}`, 'g'))) {
        const shadow = /box-shadow:\s*([^;]+);/.exec(m[1])
        if (shadow) return shadow[1].trim()
      }
      return undefined
    }
    const shadowA = shadowOf('busy-notice-pulse-a')
    const shadowB = shadowOf('busy-notice-pulse-b')
    expect(shadowA, 'pulse-a has no box-shadow rule').toBeDefined()
    expect(shadowB, 'pulse-b has no box-shadow rule').toBeDefined()
    expect(shadowA).not.toBe(shadowB)
  })
})
