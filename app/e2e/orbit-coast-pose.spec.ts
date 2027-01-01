import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * A programmatic pose applied while an orbit is still coasting stands
 * exactly: the coast is dropped, so it neither moves the new pose nor
 * carries it over a pole. The pose is applied from the drag's own
 * `pointerup`, before a frame can spend the pending turn. The drag is
 * diagonal so that a surviving coast shows as drift even at the pole margin.
 */
async function setup(page: Page): Promise<void> {
  await page.addInitScript(() => localStorage.setItem('hew.settings.smoothCamera', 'true'))
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
  await page.evaluate(() => {
    const t = window.__hew_test!
    t.drawBox([0, 0, 0], [1, 1, 0], 1)
    t.setCamera({ position: [4, -3, 3], target: [0, 0, 0] })
  })
}

const POSES = ['toward-the-pole', 'zoom-extents', 'standard-view', 'camera-state', 'world-bounds'] as const
type Programmatic = (typeof POSES)[number]

async function flickThenPose(page: Page, how: Programmatic) {
  await page.evaluate((kind) => {
    window.addEventListener(
      'pointerup',
      () => {
        const t = window.__hew_test!
        if (kind === 'toward-the-pole') {
          // The Top view's own eye: exactly on the margin.
          t.setCamera({ position: [0, -0.006, 6], target: [0, 0, 0] })
        } else if (kind === 'zoom-extents') {
          t.zoomExtents()
        } else if (kind === 'standard-view') {
          t.setStandardView('top')
        } else if (kind === 'camera-state') {
          t.applyCameraState({ projection: 'perspective', fovDeg: 45, eye: [0, -0.006, 6], target: [0, 0, 0], up: [0, 0, 1] })
        } else {
          t.zoomToWorldBounds([0, 0, 0], [2, 2, 2])
        }
        ;(window as unknown as { __posed: unknown }).__posed = t.getCameraState()
      },
      { once: true },
    )
  }, how)

  const box = (await page.locator('canvas').first().boundingBox())!
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx, cy)
  await page.mouse.down({ button: 'middle' })
  await page.mouse.move(cx + 120, cy + 200)
  await page.mouse.up({ button: 'middle' })
  await page.waitForTimeout(600)

  return page.evaluate(() => ({
    posed: (window as unknown as { __posed: { eye: number[]; up: number[] } }).__posed,
    settled: window.__hew_test!.getCameraState(),
  }))
}

for (const how of POSES) {
  test(`a coast pending at a programmatic pose is dropped (${how})`, async ({ page }) => {
    await setup(page)
    const { posed, settled } = await flickThenPose(page, how)
    for (let i = 0; i < 3; i++) expect(settled.eye[i]).toBeCloseTo(posed.eye[i], 4)
    expect(settled.up[2]).toBeCloseTo(posed.up[2], 6)
    if (how === 'toward-the-pole') expect(settled.up[2]).toBeCloseTo(1, 6)
  })
}

test('turning coasting off during a coast leaves the camera where it is', async ({ page }) => {
  await setup(page)
  await page.evaluate(() => {
    window.addEventListener(
      'pointerup',
      () => {
        ;(window as unknown as { __posed: unknown }).__posed = window.__hew_test!.getCameraState()
        // As the change arrives from the Settings window.
        localStorage.setItem('hew.settings.smoothCamera', 'false')
        window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.smoothCamera', newValue: 'false' }))
      },
      { once: true },
    )
  })
  const box = (await page.locator('canvas').first().boundingBox())!
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx, cy)
  await page.mouse.down({ button: 'middle' })
  await page.mouse.move(cx + 120, cy + 100)
  await page.mouse.up({ button: 'middle' })
  await page.waitForTimeout(600)
  const { posed, settled } = await page.evaluate(() => ({
    posed: (window as unknown as { __posed: { eye: number[] } }).__posed,
    settled: window.__hew_test!.getCameraState(),
  }))
  for (let i = 0; i < 3; i++) expect(settled.eye[i]).toBeCloseTo(posed.eye[i], 4)
})
