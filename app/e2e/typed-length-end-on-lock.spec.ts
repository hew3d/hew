import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * S37 oracle: a typed length under an END-ON axis lock. In a Top view with
 * Parallel Projection, the blue (Z) lock points straight at the camera, so
 * the cursor says nothing about displacement. Driven with REAL pointer and
 * keyboard events: the Line tool must still draw the typed length along the
 * locked axis (it used to refuse with "Move the cursor to point the line,
 * then type the length."), and Move, which already takes its direction from
 * the lock, must keep moving by the typed length.
 */

const HINT_FRAGMENT = 'Move the cursor to point the line'

async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate(() => {
    const t = window.__hew_test!
    t.setGridVisible(false)
    t.setAxesVisible(false)
  })
}

/** Top view (straight down, screen-up = +Y), then Parallel Projection. */
async function topParallel(page: Page): Promise<void> {
  await page.evaluate(() => {
    const t = window.__hew_test!
    t.setCamera({ position: [0.2, 0.0, 4.3], target: [0.2, 0.0, 0], up: [0, 1, 0], fovDeg: 45 })
    if (t.getProjection() !== 'parallel') t.toggleProjection()
  })
  await page.waitForFunction(() => window.__hew_test!.getProjection() === 'parallel')
  await page.waitForTimeout(150)
}

/** All toast text on screen right now, joined (the refusal fades within seconds). */
async function toasts(page: Page): Promise<string> {
  return (await page.getByTestId('toast').allTextContents()).join(' | ')
}

async function pagePoint(page: Page, w: [number, number, number]): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function clickWorld(page: Page, w: [number, number, number]): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y)
  await page.mouse.down()
  await page.mouse.up()
}

async function moveToWorld(page: Page, w: [number, number, number]): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y, { steps: 4 })
}

const _ = 0
test.describe('typed length under an end-on blue lock (Top view, parallel projection)', () => {
  test('Line: type 500 + Enter over empty space draws a vertical segment of length 500 up from the anchor, no refusal toast', async ({ page }, info) => {
    await setup(page)
    await topParallel(page)

    await page.getByRole('radio', { name: 'Line' }).click()
    await clickWorld(page, [-1, 0.6, 0]) // first point, on the ground
    await page.keyboard.press('ArrowUp') // blue lock
    await moveToWorld(page, [-0.2, 1.3, 0]) // empty space
    await page.keyboard.type('500')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(100)
    await page.screenshot({ path: info.outputPath('line-after-enter.png') })

    expect(await toasts(page)).not.toContain(HINT_FRAGMENT)
    await expect.poll(() => page.evaluate(() => window.__hew_test!.getSketchIds().length)).toBe(1)
    const segs = await page.evaluate(() => {
      const t = window.__hew_test!
      return t.getSketchIds().flatMap((s) => t.getSketchSegmentsExact(s))
    })
    expect(segs).toHaveLength(1)
    const [ax, ay, az, bx, by, bz] = segs[0]
    expect(ax).toBeCloseTo(bx, 3)
    expect(ay).toBeCloseTo(by, 3)
    expect(Math.abs(bz - az)).toBeCloseTo(500, 3)
    expect(Math.min(az, bz)).toBeCloseTo(0, 3)
    expect(Math.max(az, bz)).toBeCloseTo(500, 3) // up, toward +Z
    expect(ax).toBeCloseTo(-1, 1)
    expect(ay).toBeCloseTo(0.6, 1)
  })

  test('Line: same flow with the cursor parked back over the anchor still draws the typed length', async ({ page }) => {
    await setup(page)
    await topParallel(page)

    await page.getByRole('radio', { name: 'Line' }).click()
    await clickWorld(page, [-1, 0.6, 0])
    await page.keyboard.press('ArrowUp')
    await moveToWorld(page, [-1, 0.6, 0]) // on the anchor
    await page.keyboard.type('500')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(100)

    expect(await toasts(page)).not.toContain(HINT_FRAGMENT)
    const segs = await page.evaluate(() => {
      const t = window.__hew_test!
      return t.getSketchIds().flatMap((s) => t.getSketchSegmentsExact(s))
    })
    expect(segs).toHaveLength(1)
    expect(Math.abs(segs[0][5] - segs[0][2])).toBeCloseTo(500, 3)
  })

  test('GUARD Move: type 500 + Enter over empty space moves the object +500 in Z', async ({ page }, info) => {
    await setup(page)
    const id = await page.evaluate(() => window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 0.5))
    await topParallel(page)

    await clickWorld(page, [0.5, 0.5, 0.5]) // select the box by its top face
    await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
    await page.keyboard.press('m')
    await clickWorld(page, [0.5, 0.5, 0.5]) // pick-up point on the top face
    await page.keyboard.press('ArrowUp') // blue lock
    await moveToWorld(page, [-1.5, 1.6, 0]) // empty space
    await page.keyboard.type('500')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(200)
    await page.screenshot({ path: info.outputPath('move-after-enter.png') })

    expect(await toasts(page)).not.toContain(HINT_FRAGMENT)
    const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), id)
    expect(b[2]).toBeCloseTo(500, 3)
    expect(b[5]).toBeCloseTo(500.5, 3)
    expect(b[0]).toBeCloseTo(0, 3)
    expect(b[1]).toBeCloseTo(0, 3)
  })
})
