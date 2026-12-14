/**
 * Shared helpers for the panel and dialog busy specs
 * (`panels/documentBusy*.test.tsx`).
 */
import { act } from '@testing-library/react'
import { expect } from 'vitest'
import { getBusyPulse, setBusy } from '../api/busyState'

export const REASON = 'Waiting for Cut list to finish'

/** A plugin command takes the document. */
export const hold = (): void =>
  act(() =>
    setBusy({ plugin: 'com.example.parts', pluginName: 'Parts Lists', label: 'Cut list', startedAt: 0, cancel: () => {} }),
  )

/** The command ends. */
export const release = (): void => act(() => setBusy(null))

/** Everything an element says about itself. */
export const reasonOf = (el: Element): string =>
  `${el.getAttribute('title') ?? ''} ${el.getAttribute('aria-label') ?? ''} ${el.getAttribute('aria-description') ?? ''}`

/** The element's own words, else those of the label around it. */
const saysWhy = (el: Element): boolean =>
  reasonOf(el).includes(REASON) || (el.closest('label')?.getAttribute('title') ?? '').includes(REASON)

/** A writing control: natively disabled (itself or through a fieldset) and
 *  giving the reason. */
export function expectOff(el: Element, what = el.outerHTML.slice(0, 120)): void {
  expect(el.matches(':disabled'), `disabled: ${what}`).toBe(true)
  expect(saysWhy(el), `gives the busy reason: ${what}`).toBe(true)
}

/** A row that selects: `aria-disabled` on `el` or an ancestor, with the
 *  reason on that element. */
export function expectBlockedRow(el: Element): void {
  const row = el.closest('[aria-disabled="true"]')
  expect(row, `aria-disabled row around ${el.outerHTML.slice(0, 120)}`).not.toBeNull()
  expect(reasonOf(row as Element)).toContain(REASON)
}

/** `attempt` is answered by at least one pulse of the busy notice. */
export function expectPulse(attempt: () => void): void {
  const before = getBusyPulse()
  attempt()
  expect(getBusyPulse(), 'the busy notice pulsed').toBeGreaterThan(before)
}

/** Lets zero-delay timers run (a batch that waits for a paint). */
export const flushTimers = (): Promise<void> =>
  act(async () => {
    await new Promise((r) => setTimeout(r, 20))
  })
