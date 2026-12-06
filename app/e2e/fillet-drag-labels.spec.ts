import { test, expect, type Page, type TestInfo } from '@playwright/test'
import { settleFrame } from './helpers/render'
import { MULTI_CLICK_MS } from '../src/viewport/multiClick'
import { requiresPreview } from './helpers/preview'

// Drives a Preview feature: skipped in the production-shape run (e2e/helpers/preview.ts).
requiresPreview('fillet')

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * What the Fillet tool's labels say about a drag past the size limit and
 * about a chamfer opened after a reload, on a 2 m box, with real pointer
 * events. The box is two meters wide, so a drag far past the limit reads in
 * the thousands of millimeters.
 *
 * Set HEW_E2E_SHOTS to a directory to keep the screenshots there.
 */

type V3 = [number, number, number]

const CAMERA = { position: [7, -7, 6] as V3, target: [1, 1, 0.5] as V3, up: [0, 0, 1] as V3, fovDeg: 45 }
const SQRT2 = Math.SQRT2

async function setup(page: Page): Promise<string> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate((cam) => {
    window.__hew_test!.setLengthUnit('mm')
    window.__hew_test!.setCamera(cam)
  }, CAMERA)
  await page.waitForTimeout(100)
  return page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [2, 2, 0], 1))
}

async function moveToWorld(page: Page, w: V3): Promise<void> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  await page.mouse.move(box.x + p.x, box.y + p.y, { steps: 3 })
}

async function clickWorld(page: Page, w: V3): Promise<void> {
  await moveToWorld(page, w)
  await page.mouse.down()
  await page.mouse.up()
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  await settleFrame(page)
  const dir = process.env.HEW_E2E_SHOTS
  await page.screenshot({ path: dir ? `${dir}/${name}.png` : info.outputPath(`${name}.png`) })
}

/** The measurement box's text: its label and its value. */
const measurement = (page: Page): Promise<string> => page.getByTestId('measurement-box').innerText()

/** The limit in millimeters the status line names ("... limited to 999.9 mm ..."). */
async function limitMm(page: Page): Promise<number> {
  const text = await page.getByText('limited to', { exact: false }).first().innerText()
  const m = /limited to\s+(\d[\d,.]*)\s*mm/.exec(text)
  if (m === null) throw new Error(`no limit in the status line: ${text}`)
  return parseFloat(m[1].replace(/,/g, ''))
}

/** The value in millimeters the measurement box reads. */
async function readMm(page: Page): Promise<number> {
  const text = await measurement(page)
  const m = /(\d[\d,.]*)\s*mm/.exec(text)
  if (m === null) throw new Error(`no millimeter value in the measurement box: ${text}`)
  return parseFloat(m[1].replace(/,/g, ''))
}

const topBackHandle = (size: number): V3 => [1, 2 + size / SQRT2, 1 + size / SQRT2]

/** The middle of a blend's strip on the top front edge, `r` meters out. */
function bandAt(r: number): V3 {
  const a = (37.5 * Math.PI) / 180
  const rr = r * Math.cos((7.5 * Math.PI) / 180)
  return [1, r - rr * Math.cos(a), 1 - r + rr * Math.sin(a)]
}

test('Fillet: a new fillet dragged past its limit reads the size being built, then commits saying what limited it', async ({ page }, info) => {
  test.setTimeout(90_000)
  await setup(page)
  await page.keyboard.press('Shift+F')
  await clickWorld(page, [1, 1.97, 1])
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  // The pick arms at a tenth of the edge, 200 mm; its handle is out there.
  await moveToWorld(page, topBackHandle(0.2))
  await page.mouse.down()
  await moveToWorld(page, topBackHandle(1.6))
  await page.waitForTimeout(250)
  await expect(page.getByText('Radius limited to', { exact: false })).toBeVisible()
  // Held: the box reads the size being built (the limit the model shows), not
  // how far the pointer went. The handle label beside the grip is drawn on
  // the canvas, so it is checked in the screenshots, not as text.
  const limit = await limitMm(page)
  expect(limit, 'the limit is well under the 1600 mm drag').toBeLessThan(1400)
  const held = await readMm(page)
  await shot(page, info, 'new-drag-held')
  expect(held, 'while the handle is held').toBeCloseTo(limit, 0)
  await page.mouse.up()
  await page.waitForTimeout(250)
  expect(await readMm(page), 'after the handle is let go').toBeCloseTo(limit, 0)
  await shot(page, info, 'new-drag-released')
  // Click the handle again to finish: the status says what limited it.
  await clickWorld(page, topBackHandle(1.6))
  await page.waitForTimeout(250)
  await expect(page.getByText('Fits up to', { exact: false })).toBeVisible()
  await shot(page, info, 'new-drag-committed')
})

test('Fillet: a resize dragged past its limit reads the size being built, then commits saying what limited it', async ({ page }, info) => {
  test.setTimeout(90_000)
  const id = await setup(page)
  await page.evaluate((id) => window.__hew_test!.filletEdges(id, [[1, 0, 1]], '{"kind":"round","radius":0.2,"segments":6}'), id)
  await page.evaluate(() => window.__hew_test!.setCamera({ position: [8, -0.5, 1.5], target: [1, 0.5, 0.6], up: [0, 0, 1], fovDeg: 14 }))
  await settleFrame(page)
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, bandAt(0.2))
  await page.waitForTimeout(200)
  await expect(page.getByText('Click to resize this fillet', { exact: false })).toBeVisible()
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await page.mouse.down()
  await moveToWorld(page, [1, -1.2, 2.2])
  await page.waitForTimeout(250)
  await expect(page.getByText('limited to', { exact: false })).toBeVisible()
  const limit = await limitMm(page)
  expect(limit, 'the limit is well under the drag').toBeLessThan(1200)
  const held = await readMm(page)
  await shot(page, info, 'resize-drag-held')
  expect(held, 'while the handle is held').toBeCloseTo(limit, 0)
  await page.mouse.up()
  await page.waitForTimeout(250)
  expect(await readMm(page), 'after the handle is let go').toBeCloseTo(limit, 0)
  await shot(page, info, 'resize-drag-released')
  await page.mouse.click(930, 480)
  await page.waitForTimeout(300)
  await expect(page.getByText('Fits up to', { exact: false })).toBeVisible()
  await shot(page, info, 'resize-drag-committed')
})

test('Fillet: a chamfer opened after a reload is labeled as a chamfer', async ({ page }, info) => {
  test.setTimeout(90_000)
  const id = await setup(page)
  await page.evaluate((id) => window.__hew_test!.filletEdges(id, [[1, 0, 1]], '{"kind":"chamfer","setback_a":0.2,"setback_b":0.2}'), id)
  const bytes = await page.evaluate(() => window.__hew_test!.save())
  await page.evaluate((b) => window.__hew_test!.load(b), bytes)
  await page.waitForTimeout(300)
  await page.evaluate(() => window.__hew_test!.setCamera({ position: [8, -0.5, 1.5], target: [1, 0.5, 0.6], up: [0, 0, 1], fovDeg: 14 }))
  await settleFrame(page)
  await page.keyboard.press('Shift+F')
  await moveToWorld(page, [1, 0.1, 0.9])
  await page.waitForTimeout(250)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(250)
  await expect(page.getByText('Drag the handle or type a size', { exact: false })).toBeVisible()
  await shot(page, info, 'chamfer-after-reload')
  const box = page.getByTestId('measurement-box')
  await expect(box.getByText('Distance', { exact: true })).toBeVisible()
  await expect(box.getByText('Radius', { exact: true })).toHaveCount(0)
})
