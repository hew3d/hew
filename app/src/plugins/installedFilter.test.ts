// The Installed view's filtering, counts and "Needs attention" rule
// (LIBRARY-PLUGINS-SIDE.md D15, D18), and `folderState` in its own module (D7).

import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { folderState } from './folderState'
import { indexView, installedRow, offer } from './indexViewKit'
import { filterInstalled, installedCounts, needsAttention, type InstalledFacts } from './installedFilter'
import type { Installed, IndexView, Listed } from './types'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const facts = (id: string, over: Partial<InstalledFacts> = {}): InstalledFacts => ({
  id,
  name: id,
  description: '',
  author: null,
  enabled: true,
  update: false,
  attention: false,
  developer: false,
  ...over,
})

const ITEMS: InstalledFacts[] = [
  facts('cut', { name: 'Cut List', description: 'Lists every board.', author: 'Ana Ruiz', update: true }),
  facts('stairs', { name: 'Stair Maker', description: 'Builds stairs.', enabled: false, attention: true }),
  facts('dev', { name: 'My Tool', developer: true, attention: true }),
  facts('off', { name: 'Quiet', enabled: false, update: true }),
  facts('broken', { name: 'broken', enabled: null, attention: true }),
]
const ids = (l: InstalledFacts[]) => l.map((i) => i.id)

describe('filterInstalled', () => {
  it.each([
    ['all', ['cut', 'stairs', 'dev', 'off', 'broken']],
    ['updates', ['cut', 'off']],
    ['attention', ['stairs', 'dev', 'broken']],
    ['developer', ['dev']],
  ] as const)('the %s view, in the list\'s order', (view, expected) => {
    expect(ids(filterInstalled(ITEMS, view, 'all', ''))).toEqual(expected)
  })

  it('the On and Off chips combine with the view; an unreadable record is under neither', () => {
    expect(ids(filterInstalled(ITEMS, 'all', 'on', ''))).toEqual(['cut', 'dev'])
    expect(ids(filterInstalled(ITEMS, 'all', 'off', ''))).toEqual(['stairs', 'off'])
    expect(ids(filterInstalled(ITEMS, 'updates', 'off', ''))).toEqual(['off'])
    expect(ids(filterInstalled(ITEMS, 'attention', 'on', ''))).toEqual(['dev'])
    expect(ids(filterInstalled(ITEMS, 'developer', 'off', ''))).toEqual([])
  })

  it.each([
    ['name', 'stair mak', ['stairs']],
    ['name in another case', 'CUT LIST', ['cut']],
    ['description', 'every BOARD', ['cut']],
    ['author', 'ruiz', ['cut']],
    ['nothing', 'zebra', []],
  ])('searches the %s', (_, query, expected) => {
    expect(ids(filterInstalled(ITEMS, 'all', 'all', query))).toEqual(expected)
  })

  it('searches inside the view and chip it is in', () => {
    expect(ids(filterInstalled(ITEMS, 'updates', 'all', 'stair'))).toEqual([])
    expect(ids(filterInstalled(ITEMS, 'all', 'on', 'quiet'))).toEqual([])
  })

  it('counts each sidebar row, whatever the chips and search say', () => {
    expect(installedCounts(ITEMS)).toEqual({ all: 5, updates: 2, attention: 3, developer: 1 })
    expect(installedCounts([])).toEqual({ all: 0, updates: 0, attention: 0, developer: 0 })
  })
})

const ID = 'com.example.one'
type Row = Extract<Listed, { kind: 'installed' }>
const plain = (over: Partial<Installed> = {}, extra: Partial<Row> = {}): Listed => ({
  ...(installedRow(ID, 'One', { source: { kind: 'file', name: 'x.hewplugin' }, ...over }) as Row),
  ...extra,
})
const folder = (over: Partial<Installed> = {}, extra: Partial<Row> = {}): Listed => plain({ source: { kind: 'dir', path: '/home/me/one' }, ...over }, extra)
const offered = (kind: Parameters<typeof offer>[0]): IndexView => indexView({ installed: [{ id: ID, offer: offer(kind, { version: '2.0.0' }), previousBlocked: false }] })
const ctx = (over: Partial<Parameters<typeof needsAttention>[1]> = {}): Parameters<typeof needsAttention>[1] => ({
  devMode: true,
  problem: undefined,
  view: null,
  host: undefined,
  ...over,
})
const stopped = { running_in: 1, stopped_in: 1, blocked_in: 0, last_stop: { reason: 'error', at: 1 } }

describe('needsAttention', () => {
  it('is false for a plugin that is fine, on or off', () => {
    expect(needsAttention(plain(), ctx())).toBe(false)
    expect(needsAttention(plain({ enabled: false }), ctx())).toBe(false)
    expect(needsAttention(folder(), ctx())).toBe(false)
    expect(needsAttention(plain({}, { running_in: 1, stopped_in: 0, blocked_in: 0 }), ctx())).toBe(false)
  })

  it('a stop in at least one window, from the shell\'s counts or the web host', () => {
    expect(needsAttention(plain({}, stopped), ctx())).toBe(true)
    expect(needsAttention(plain(), ctx({ host: { state: 'crashed', reason: 'violation', at: 1 } }))).toBe(true)
    expect(needsAttention(plain(), ctx({ host: { state: 'activated', reason: null, at: 1 } }))).toBe(false)
    // Off: nothing is running to have stopped.
    expect(needsAttention(plain({ enabled: false }, stopped), ctx())).toBe(false)
  })

  it('a folder that waits for a review, or whose hew-plugin.json cannot be read', () => {
    expect(needsAttention(folder({ needs_consent: true }), ctx())).toBe(true)
    expect(needsAttention(folder({ needs_consent: true, needs_consent_reason: 'manifest_unreadable' }), ctx())).toBe(true)
  })

  it('a folder plugin while developer mode is off', () => {
    expect(needsAttention(folder(), ctx({ devMode: false }))).toBe(true)
    // Not yet known is not off; and a package needs no developer mode.
    expect(needsAttention(folder(), ctx({ devMode: null }))).toBe(false)
    expect(needsAttention(plain(), ctx({ devMode: false }))).toBe(false)
  })

  it('a folder that is missing or cannot be watched, but not one still being checked', () => {
    expect(needsAttention(folder(), ctx({ problem: 'folder_missing' }))).toBe(true)
    expect(needsAttention(folder(), ctx({ problem: 'main_missing' }))).toBe(true)
    expect(needsAttention(folder(), ctx({ problem: 'package_too_large' }))).toBe(true)
    expect(needsAttention(folder(), ctx({ problem: 'folder_not_checked' }))).toBe(false)
  })

  it('an unreadable record', () => {
    expect(needsAttention({ kind: 'unreadable', id: ID, reason: 'record format 2' }, ctx())).toBe(true)
  })

  it('one the list blocks: by its record, or by its offer', () => {
    expect(needsAttention(plain({ blocked: { reason: 'bad' } }), ctx())).toBe(true)
    expect(needsAttention(plain({ enabled: false, blocked: { reason: 'bad' } }), ctx())).toBe(true)
    expect(needsAttention(plain(), ctx({ view: offered('blocked') }))).toBe(true)
    expect(needsAttention(plain(), ctx({ view: offered('replace') }))).toBe(true)
    expect(needsAttention(plain(), ctx({ view: offered('update') }))).toBe(false)
    expect(needsAttention(plain(), ctx({ view: offered('needsHew') }))).toBe(false)
  })
})

describe('folderState, moved out of the pane', () => {
  it('answers as the pane did', () => {
    const row = folder() as Row
    expect(folderState(row, true, undefined)).toBeNull()
    expect(folderState(row, false, undefined)).toEqual({ lines: ['Needs developer mode'], review: false })
    expect(folderState(row, true, 'folder_missing')).toEqual({ lines: ["Hew can't find this plugin's folder."], review: false })
    expect(folderState(folder({ needs_consent: true }) as Row, true, undefined)).toEqual({
      lines: ["This plugin's folder now asks for different permissions."],
      review: true,
    })
    expect(folderState(plain() as Row, false, 'folder_missing')).toBeNull()
  })
})
