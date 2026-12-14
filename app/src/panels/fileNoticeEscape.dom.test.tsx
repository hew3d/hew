/**
 * One Escape clears every file-notice bar (S14: "Escape clears all bars").
 *
 * The real FileNoticeColumn, NewerDataBar and OpenNoticeBar, mounted the way
 * App mounts them: a parent that owns the state and passes a NEW inline
 * onDismiss closure on every render. Escape is a real keyboard event
 * (user-event), not a call into a handler. App-level twin:
 * App.fileNoticeEscape.test.tsx.
 */

import { useState } from 'react'
import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { flushSync } from 'react-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { FileNoticeColumn } from './FileNoticeColumn'
import { NewerDataBar } from './NewerDataBar'
import { OpenNoticeBar } from './OpenNoticeBar'
import type { NewerBar } from '../newer/newerData'
import type { LoadNotes } from '../newer/loadNotes'

const NEWER: NewerBar = { since: '9.8.0', readonlyOwners: 0, readonlySince: null, approx: false }
const NONE: LoadNotes = { groupsUntangled: 0, itemsInTwoGroups: 0 }
const CYCLE: LoadNotes = { groupsUntangled: 1, itemsInTwoGroups: 0 }
const BOTH_NOTES: LoadNotes = { groupsUntangled: 1, itemsInTwoGroups: 2 }

interface Api {
  setNewer: (b: NewerBar | null) => void
  setNotes: (n: LoadNotes) => void
  bump: () => void
}

function Host({ newer, notes, openFirst = false, api }: { newer: NewerBar | null; notes: LoadNotes; openFirst?: boolean; api: Api }) {
  const [newerBar, setNewerBar] = useState<NewerBar | null>(newer)
  const [openNotes, setOpenNotes] = useState<LoadNotes>(notes)
  const [, setTick] = useState(0)
  api.setNewer = setNewerBar
  api.setNotes = setOpenNotes
  api.bump = () => setTick((n) => n + 1)
  // Inline closures, as App.tsx passes them.
  const newerEl = newerBar !== null && <NewerDataBar bar={newerBar} onDismiss={() => setNewerBar(null)} />
  const openEl = <OpenNoticeBar notes={openNotes} onDismiss={() => setOpenNotes(NONE)} />
  return (
    <FileNoticeColumn>
      {openFirst ? openEl : newerEl}
      {openFirst ? newerEl : openEl}
    </FileNoticeColumn>
  )
}

const mount = (newer: NewerBar | null, notes: LoadNotes, openFirst = false) => {
  const api = {} as Api
  render(<Host newer={newer} notes={notes} openFirst={openFirst} api={api} />)
  return api
}
const newerUp = () => screen.queryByTestId('newer-data-bar') !== null
const openUp = () => screen.queryByTestId('open-notice-bar') !== null
const escape = () => userEvent.keyboard('{Escape}')

// A stand-in for the tool/selection Escape handlers further down the page.
const sentinels: (() => void)[] = []
function sentinel() {
  const seen: { defaultPrevented: boolean }[] = []
  const fn = (e: KeyboardEvent) => {
    if (e.key === 'Escape') seen.push({ defaultPrevented: e.defaultPrevented })
  }
  window.addEventListener('keydown', fn)
  sentinels.push(() => window.removeEventListener('keydown', fn))
  return seen
}
afterEach(() => {
  while (sentinels.length) sentinels.pop()!()
})

describe('Escape clears all file-notice bars at once', () => {
  it('open notice alone: one Escape clears it', async () => {
    mount(null, CYCLE)
    expect(openUp()).toBe(true)
    await escape()
    expect(openUp()).toBe(false)
  })

  it('newer-data bar alone: one Escape clears it', async () => {
    mount(NEWER, NONE)
    expect(newerUp()).toBe(true)
    await escape()
    expect(newerUp()).toBe(false)
  })

  it('both bars: ONE Escape clears both (open notice and newer-data bar)', async () => {
    mount(NEWER, CYCLE)
    expect(newerUp() && openUp()).toBe(true)
    await escape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('cycle + double-membership lines in the open notice, plus the newer bar: one Escape clears everything', async () => {
    mount(NEWER, BOTH_NOTES)
    expect(screen.getByTestId('open-notice-untangled')).toBeTruthy()
    expect(screen.getByTestId('open-notice-two-groups')).toBeTruthy()
    await escape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('does not depend on listener order: open notice rendered first', async () => {
    mount(NEWER, BOTH_NOTES, true)
    await escape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('does not depend on re-renders: parent re-renders (new closures) before the Escape', async () => {
    const api = mount(NEWER, CYCLE)
    for (let i = 0; i < 3; i++) act(() => api.bump())
    await escape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('a bar that mounts after the other cleared still responds to Escape', async () => {
    const api = mount(NEWER, CYCLE)
    await escape()
    expect(openUp() || newerUp()).toBe(false)
    act(() => api.setNewer(NEWER))
    expect(newerUp()).toBe(true)
    await escape()
    expect(newerUp()).toBe(false)
    act(() => api.setNotes(BOTH_NOTES))
    expect(openUp()).toBe(true)
    await escape()
    expect(openUp()).toBe(false)
    // And both together again, a second time round.
    act(() => {
      api.setNewer(NEWER)
      api.setNotes(CYCLE)
    })
    expect(newerUp() && openUp()).toBe(true)
    await escape()
    expect(openUp() || newerUp()).toBe(false)
  })

  it('a bar mounted while the other is still up joins the same single Escape', async () => {
    const api = mount(null, CYCLE)
    act(() => api.setNewer(NEWER))
    expect(newerUp() && openUp()).toBe(true)
    await escape()
    expect(openUp() || newerUp()).toBe(false)
  })

  it('after the bars clear, Escape is not swallowed: later listeners still see it, not default-prevented', async () => {
    const seen = sentinel()
    mount(NEWER, BOTH_NOTES)
    await escape()
    expect(openUp() || newerUp()).toBe(false)
    const before = seen.length
    await escape()
    expect(seen.length).toBe(before + 1)
    expect(seen[seen.length - 1].defaultPrevented).toBe(false)
  })

  it('with no bar showing at all, Escape reaches later listeners untouched', async () => {
    const seen = sentinel()
    mount(null, NONE)
    await escape()
    expect(seen).toEqual([{ defaultPrevented: false }])
  })
})

/**
 * A browser runs a microtask checkpoint after EACH listener of a real key
 * event, so React's pending update from the first listener commits (and
 * effects re-subscribe) before the second listener's turn. jsdom's
 * dispatchEvent from script has no such checkpoint, and act() batches
 * everything, which is why the tests above cannot see the order bug. This
 * block emulates the checkpoint: document keydown listeners are wrapped to
 * flushSync after they run, and the event is dispatched outside act().
 */
describe('Escape clears all file-notice bars at once, with a browser-style flush between listeners', () => {
  const realAdd = document.addEventListener
  const realRemove = document.removeEventListener
  const wrapped = new Map<EventListenerOrEventListenerObject, EventListener>()
  const g = globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }
  let prevEnv: boolean | undefined

  beforeEach(() => {
    prevEnv = g.IS_REACT_ACT_ENVIRONMENT
    document.addEventListener = ((type: string, fn: EventListenerOrEventListenerObject, opts?: unknown) => {
      if (type !== 'keydown' || typeof fn !== 'function') return realAdd.call(document, type, fn, opts as boolean)
      const w: EventListener = (e) => {
        fn(e)
        flushSync(() => {})
      }
      wrapped.set(fn, w)
      return realAdd.call(document, type, w, opts as boolean)
    }) as typeof document.addEventListener
    document.removeEventListener = ((type: string, fn: EventListenerOrEventListenerObject, opts?: unknown) => {
      return realRemove.call(document, type, wrapped.get(fn) ?? fn, opts as boolean)
    }) as typeof document.removeEventListener
  })
  afterEach(() => {
    document.addEventListener = realAdd
    document.removeEventListener = realRemove
    wrapped.clear()
    g.IS_REACT_ACT_ENVIRONMENT = prevEnv
  })

  const mountLive = (newer: NewerBar | null, notes: LoadNotes, openFirst = false, rerenders = 0) => {
    const api = mount(newer, notes, openFirst)
    // App re-renders many times after an open; NewerDataBar re-subscribes on
    // each, so it ends up AFTER OpenNoticeBar's once-only listener.
    for (let i = 0; i < rerenders; i++) act(() => api.bump())
    g.IS_REACT_ACT_ENVIRONMENT = false
    return api
  }
  const rawEscape = () => {
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
  }

  it('both bars: one Escape clears both', () => {
    mountLive(NEWER, CYCLE)
    rawEscape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('both bars after the app re-rendered (the playtest 9b case): one Escape clears both', () => {
    mountLive(NEWER, CYCLE, false, 1)
    rawEscape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('cycle + double membership + newer data, after re-renders: one Escape clears everything', () => {
    mountLive(NEWER, BOTH_NOTES, false, 2)
    rawEscape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('cycle + double membership + newer data: one Escape clears everything', () => {
    mountLive(NEWER, BOTH_NOTES)
    rawEscape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('open notice rendered first in the column: one Escape clears both', () => {
    mountLive(NEWER, BOTH_NOTES, true)
    rawEscape()
    expect(openUp()).toBe(false)
    expect(newerUp()).toBe(false)
  })

  it('a second Escape after the clear still reaches later listeners, not default-prevented', () => {
    const seen = sentinel()
    mountLive(NEWER, CYCLE, false, 1)
    rawEscape()
    expect(openUp() || newerUp()).toBe(false)
    const before = seen.length
    rawEscape()
    expect(seen.length).toBe(before + 1)
    expect(seen[seen.length - 1].defaultPrevented).toBe(false)
  })

  it('each bar alone still clears on one Escape', () => {
    mountLive(null, CYCLE)
    rawEscape()
    expect(openUp()).toBe(false)
  })

  it('newer bar alone still clears on one Escape', () => {
    mountLive(NEWER, NONE)
    rawEscape()
    expect(newerUp()).toBe(false)
  })
})
