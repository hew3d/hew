import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * A view farther than the mount-time dolly limit (50 m) must stay put. The
 * view limits are sized for a meter-scale model until something re-derives
 * them from the visible model (Zoom Extents, a standard view). Opening a
 * file that carries a saved camera does neither, so the first
 * `controls.update()` clamps the eye in toward the target: the saved view
 * comes back from somewhere else, and an orbit or wheel press over anything
 * farther than 50 m makes the eye leap toward it.
 */
async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
}

type V = [number, number, number]
const gap = (a: V, b: V) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])
const camera = (page: Page) => page.evaluate(() => window.__hew_test!.getCameraState())

test('a saved view farther than 50 m reopens where it was saved', async ({ page }) => {
  await setup(page)
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.drawBox([-5, -5, 0], [5, 5, 0], 6)
    h.drawBox([50, 50, 0], [60, 60, 0], 6)
    h.drawBox([-60, -60, 0], [-50, -50, 0], 6)
    h.zoomExtents()
  })
  await page.waitForTimeout(500)
  const saved = await camera(page)
  expect(gap(saved.eye, saved.target)).toBeGreaterThan(100)
  const bytes = await page.evaluate(() => window.__hew_test!.saveWithCameraState())

  await setup(page)
  await page.evaluate((b) => window.__hew_test!.load(b), bytes)
  await page.waitForTimeout(800)
  const reopened = await camera(page)
  expect(gap(reopened.eye, saved.eye)).toBeLessThan(0.01)
})

test('an orbit press over a surface farther than 50 m does not move the eye', async ({ page }) => {
  await setup(page)
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.drawBox([-1, -1, 0], [1, 1, 0], 1)
    h.drawBox([-40, 60, 0], [40, 61, 0], 30)
    h.setCamera({ position: [0, -12, 8], target: [0, 0, 8], up: [0, 0, 1], fovDeg: 45 })
  })
  await page.waitForTimeout(500)
  const box = (await page.locator('canvas').first().boundingBox())!
  const p = await page.evaluate(() => window.__hew_test!.worldToScreen([8, 60, 12]))
  expect(p.x).toBeGreaterThan(0)
  expect(p.x).toBeLessThan(box.width)
  expect(p.y).toBeGreaterThan(0)
  expect(p.y).toBeLessThan(box.height)
  const before = await camera(page)
  await page.mouse.move(box.x + p.x, box.y + p.y)
  await page.mouse.down({ button: 'middle' })
  await page.mouse.move(box.x + p.x + 1, box.y + p.y)
  await page.mouse.up({ button: 'middle' })
  await page.waitForTimeout(800)
  const after = await camera(page)
  // One pixel of orbit about a pivot 72 m away moves the eye well under 2 m.
  expect(gap(after.eye, before.eye)).toBeLessThan(2)
})
