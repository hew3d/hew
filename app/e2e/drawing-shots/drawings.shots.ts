import { test, expect, type Locator, type Page } from '@playwright/test'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { buildViewProjection, worldToPagePixel } from '../helpers/projectWorldToScreen'
import { startEmbedServer } from '../helpers/embedServer'
import { outlinerEditingChips } from '../helpers/outliner'
import { settleFrame } from '../helpers/render'

/**
 * Pictures of drawings inside components, taken before and after a change to
 * how they are drawn, then compared with `scripts/compare-drawing-shots.mjs`.
 *
 *   HEW_SHOTS_DIR=<dir> pnpm exec playwright test -c playwright.drawing-shots.config.ts
 *
 * The fixtures are written by `crates/kernel/tests/drawing_fixture.rs`. The
 * model viewer shot needs the embed bundle (`pnpm build:viewer`). Every
 * pixel comes from the real UI: files are opened through the app's own file
 * input, and each view is reached by clicking and double-clicking.
 */

declare global {
  interface Window {
    __hew_test?: import('../../src/test/harness').HewTestHarness
  }
}

const fixture = (name: string): string => fileURLToPath(new URL(`../fixtures/${name}`, import.meta.url))

const OUT = process.env.HEW_SHOTS_DIR === undefined ? null : resolve(process.env.HEW_SHOTS_DIR)

/** The camera the fixture is saved with (see drawing_fixture.rs). */
const CAMERA = {
  position: { x: 4, y: -12, z: 17.5 },
  target: { x: 9.8, y: 4, z: 0 },
  up: { x: 0, y: 0, z: 1 },
  fovDeg: 45,
  near: 0.1,
  far: 1000,
}
/** A point on the Cutter block's -Y face, clear of its edges and their midpoints. */
const CUTTER_FACE = { x: 5.9, y: 2.6, z: 0.9 }

test.use({
  viewport: { width: 1280, height: 800 },
  deviceScaleFactor: 1,
  colorScheme: 'light',
})

test.beforeAll(() => {
  if (OUT === null) throw new Error('set HEW_SHOTS_DIR to the folder the pictures go in')
  mkdirSync(OUT, { recursive: true })
})

test.beforeEach(async ({ page }) => {
  // The printed page carries today's date; a fixed one keeps S5 comparable.
  await page.clock.setFixedTime(new Date('2026-01-15T12:00:00Z'))
  // Without the File System Access API the app opens files through a plain
  // file input, which Playwright can drive.
  await page.addInitScript(() => {
    const w = window as unknown as { showOpenFilePicker?: unknown; showSaveFilePicker?: unknown }
    delete w.showOpenFilePicker
    delete w.showSaveFilePicker
  })
})

/** Shoots until two pictures in a row are the same, and returns that one. */
async function stableShot(page: Page, take: () => Promise<Buffer>): Promise<Buffer> {
  let last = await take()
  for (let i = 0; i < 40; i++) {
    await settleFrame(page)
    await page.waitForTimeout(250)
    const next = await take()
    if (next.equals(last)) return next
    last = next
  }
  throw new Error('the picture never settled')
}

/** The drawing canvas alone: every other element is hidden for the shot. */
async function shootCanvas(page: Page, canvas: Locator, name: string): Promise<void> {
  const png = await stableShot(page, () =>
    canvas.screenshot({
      style: 'body * { visibility: hidden !important } canvas { visibility: visible !important }',
    }),
  )
  writeFileSync(join(OUT!, `${name}.png`), png)
}

const viewportCanvas = (page: Page): Locator => page.locator('canvas').first()

async function openEditor(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
}

async function menu(page: Page, top: string, item: string): Promise<void> {
  await page.getByTestId('menu-bar').getByRole('button', { name: top, exact: true }).click()
  await page.getByText(item, { exact: true }).click()
}

async function openFile(page: Page, name: string): Promise<void> {
  await openEditor(page)
  const chooser = page.waitForEvent('filechooser', { timeout: 15_000 })
  await menu(page, 'File', 'Open…')
  await (await chooser).setFiles(fixture(name))
  // The Outliner lists the file's placements once it is loaded.
  await expect(page.getByText('Alpha (Top)', { exact: true }).first()).toBeVisible({ timeout: 30_000 })
  await restPointer(page)
}

/** Park the pointer on the menu bar's far end, where nothing hovers. */
async function restPointer(page: Page): Promise<void> {
  await page.mouse.move(1270, 4)
  await settleFrame(page)
}

const outlinerRow = (page: Page, label: string): Locator =>
  page.getByText(label, { exact: true }).first().locator('xpath=..')

test('S1 as opened', async ({ page }) => {
  await openFile(page, 'drawings.hew')
  await shootCanvas(page, viewportCanvas(page), 'S1-as-opened')
})

test('S2 one instance hidden', async ({ page }) => {
  await openFile(page, 'drawings.hew')
  await outlinerRow(page, 'Beta (Top)').getByTitle('Hide', { exact: true }).click()
  await expect(outlinerRow(page, 'Beta (Top)').getByTitle('Show', { exact: true })).toBeVisible()
  await restPointer(page)
  await shootCanvas(page, viewportCanvas(page), 'S2-instance-hidden')
})

test('S3 one component open for editing', async ({ page }) => {
  await openFile(page, 'drawings.hew')
  await outlinerRow(page, 'Alpha (Top)').getByText('Alpha (Top)', { exact: true }).dblclick()
  await expect(outlinerEditingChips(page).first()).toBeVisible()
  await restPointer(page)
  await shootCanvas(page, viewportCanvas(page), 'S3-component-open')
})

test('S4 a section cut on', async ({ page }) => {
  await openFile(page, 'drawings.hew')
  const canvas = viewportCanvas(page)
  const box = (await canvas.boundingBox())!
  const vp = buildViewProjection(CAMERA, box.width / box.height)
  const at = worldToPagePixel(CUTTER_FACE, vp, { left: box.x, top: box.y, width: box.width, height: box.height })!
  const tools = page.getByRole('radiogroup', { name: 'Tools' })
  await tools.getByRole('radio', { name: 'Section Plane' }).click()
  await page.mouse.move(at.x, at.y)
  await settleFrame(page)
  await page.mouse.down()
  await page.mouse.up()
  // An upright cut through the drawings, not a level one above or on them.
  await expect
    .poll(() =>
      page.evaluate(() => {
        const s = window.__hew_test!.getSectionState()
        return s === null ? 'none' : `${s.active} ${Math.round(Math.abs(s.normal[1]))} ${s.origin[1].toFixed(3)}`
      }),
    )
    .toBe('true 1 2.600')
  // Back to Select, so no placement preview is drawn.
  await tools.getByRole('radio', { name: 'Select' }).click()
  await restPointer(page)
  await shootCanvas(page, canvas, 'S4-section-cut')
})

test('S5 line-art print preview', async ({ page }) => {
  await openFile(page, 'drawings.hew')
  await menu(page, 'File', 'Print…')
  const dialog = page.getByRole('dialog', { name: 'Print Layout' })
  await expect(dialog).toBeVisible()
  await dialog.getByTestId('print-style').getByRole('button', { name: 'Line art' }).click()
  await dialog.getByTestId('print-zoom').getByRole('button', { name: 'Fit' }).click()
  await expect(dialog).toHaveAttribute('data-summary', /1 page/)
  await restPointer(page)
  const preview = dialog.getByTestId('print-preview-page')
  await expect(preview).toBeVisible()
  const png = await stableShot(page, () => preview.screenshot())
  writeFileSync(join(OUT!, 'S5-print-line-art.png'), png)
})

test('S6 wireframe style', async ({ page }) => {
  await openFile(page, 'drawings.hew')
  await page.getByRole('button', { name: /^view$/i }).click()
  await page.getByText('Wireframe', { exact: true }).click()
  await page.keyboard.press('Escape')
  await restPointer(page)
  await shootCanvas(page, viewportCanvas(page), 'S6-wireframe')
})

test('S7 the same model 1 km from the origin', async ({ page }) => {
  await openFile(page, 'drawings-far.hew')
  await shootCanvas(page, viewportCanvas(page), 'S7-far-from-origin')
})

test('S8 in the model viewer', async ({ page }) => {
  const server = await startEmbedServer()
  try {
    // No view="saved": the viewer frames the model from its bounds.
    server.setMarkup('<hew-viewer src="/models/drawings.hew" style="width:1200px;height:700px"></hew-viewer>')
    await page.goto(`${server.origin}/page.html`)
    await page.locator('hew-viewer button.hewe-start').click()
    const root = page.locator('hew-viewer [data-hew-viewer-root]')
    await expect(root).toHaveAttribute('data-state', 'ready', { timeout: 30_000 })
    await restPointer(page)
    await shootCanvas(page, root.locator('canvas').first(), 'S8-model-viewer')
  } finally {
    await server.close()
  }
})

// Not compared with a baseline (judged by eye): a mirrored placement drew its
// fills and none of its lines under the renderer the baseline was taken with.
test('S10 a mirrored instance', async ({ page }) => {
  await openFile(page, 'drawings.hew')
  await outlinerRow(page, 'Gamma (Mid)').getByText('Gamma (Mid)', { exact: true }).click()
  await page.getByTestId('menu-bar').getByRole('button', { name: 'Object', exact: true }).click()
  await page.getByText('Flip Along', { exact: true }).click()
  await page.getByText('Red', { exact: true }).click()
  // Deselect, so no highlight is drawn over the mirrored lines.
  await page.keyboard.press('Escape')
  await restPointer(page)
  await shootCanvas(page, viewportCanvas(page), 'S10-mirrored-instance')
})

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true })

  test('S9 in Shop Mode', async ({ page }) => {
    await page.goto('/#shop')
    const chooser = page.waitForEvent('filechooser', { timeout: 15_000 })
    await page.getByRole('button', { name: /^open/i }).first().tap()
    await (await chooser).setFiles({
      name: 'drawings.hew',
      mimeType: 'application/octet-stream',
      buffer: readFileSync(fixture('drawings.hew')),
    })
    await expect(page.getByText('drawings', { exact: false }).first()).toBeVisible({ timeout: 30_000 })
    await settleFrame(page)
    await shootCanvas(page, viewportCanvas(page), 'S9-shop-mode')
  })
})
