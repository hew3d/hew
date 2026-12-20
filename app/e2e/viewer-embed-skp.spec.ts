import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { test, expect, type Locator, type Page } from '@playwright/test'
import { inkCount } from './helpers/viewerParts'
import { EMBED_STRINGS } from '../src/viewer/embedStrings'
import { startEmbedServer, type EmbedServer } from './helpers/embedServer'

test.skip(({ browserName }) => browserName !== 'chromium', 'the viewer checks read pixels as SwiftShader draws them, and a launch flag is Chromium-only')

/**
 * The SketchUp side of the `<hew-viewer>` embed (docs/design/skpwright-site-support.md section 8, the
 * viewer lines marked V6). The page is `app/viewer-bundle/example.html` adapted to call `load()` from a file
 * input, served with the site policy (section 1): every response carries its CSP, Referrer-Policy and
 * nosniff headers, and the page has no inline script or style. A `securitypolicyviolation` event fails the
 * test, whatever the case.
 */

declare global {
  interface Window {
    /** Written by PAGE_SCRIPT, before any script of the page runs. */
    __hew?: {
      csp: string[]
      states: { state: string; format?: string; sketchupVersion?: string }[]
      results: string[]
    }
    __marker?: number
  }
}

let embed: EmbedServer | undefined

/** The server the suite started; a test that runs without it is a broken suite. */
function server(): EmbedServer {
  if (embed === undefined) throw new Error('the test server did not start')
  return embed
}

const SKP_FIXTURE = (name: string): string => `/models/skp/${name}`
const CRATE_FIXTURE = (name: string): string =>
  fileURLToPath(new URL(`../../crates/skp-import/tests/fixtures/${name}`, import.meta.url))
const SKP_FIXTURES = fileURLToPath(new URL('./fixtures/skp/', import.meta.url))

/** The page's markup: a file input and a viewer that takes what the input holds. */
const FILE_PAGE = '<input type="file" id="pick"><hew-viewer id="viewer"></hew-viewer>'

/**
 * Runs in every page before its scripts, from the spec, not from the page: the page keeps no inline script.
 * It records the policy violations and the element's state events, and loads the chosen file.
 */
const PAGE_SCRIPT = `
  window.__hew = { csp: [], states: [], results: [] };
  document.addEventListener('securitypolicyviolation', (e) => window.__hew.csp.push(e.violatedDirective + ' ' + e.blockedURI));
  document.addEventListener('hew-viewer-state', (e) => window.__hew.states.push(e.detail));
  document.addEventListener('change', (e) => {
    const input = e.target;
    if (!(input instanceof HTMLInputElement) || input.type !== 'file' || input.files === null || input.files.length === 0) return;
    const viewer = document.getElementById('viewer');
    if (viewer === null) return;
    void viewer.load(input.files[0]).then((r) => window.__hew.results.push(r.state + (r.error ? ':' + r.error : '')));
  });
`

/** A test's page errors and console errors, for the cases that assert none. */
let consoleErrors: string[] = []

test.beforeAll(async () => {
  embed = await startEmbedServer({ sitePolicy: true })
})

test.afterAll(async () => {
  await embed?.close()
})

test.beforeEach(async ({ page }) => {
  server().hits.clear()
  server().flakyHits.clear()
  consoleErrors = []
  await page.addInitScript(PAGE_SCRIPT)
  page.on('console', (msg) => {
    if (msg.type() === 'error') consoleErrors.push(msg.text())
  })
  page.on('pageerror', (error) => consoleErrors.push(String(error)))
})

test.afterEach(async ({ page }) => {
  // Every case: the site policy stands, whatever the page does.
  const violations = await page.evaluate(() => window.__hew?.csp ?? []).catch(() => [])
  expect(violations).toEqual([])
})

/** Opens a page with this markup on the test server (served with the site policy). */
async function open(page: Page, markup: string): Promise<void> {
  server().setMarkup(markup)
  await page.goto(`${server().origin}/page.html`)
}

/** The element's own viewer root (its shadow root holds the viewer). */
const host = (page: Page, id?: string): Locator => (id === undefined ? page.locator('hew-viewer').first() : page.locator(`#${id}`))
const viewerIn = (page: Page, id?: string): Locator => host(page, id).locator('[data-hew-viewer-root]')
const placeholderButton = (page: Page, id?: string): Locator => host(page, id).locator('button.hewe-start')

/** Waits until the element shows its model. */
async function ready(page: Page, id?: string): Promise<Locator> {
  const root = viewerIn(page, id)
  await expect(root).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
  return root
}

/** Hands the file input a file, as the visitor's choice does. */
async function choose(page: Page, name: string, bytes: Buffer): Promise<void> {
  await page.setInputFiles('#pick', { name, mimeType: 'application/octet-stream', buffer: bytes })
}

/** Loads a served file into the element `#viewer` with `load()`, from the page. */
async function loadUrl(page: Page, url: string): Promise<string> {
  return page.evaluate(async (u) => {
    const blob = await (await fetch(u)).blob()
    const viewer = document.getElementById('viewer')
    if (viewer === null) throw new Error('no #viewer')
    const result = await (viewer as HTMLElement & { load(b: Blob): Promise<{ state: string; error?: string }> }).load(blob)
    return result.state + (result.error ? ':' + result.error : '')
  }, url)
}

function states(page: Page): Promise<{ state: string; format?: string; sketchupVersion?: string }[]> {
  return page.evaluate(() => window.__hew?.states ?? [])
}

const BOX_2017 = fileURLToPath(new URL('./fixtures/skp/box.skp', import.meta.url))

test('line 1: a SketchUp 2017 file appears, with no policy violation', async ({ page }) => {
  await open(page, FILE_PAGE)
  await choose(page, 'box.skp', readFileSync(BOX_2017))
  const root = await ready(page, 'viewer')
  expect(await inkCount(page, root)).toBeGreaterThan(500)
})

test('line 4: a text file named x.skp says so, and no skp kernel or Hew kernel is requested', async ({ page }) => {
  await open(page, FILE_PAGE)
  await choose(page, 'x.skp', Buffer.from('This is plain text, not a model.\n'))
  const root = viewerIn(page, 'viewer')
  await expect(root).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(root).toHaveAttribute('data-error', 'not-hew')
  await expect(root.getByRole('alert')).toHaveText("This isn't a Hew or SketchUp file.")
  expect(server().hits.get('/viewer/hew-viewer-skp.js') ?? 0).toBe(0)
  expect(server().hits.get('/viewer/hew-viewer-skp.wasm') ?? 0).toBe(0)
  expect(server().hits.get('/viewer/hew-viewer.wasm') ?? 0).toBe(0)
})

test('line 5: a damaged file says so; the next good file loads without a reload', async ({ page }) => {
  await open(page, FILE_PAGE)
  const whole = readFileSync(BOX_2017)
  await choose(page, 'box.skp', whole.subarray(0, Math.floor(whole.length / 2)))
  const root = viewerIn(page, 'viewer')
  await expect(root).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(root.getByRole('alert')).toHaveText("This file is damaged and can't be shown.")

  await page.evaluate(() => {
    window.__marker = 7
  })
  await choose(page, 'box.skp', whole)
  await ready(page, 'viewer')
  expect(await page.evaluate(() => window.__marker)).toBe(7)
})

test('line 6: an empty SketchUp file says "Nothing to show"', async ({ page }) => {
  await open(page, FILE_PAGE)
  await choose(page, 'empty.skp', readFileSync(CRATE_FIXTURE('empty.skp')))
  const root = viewerIn(page, 'viewer')
  await expect(root).toHaveAttribute('data-state', 'empty', { timeout: 20_000 })
  await expect(page.getByText('Nothing to show', { exact: true })).toBeVisible()
})

test('line 7: two load() calls in one tick: the first is superseded, the second shows', async ({ page }) => {
  await open(page, FILE_PAGE)
  const outcome = await page.evaluate(async () => {
    const el = document.getElementById('viewer') as HTMLElement & { load(b: Blob): Promise<{ state: string }> }
    const a = await (await fetch('/models/skp/box.skp')).blob()
    const b = await (await fetch('/models/skp/box-v2013.skp')).blob()
    const first = el.load(a)
    const second = el.load(b)
    return [(await first).state, (await second).state]
  })
  expect(outcome).toEqual(['superseded', 'ready'])
  await ready(page, 'viewer')
})

test('line 8: hew-viewer-state reports one loading, then one ready with format skp and the SketchUp version', async ({ page }) => {
  await open(page, FILE_PAGE)
  await choose(page, 'box.skp', readFileSync(BOX_2017))
  await ready(page, 'viewer')
  const seen = await states(page)
  expect(seen.map((s) => s.state)).toEqual(['loading', 'ready'])
  expect(seen[1]).toMatchObject({ state: 'ready', format: 'skp', sketchupVersion: 'SketchUp 2017' })
})

test('line 9: a page with only a .hew src requests the Hew bundle and neither skp file', async ({ page }) => {
  await open(page, '<hew-viewer src="/models/parts.hew"></hew-viewer>')
  await placeholderButton(page).click()
  await ready(page)
  expect(server().hits.get('/viewer/hew-viewer.js') ?? 0).toBe(1)
  expect(server().hits.get('/viewer/hew-viewer.wasm') ?? 0).toBe(1)
  expect(server().hits.get('/viewer/hew-viewer-skp.js') ?? 0).toBe(0)
  expect(server().hits.get('/viewer/hew-viewer-skp.wasm') ?? 0).toBe(0)
})

test('line 10: a .skp URL in src shows the model after "View in 3D"', async ({ page }) => {
  await open(page, `<hew-viewer src="${SKP_FIXTURE('box.skp')}"></hew-viewer>`)
  await expect(placeholderButton(page)).toHaveText('View in 3D')
  await placeholderButton(page).click()
  const root = await ready(page)
  expect(await inkCount(page, root)).toBeGreaterThan(500)
})

test('line 11: a .hew passed to load() appears', async ({ page }) => {
  await open(page, FILE_PAGE)
  expect(await loadUrl(page, '/models/parts.hew')).toBe('ready')
  const root = await ready(page, 'viewer')
  expect(await inkCount(page, root)).toBeGreaterThan(500)
})

test('line 13: removing the element during a large import, then adding it back, shows the placeholder with no console error', async ({ page }) => {
  await open(page, FILE_PAGE)
  // The biggest fixture the repository holds (about 2.2 MB).
  await choose(page, 'house.skp', readFileSync(CRATE_FIXTURE('house.skp')))
  await expect.poll(async () => (await states(page)).some((s) => s.state === 'loading')).toBe(true)

  await page.evaluate(() => document.getElementById('viewer')?.remove())
  await page.evaluate(() => document.body.insertAdjacentHTML('beforeend', '<hew-viewer id="viewer"></hew-viewer>'))
  await expect(placeholderButton(page, 'viewer')).toHaveText('View in 3D')
  // The removed import resolves as superseded, and the page's errors stay empty.
  await expect
    .poll(() => page.evaluate(() => window.__hew?.results ?? []))
    .toContain('superseded')
  expect(consoleErrors).toEqual([])
})

test('line 14: "Try again" after a blocked hew-viewer-skp.wasm request shows the model once unblocked', async ({ page }) => {
  await page.route('**/viewer/hew-viewer-skp.wasm', (route) => route.abort())
  await open(page, `<hew-viewer src="${SKP_FIXTURE('box.skp')}"></hew-viewer>`)
  await placeholderButton(page).click()
  const root = viewerIn(page)
  await expect(root).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(root.getByRole('alert')).toHaveText(EMBED_STRINGS.en.errorFetch)

  await page.unroute('**/viewer/hew-viewer-skp.wasm')
  await root.getByRole('button', { name: EMBED_STRINGS.en.retry }).click()
  await ready(page)
})

test('line 15: the trap case: a first load that traps says "too large", and the second load shows the model', async ({ page }) => {
  server().trapNextSkpGlue()
  await open(page, FILE_PAGE)
  await choose(page, 'box.skp', readFileSync(BOX_2017))
  const root = viewerIn(page, 'viewer')
  await expect(root).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(root.getByRole('alert')).toHaveText('This model is too large to show here.')
  expect(server().hits.get('/viewer/hew-viewer-skp.js') ?? 0).toBe(1)

  await choose(page, 'box-v2013.skp', readFileSync(SKP_FIXTURES + 'box-v2013.skp'))
  await ready(page, 'viewer')
  expect(server().hits.get('/viewer/hew-viewer-skp.js') ?? 0).toBe(2)
})
