import { expect, test, type Frame, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import { isMac } from './helpers/platform'
import { askToOpenWindow, bootWithPlugins, closeLibrary, installPackage, openSurface, surfacePackage, surfaceSelector, type SurfacePkg } from './helpers/pluginRealm'

/**
 * The first press a person makes into a plugin window reaches its page: with
 * a pointer that was resting where the window is, and by touch with no
 * pointer before it. `page.mouse.down` presses where the pointer already is,
 * with no movement of its own.
 */

requiresPreview('plugins')
test.setTimeout(180_000)

const PAGE = `
const heard = []
for (const type of ['pointerdown', 'mousedown', 'click'])
  document.addEventListener(type, (e) => heard.push(e.type), true)
window.report = { heard }
`
const PRESS = ['pointerdown', 'mousedown', 'click']
/** The palette's entry that opens the window. */
const OPEN = 'Open the press window'

const heard = (frame: Frame): Promise<string[]> => frame.evaluate(() => (window as unknown as { report: { heard: string[] } }).report.heard)

const hears = (frame: Frame, events: string[]): Promise<void> => expect.poll(() => heard(frame), { timeout: 3_000 }).toEqual(events)

test('a window opened from the keyboard under a resting pointer takes a press with no move', async ({ page }) => {
  const pkg = await installed(page, 'press-opened')
  // Where the window appears, and the window closed again.
  await openSurface(page, pkg)
  const at = await centreOf(page, surfaceSelector(pkg))
  await page.locator('[data-plugin-window]').getByRole('button', { name: 'Close', exact: true }).click()
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0)

  await page.mouse.move(at.x, at.y)
  const palette = await openPalette(page)
  await palette.getByRole('textbox', { name: 'Search' }).fill(OPEN)
  await expect(palette.getByRole('option').filter({ hasText: OPEN }).first()).toBeVisible()
  await page.keyboard.press('Enter')
  const frame = await reportingFrame(page, pkg)
  expect(await centreOf(page, surfaceSelector(pkg)), 'the window is back under the pointer').toEqual(at)

  await pressWhereThePointerRests(page)
  await hears(frame, PRESS)
})

test('a press with no move reaches the page after a Hew text field gives up the keyboard', async ({ page }) => {
  const pkg = await installed(page, 'press-field')
  const frame = await openSurface(page, pkg)
  const at = await centreOf(page, surfaceSelector(pkg))
  await page.mouse.move(at.x, at.y)

  const palette = await openPalette(page)
  await expect(palette.getByRole('textbox', { name: 'Search' })).toBeFocused()
  await expect(page.locator(surfaceSelector(pkg))).toHaveAttribute('inert', '')
  await page.keyboard.press('Escape')
  await expect(palette).toBeHidden()
  await expect(page.locator(surfaceSelector(pkg))).not.toHaveAttribute('inert')

  await pressWhereThePointerRests(page)
  await hears(frame, PRESS)
})

test.describe('by touch', () => {
  test.use({ hasTouch: true })

  /**
   * The known limit for 1.6.0 (PLUGINS.md, "Focus"). A touch is hit-tested
   * once, at touchstart, and that target keeps its pointer and touch events.
   * With nothing under a resting pointer to open the window first, the target
   * is Hew's shield. So the first tap gives the page only the compatibility
   * mouse events and `click`, and opens the window. The second tap is a whole
   * press. A change in either half shows up here.
   */
  test('the first tap gives the page click and no pointer events, and the second tap is a whole press', async ({ page, browserName }) => {
    test.skip(browserName !== 'chromium', 'checked with Chromium’s touch input')
    const pkg = await installed(page, 'press-tap')
    await leaveTheKeyboardAndPointerElsewhere(page)
    const frame = await openSurface(page, pkg)
    const at = await centreOf(page, surfaceSelector(pkg))
    await expect(page.locator(surfaceSelector(pkg))).toHaveAttribute('inert', '')

    await page.touchscreen.tap(at.x, at.y)
    await hears(frame, ['mousedown', 'click'])
    await expect(page.locator(surfaceSelector(pkg))).toBeFocused()

    await page.touchscreen.tap(at.x, at.y)
    await hears(frame, ['mousedown', 'click', ...PRESS])
  })
})

test('a window that comes to the front under a resting pointer takes a press with no move', async ({ page }) => {
  const pkg = await installed(page, 'press-front', manifestWithBack)
  const main = await openSurface(page, pkg)
  const at = await centreOf(page, surfaceSelector(pkg))
  // The second window opens on top of the first, over the same point.
  await askToOpenWindow(page, pkg, 'back')
  await expect(page.locator(`iframe[sandbox][title="${pkg.name} back window"]`)).toHaveCount(1, { timeout: 15_000 })
  await page.mouse.move(at.x, at.y)
  await expect.poll(() => topWindowAt(page, at), 'the back window is on top under the pointer').toBe(`${pkg.id}/back`)

  // The first comes to the front by a host call, which raises without a
  // move of the pointer.
  await askToOpenWindow(page, pkg, 'main')
  await expect.poll(() => topWindowAt(page, at), 'the first window is on top under the pointer').toBe(`${pkg.id}/main`)

  await pressWhereThePointerRests(page)
  await hears(main, PRESS)
})

/**
 * Only a test driver presses at a point its pointer never moved to. Such a
 * press lands on Hew's shield, which opens the window, and the next one
 * reaches the page.
 */
test('a press with no pointer position before it opens the window, and the next reaches the page', async ({ page, browserName }) => {
  test.skip(browserName !== 'chromium', 'raw input events need the Chrome DevTools protocol')
  const pkg = await installed(page, 'press-bare')
  await leaveTheKeyboardAndPointerElsewhere(page)
  const frame = await openSurface(page, pkg)
  const { x, y } = await centreOf(page, surfaceSelector(pkg))

  const cdp = await page.context().newCDPSession(page)
  const press = { x, y, button: 'left', clickCount: 1 } as const
  const pressThere = async (): Promise<void> => {
    await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', buttons: 1, ...press })
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', buttons: 0, ...press })
  }
  await pressThere()
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  expect(await heard(frame)).toEqual([])
  await pressThere()
  await hears(frame, PRESS)
})

async function installed(page: Page, row: string, manifest: (id: string, row: string) => string = manifestOf): Promise<SurfacePkg> {
  const id = `com.example.hostile-surface-${row}`
  const pkg = surfacePackage(row, { files: { 'ui/page.js': PAGE, 'hew-plugin.json': manifest(id, row) } })
  await bootWithPlugins(page)
  // The manifest above renames the package and its window.
  const named = { ...pkg, name: `Press ${row}`, title: `Press ${row} window` }
  await installPackage(page, named)
  await closeLibrary(page)
  return named
}

/** `manifestOf`, with a second window, `back`, on the same page. */
function manifestWithBack(id: string, row: string): string {
  const name = `Press ${row}`
  const single = JSON.parse(manifestOf(id, row))
  return JSON.stringify({
    ...single,
    contributes: {
      ...single.contributes,
      windows: [
        { id: 'main', title: `${name} window`, html: 'ui/index.html' },
        { id: 'back', title: `${name} back window`, html: 'ui/index.html' },
      ],
    },
  })
}

/** The window the topmost element at a point belongs to, as `plugin/window`. */
function topWindowAt(page: Page, at: { x: number; y: number }): Promise<string | null> {
  return page.evaluate(
    ({ x, y }) => document.elementFromPoint(x, y)?.closest('[data-plugin-window]')?.getAttribute('data-plugin-window') ?? null,
    at,
  )
}

/** `surfacePackage`'s manifest, with an action that opens the window. */
function manifestOf(id: string, row: string): string {
  const name = `Press ${row}`
  return JSON.stringify({
    manifest: 1,
    id,
    name,
    version: '0.1.0',
    description: 'A test fixture whose window records what it hears.',
    api: 1,
    main: 'dist/background.js',
    permissions: ['model.read'],
    activation: ['on_command'],
    contributes: {
      windows: [{ id: 'main', title: `${name} window`, html: 'ui/index.html' }],
      actions: [{ id: 'open', label: OPEN, command: 'ui.open:main' }],
    },
  })
}

/** The frame of a window something else opened, once its page has run. */
async function reportingFrame(page: Page, pkg: SurfacePkg): Promise<Frame> {
  const element = page.locator(surfaceSelector(pkg))
  await expect(element).toHaveCount(1, { timeout: 15_000 })
  const frame = (await (await element.elementHandle())!.contentFrame())!
  await expect
    .poll(() => frame.evaluate(() => (window as unknown as { report?: unknown }).report !== undefined).catch(() => false), { timeout: 15_000 })
    .toBe(true)
  return frame
}

async function centreOf(page: Page, selector: string): Promise<{ x: number; y: number }> {
  const box = (await page.locator(selector).boundingBox())!
  return { x: Math.round(box.x + box.width / 2), y: Math.round(box.y + box.height / 2) }
}

async function openPalette(page: Page) {
  // Ctrl+K exists only off-Mac; the Mac binding for the palette is Cmd+/.
  await page.keyboard.press(isMac ? 'Meta+/' : 'Control+k')
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  await expect(palette).toBeVisible()
  return palette
}

async function pressWhereThePointerRests(page: Page): Promise<void> {
  await page.mouse.down()
  await page.mouse.up()
}

/** The pointer in the bottom left corner, the keyboard with nothing. */
async function leaveTheKeyboardAndPointerElsewhere(page: Page): Promise<void> {
  await page.mouse.move(2, page.viewportSize()!.height - 2)
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
}
