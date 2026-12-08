// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the `plugins` field of `PrintPrefs` (work package
 * W4-tests; M5-PLAN D26): `Record<"<plugin id>/<page id>", { on: boolean;
 * values: Record<string, boolean | string | number> }>`.
 *
 * Pinned where the design is open: an entry that is not exactly that shape
 * (including a value inside `values` that is not a boolean, string or finite
 * number) is dropped whole; the rest of the preferences are untouched.
 * Range and type checks against the manifest happen when rows are built, not
 * here (see printStoreRows.test.ts).
 */
import { beforeEach, describe, expect, it } from 'vitest'
import { DEFAULT_PRINT_PREFS, getPrintPrefs, normalizePrintPrefs, setPrintPrefs } from './print'

const GOOD = { on: true, values: { cols: 3, frame: false, note: 'hi' } }

beforeEach(() => {
  localStorage.clear()
  setPrintPrefs(structuredClone(DEFAULT_PRINT_PREFS))
})

describe('PrintPrefs.plugins', () => {
  it('defaults to no entries', () => {
    expect(DEFAULT_PRINT_PREFS.plugins).toEqual({})
    expect(normalizePrintPrefs(undefined).plugins).toEqual({})
    expect(normalizePrintPrefs({}).plugins).toEqual({})
  })

  it('keeps a well-formed entry as it is', () => {
    expect(normalizePrintPrefs({ plugins: { 'a.b/x': GOOD, 'c.d/y': { on: false, values: {} } } }).plugins).toEqual({ 'a.b/x': GOOD, 'c.d/y': { on: false, values: {} } })
  })

  it.each([
    ['null', null],
    ['a string', 'x'],
    ['an array', [GOOD]],
    ['a number', 3],
  ])('a plugins field that is %s becomes empty', (_n, plugins) => {
    expect(normalizePrintPrefs({ plugins }).plugins).toEqual({})
  })

  it.each([
    ['not an object', 5],
    ['null', null],
    ['an array', []],
    ['on missing', { values: {} }],
    ['on not a boolean', { on: 'yes', values: {} }],
    ['values missing', { on: true }],
    ['values an array', { on: true, values: [1] }],
    ['values null', { on: true, values: null }],
    ['a nested object value', { on: true, values: { a: { b: 1 } } }],
    ['an array value', { on: true, values: { a: [1] } }],
    ['a null value', { on: true, values: { a: null } }],
  ])('drops an entry that is %s, and keeps its good neighbors', (_n, bad) => {
    expect(normalizePrintPrefs({ plugins: { 'bad/x': bad, 'a.b/x': GOOD } }).plugins).toEqual({ 'a.b/x': GOOD })
  })

  it('leaves the other preferences alone', () => {
    const p = normalizePrintPrefs({ paper: 'a3', cutList: true, plugins: { 'a.b/x': GOOD } })
    expect(p.paper).toBe('a3')
    expect(p.cutList).toBe(true)
  })

  it('round trips through setPrintPrefs, getPrintPrefs and storage', () => {
    setPrintPrefs({ ...getPrintPrefs(), plugins: { 'a.b/x': GOOD } })
    expect(getPrintPrefs().plugins).toEqual({ 'a.b/x': GOOD })
    expect(JSON.parse(localStorage.getItem('hew.settings.print')!).plugins).toEqual({ 'a.b/x': GOOD })
  })

  it('an old stored blob with no plugins field loads with none', () => {
    const { plugins: _gone, ...old } = structuredClone(DEFAULT_PRINT_PREFS)
    expect(normalizePrintPrefs(old).plugins).toEqual({})
  })
})
