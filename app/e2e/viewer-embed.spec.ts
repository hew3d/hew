import { test, expect, type Locator, type Page } from '@playwright/test'
import {
  backgroundPixel,
  clickWorld,
  inkCount,
  readCamera,
  settleCamera,
  type Camera,
  type Vec3,
} from './helpers/viewerParts'
import { EMBED_STRINGS } from '../src/viewer/embedStrings'
import { startEmbedServer, type EmbedServer } from './helpers/embedServer'

test.skip(({ browserName }) => browserName !== 'chromium', 'the viewer checks read pixels as SwiftShader draws them, and a launch flag is Chromium-only')

let embed: EmbedServer | undefined

/** The server the suite started; a test that runs without it is a broken suite. */
function server(): EmbedServer {
  if (embed === undefined) throw new Error('the test server did not start')
  return embed
}

/** Opens a page with this markup on the test server. */
async function open(page: Page, markup: string): Promise<void> {
  if (embed === undefined) throw new Error('the test server did not start')
  server().setMarkup(markup)
  await page.goto(`${server().origin}/page.html`)
}

/**
 * The `<hew-viewer>` embed on someone else's page (docs/design/model-viewer.md section 8, W12, the
 * embed lines). The built bundle, `app/dist-viewer/` (`pnpm --dir app build:viewer`), is served beside
 * a page this spec writes, with the fixture and a few files that must fail, on a server the spec
 * starts. Nothing reaches the app: the page loads only the bundle.
 *
 * The bundle is a build output the spec does not make. Without it the spec fails, saying what to run.
 */

/** Gives the viewer focus with a press in its top left corner, where the model is not. */
async function focusCorner(root: Locator): Promise<void> {
  await root.click({ position: { x: 12, y: 12 } })
}

/** The element's own viewer root (the placeholder's button is in its shadow root). */
const host = (page: Page, index = 0): Locator => page.locator('hew-viewer').nth(index)
const viewerIn = (page: Page, index = 0): Locator => host(page, index).locator('[data-hew-viewer-root]')
const placeholderButton = (page: Page, index = 0): Locator => host(page, index).locator('button.hewe-start')

/** Waits until the element shows its model, or its error. */
async function ready(page: Page, index = 0): Promise<Locator> {
  const root = viewerIn(page, index)
  await expect(root).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
  return root
}

/** The card's name and size, read from the element's own viewer. */
async function card(root: Locator): Promise<{ name: string; size: string }> {
  return {
    name: ((await root.locator('.hewv-name').textContent()) ?? '').trim(),
    size: ((await root.locator('.hewv-size').textContent()) ?? '').trim(),
  }
}

/** A click on the fixture's unnamed cube, at its centre (the point the Library spec clicks too). */
async function clickCube(page: Page, root: Locator): Promise<void> {
  await clickWorld(page, root, CUBE_CENTRE)
}

const CUBE_CENTRE: Vec3 = [0.9, 0.1, 0.1]
/** The centre of the fixture's drawer front, inside its group. */
const DRAWER_FRONT: Vec3 = [0.2, 0.709, 0.06]

/** The fixture's saved camera (its manifest's `camera`), as the viewer opens it with `view="saved"`. */
const SAVED_EYE = [-1.9, -2.1, 1.1]
const SAVED_TARGET = [-0.1, 0.25, 0.15]

function distance(a: number[], b: number[]): number {
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])
}

function sameCamera(a: Camera, b: Camera, tolerance = 1e-3): void {
  for (let i = 0; i < 3; i++) {
    expect(Math.abs(a.eye[i] - b.eye[i])).toBeLessThan(tolerance)
    expect(Math.abs(a.target[i] - b.target[i])).toBeLessThan(tolerance)
  }
}

test.beforeAll(async () => {
  embed = await startEmbedServer()
})

test.afterAll(async () => {
  await embed?.close()
})

test.beforeEach(() => {
  server().hits.clear()
  server().flakyHits.clear()
})

test('placeholder and button; no wasm and no model request before the click; the model after it', async ({ page }) => {
  await open(page, '<hew-viewer src="/models/parts.hew" style="width:640px"></hew-viewer>')
  await expect(placeholderButton(page)).toHaveText('View in 3D')
  await expect(page.locator('hew-viewer').locator('img.hewe-poster')).toHaveCount(1)
  await page.waitForLoadState('load')
  expect(server().hits.get('/viewer/hew-viewer.wasm') ?? 0).toBe(0)
  expect(server().hits.get('/models/parts.hew') ?? 0).toBe(0)

  await placeholderButton(page).click()
  const root = await ready(page)
  expect(await inkCount(page, root)).toBeGreaterThan(500)
  expect(server().hits.get('/viewer/hew-viewer.wasm') ?? 0).toBe(1)
  expect(server().hits.get('/models/parts.hew') ?? 0).toBe(1)
})

test('wheel over the unfocused viewer scrolls the page; after a click it zooms; Escape in a group leaves one level and keeps focus', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 700 })
  await open(
    page,
    '<div style="height:800px">above</div>' +
      '<hew-viewer src="/models/parts.hew" autoload style="width:640px"></hew-viewer>' +
      '<div style="height:800px">below</div>',
  )
  const root = await ready(page)
  await host(page).scrollIntoViewIfNeeded()
  const box = await root.boundingBox()
  if (box === null) throw new Error('no viewer box')
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)

  const scrollBefore = await page.evaluate(() => window.scrollY)
  const cameraBefore = await readCamera(root)
  await page.mouse.wheel(0, 300)
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(scrollBefore)
  await settleCamera(page, root)
  expect((await readCamera(root)).eye).toEqual(cameraBefore.eye)

  // A press takes focus, and then the wheel is the viewer's. (The press scrolls the element into view,
  // so the page's scroll position is taken after it.)
  await focusCorner(root)
  const scrollMid = await page.evaluate(() => window.scrollY)
  await page.mouse.wheel(0, -300)
  await settleCamera(page, root)
  const zoomed = await readCamera(root)
  expect(distance(zoomed.eye, zoomed.target)).not.toBeCloseTo(distance(cameraBefore.eye, cameraBefore.target), 2)
  expect(await page.evaluate(() => window.scrollY)).toBe(scrollMid)

  // Escape inside a group leaves one level and keeps focus in the viewer.
  await clickWorld(page, root, DRAWER_FRONT, { double: true })
  await expect(root).toHaveAttribute('data-context', /./)
  await page.keyboard.press('Escape')
  await expect(root).not.toHaveAttribute('data-context', /./)
  const focused = await host(page).evaluate((el) => el.shadowRoot?.activeElement?.hasAttribute('data-hew-viewer-root') ?? false)
  expect(focused).toBe(true)
})

test('units="mm" shows millimetres; lang="de" translates the placeholder and the viewer; lang="de-AT" resolves to German', async ({ page }) => {
  await open(
    page,
    '<hew-viewer src="/models/parts.hew" units="mm" autoload style="width:640px"></hew-viewer>' +
      '<hew-viewer src="/models/parts.hew" lang="de" style="width:640px"></hew-viewer>' +
      '<hew-viewer src="/models/parts.hew" lang="de-AT" style="width:640px"></hew-viewer>',
  )
  const mm = await ready(page, 0)
  await clickCube(page, mm)
  await expect(mm.locator('.hewv-name')).toHaveText('Object 2')
  expect((await card(mm)).size).toBe('200 mm × 200 mm × 200 mm')

  const de = host(page, 1)
  await expect(placeholderButton(page, 1)).toHaveText(EMBED_STRINGS.de.view3d)
  await placeholderButton(page, 1).click()
  const deRoot = await ready(page, 1)
  await expect(deRoot).toHaveAttribute('aria-label', EMBED_STRINGS.de.viewerLabel)
  await expect(deRoot.getByRole('button', { name: EMBED_STRINGS.de.xray })).toBeVisible()
  await expect(de.locator('.hewe-frame')).toHaveAttribute('lang', 'de')

  const deAt = host(page, 2)
  await expect(placeholderButton(page, 2)).toHaveText(EMBED_STRINGS.de.view3d)
  await placeholderButton(page, 2).click()
  const deAtRoot = await ready(page, 2)
  await expect(deAt.locator('.hewe-frame')).toHaveAttribute('lang', 'de-AT')
  await expect(deAtRoot).toHaveAttribute('aria-label', EMBED_STRINGS.de.viewerLabel)
})

test('theme="dark" darkens the placeholder and the viewer; a poster shows until the model replaces it', async ({ page }) => {
  await open(
    page,
    '<hew-viewer src="/models/parts.hew" theme="dark" poster="/poster.png" style="width:640px"></hew-viewer>',
  )
  await expect(host(page).locator('.hewe-idle')).toHaveAttribute('data-theme', 'dark')
  const poster = host(page).locator('img.hewe-poster')
  await expect(poster).toBeVisible()
  await expect.poll(() => poster.evaluate((img: HTMLImageElement) => img.complete && img.naturalWidth > 0)).toBe(true)
  expect(await poster.getAttribute('src')).toBe('/poster.png')

  await placeholderButton(page).click()
  const root = await ready(page)
  await expect(root).toHaveAttribute('data-theme', 'dark')
  const background = await backgroundPixel(page, root)
  expect(Math.max(...background)).toBeLessThan(90)
  await expect(host(page).locator('img.hewe-poster')).toHaveCount(0)
})

test('autoload loads the model with the page, without a click', async ({ page }) => {
  await open(page, '<hew-viewer src="/models/parts.hew" autoload style="width:640px"></hew-viewer>')
  const root = await ready(page)
  expect(await inkCount(page, root)).toBeGreaterThan(500)
  expect(server().hits.get('/viewer/hew-viewer.wasm') ?? 0).toBe(1)
  await expect(placeholderButton(page)).toHaveCount(0)
})

test('view="saved" opens at the saved camera, and "Fit" goes to the fitted view', async ({ page }) => {
  await open(
    page,
    '<hew-viewer src="/models/parts.hew" view="saved" autoload style="width:640px"></hew-viewer>' +
      '<hew-viewer src="/models/parts.hew" autoload style="width:640px"></hew-viewer>',
  )
  const saved = await ready(page, 0)
  const fitted = await ready(page, 1)
  await settleCamera(page, saved)
  await settleCamera(page, fitted)
  const savedCamera = await readCamera(saved)
  const fittedCamera = await readCamera(fitted)
  for (let i = 0; i < 3; i++) {
    expect(Math.abs(savedCamera.eye[i] - SAVED_EYE[i])).toBeLessThan(1e-3)
    expect(Math.abs(savedCamera.target[i] - SAVED_TARGET[i])).toBeLessThan(1e-3)
  }
  expect(distance(savedCamera.eye, fittedCamera.eye)).toBeGreaterThan(0.1)

  await saved.getByRole('button', { name: 'Fit' }).click()
  await settleCamera(page, saved)
  sameCamera(await readCamera(saved), fittedCamera, 1e-2)
})

test('with no units attribute and a US locale, the card shows feet and inches', async ({ page }) => {
  await open(page, '<hew-viewer src="/models/parts.hew" autoload style="width:640px"></hew-viewer>')
  const root = await ready(page)
  await clickCube(page, root)
  await expect(root.locator('.hewv-name')).toHaveText('Object 2')
  const size = (await card(root)).size
  expect(size).toContain('7-7/8"')
})

test('two elements share one wasm request; removing one leaves the other working', async ({ page }) => {
  await open(
    page,
    '<hew-viewer src="/models/parts.hew" autoload style="width:480px"></hew-viewer>' +
      '<hew-viewer src="/models/parts.hew" autoload style="width:480px"></hew-viewer>',
  )
  await ready(page, 0)
  await ready(page, 1)
  expect(server().hits.get('/viewer/hew-viewer.wasm') ?? 0).toBe(1)

  await page.evaluate(() => document.querySelectorAll('hew-viewer')[0].remove())
  await expect(page.locator('[data-hew-viewer-root]')).toHaveCount(1)
  const second = viewerIn(page, 0)
  await expect(second).toHaveAttribute('data-state', 'ready')
  await settleCamera(page, second)
  const before = await readCamera(second)
  const box = await second.boundingBox()
  if (box === null) throw new Error('no viewer box')
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx, cy)
  await page.mouse.down()
  await page.mouse.move(cx + 90, cy + 30, { steps: 10 })
  await page.mouse.up()
  await settleCamera(page, second)
  expect((await readCamera(second)).eye).not.toEqual(before.eye)
  expect(server().hits.get('/viewer/hew-viewer.wasm') ?? 0).toBe(1)
})

test('the "Hew" link shows lower right in both themes, Tab reaches it, and it opens hew3d.com in a new tab', async ({ page, context }) => {
  await context.route('https://hew3d.com/**', (route) => route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><title>Hew</title>' }))
  await open(page, '<hew-viewer src="/models/parts.hew" autoload style="width:640px"></hew-viewer>')
  const root = await ready(page)
  const link = host(page).locator('a.hewv-link')
  await expect(link).toHaveText('Hew')

  for (const theme of ['light', 'dark'] as const) {
    await host(page).evaluate((el, t) => el.setAttribute('theme', t), theme)
    await expect(root).toHaveAttribute('data-theme', theme)
    const [l, r] = await Promise.all([link.boundingBox(), root.boundingBox()])
    if (l === null || r === null) throw new Error('no link box')
    expect(l.x + l.width).toBeGreaterThan(r.x + r.width * 0.8)
    expect(l.y + l.height).toBeGreaterThan(r.y + r.height * 0.8)
  }

  // Tab from the viewer reaches the link. The viewer's own controls come first (X-ray, Fit), then the
  // link, so the order is read off the focus as it moves, a few presses at most.
  await focusCorner(root)
  const focusedClass = () => host(page).evaluate((el) => el.shadowRoot?.activeElement?.className ?? null)
  const order: (string | null)[] = []
  for (let press = 0; press < 5; press++) {
    await page.keyboard.press('Tab')
    order.push(await focusedClass())
    if (order[order.length - 1]?.includes('hewv-link')) break
  }
  expect(order[order.length - 1]).toContain('hewv-link')

  const [popup] = await Promise.all([page.waitForEvent('popup'), link.click()])
  expect(popup.url()).toBe('https://hew3d.com/')
})

test('an address that fails shows the fetch message; "Try again" reloads and the model shows', async ({ page }) => {
  await open(page, '<hew-viewer src="/models/flaky.hew" style="width:640px"></hew-viewer>')
  await placeholderButton(page).click()
  const root = viewerIn(page)
  await expect(root).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(root).toHaveAttribute('data-error', 'fetch')
  await expect(root.getByRole('alert')).toHaveText(EMBED_STRINGS.en.errorFetch)
  await root.getByRole('button', { name: EMBED_STRINGS.en.retry }).click()
  await ready(page)
  expect(server().flakyHits.get('/models/flaky.hew') ?? 0).toBe(2)
})

test('a text file shows the not-hew message, and a file from a newer Hew shows the newer message', async ({ page }) => {
  await open(
    page,
    '<hew-viewer src="/models/text.txt" style="width:480px"></hew-viewer>' +
      '<hew-viewer src="/models/raised.hew" style="width:480px"></hew-viewer>',
  )
  await placeholderButton(page, 0).click()
  const notHew = viewerIn(page, 0)
  await expect(notHew).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(notHew).toHaveAttribute('data-error', 'not-hew')
  await expect(notHew.getByRole('alert')).toHaveText(EMBED_STRINGS.en.errorNotHew)

  await placeholderButton(page, 1).click()
  const newer = viewerIn(page, 1)
  await expect(newer).toHaveAttribute('data-state', 'error', { timeout: 20_000 })
  await expect(newer).toHaveAttribute('data-error', 'newer')
  await expect(newer.getByRole('alert')).toHaveText(EMBED_STRINGS.en.errorNewer)
})

test('changing src returns the element to its placeholder', async ({ page }) => {
  await open(page, '<hew-viewer src="/models/parts.hew" style="width:640px"></hew-viewer>')
  await placeholderButton(page).click()
  await ready(page)
  await host(page).evaluate((el) => el.setAttribute('src', '/models/text.txt'))
  await expect(placeholderButton(page)).toBeVisible()
  await expect(viewerIn(page)).toHaveCount(0)
})

