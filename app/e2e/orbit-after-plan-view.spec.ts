import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * A plan view stores `up = +Y` and is parallel, so reaching it rebuilds
 * OrbitControls while the camera's up is +Y. OrbitControls reads that axis
 * once, so an Iso (or Home, or any scene) that wrote +Z back afterwards left
 * every later orbit turning about +Y: a level left-right drag climbed and
 * swung the model instead of turning it about the vertical. Real pointer
 * events, middle button.
 */
async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
}

async function planThenIso(page: Page): Promise<void> {
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.setCamera({ position: [0, 0, 12], target: [0, 0, 0], up: [0, 1, 0], fovDeg: 35 })
    h.toggleProjection()
    // Back to an ordinary 3/4 view with world-up, the way Iso and Home do.
    h.toggleProjection()
    h.setCamera({ position: [6, -6, 5], target: [0, 0, 0], up: [0, 0, 1], fovDeg: 35 })
  })
}

async function dragLeftRight(page: Page): Promise<void> {
  const box = (await page.locator('canvas').first().boundingBox())!
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx + 150, cy)
  await page.mouse.down({ button: 'middle' })
  for (let i = 1; i <= 15; i++) await page.mouse.move(cx + 150 - i * 20, cy)
  await page.mouse.up({ button: 'middle' })
  await page.waitForTimeout(300)
}

test('a level drag turns about the vertical after a plan view and Iso', async ({ page }) => {
  await setup(page)
  await planThenIso(page)
  const before = await page.evaluate(() => window.__hew_test!.getCameraState())
  await dragLeftRight(page)
  const after = await page.evaluate(() => window.__hew_test!.getCameraState())

  // It really orbited ...
  expect(Math.hypot(after.eye[0] - before.eye[0], after.eye[1] - before.eye[1])).toBeGreaterThan(1)
  // ... without changing the eye's height or its distance from the vertical.
  expect(after.eye[2]).toBeCloseTo(before.eye[2], 3)
  expect(Math.hypot(after.eye[0], after.eye[1])).toBeCloseTo(Math.hypot(before.eye[0], before.eye[1]), 3)
  expect(after.up[2]).toBeCloseTo(1, 6)
})

test('orbiting out of a straight-down plan view keeps its heading, over the pole and back', async ({ page }) => {
  await setup(page)
  await page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [0, 0, 12], target: [0, 0, 0], up: [0, 1, 0], fovDeg: 35 }),
  )
  // North (+Y) is up the screen: a point north of the target projects higher.
  const expectNorthUp = async () => {
    const north = await page.evaluate(() => {
      const h = window.__hew_test!
      const n = h.worldToScreen([0, 1, 0])
      const s = h.worldToScreen([0, -1, 0])
      return { dx: n.x - s.x, dy: n.y - s.y }
    })
    // Straight up the screen: no spin.
    expect(north.dy).toBeLessThan(0)
    expect(Math.abs(north.dx)).toBeLessThan(Math.abs(north.dy) * 0.05)
  }
  await expectNorthUp()

  const box = (await page.locator('canvas').first().boundingBox())!
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  const drag = async (fromY: number, toY: number) => {
    await page.mouse.move(cx, fromY)
    await page.mouse.down({ button: 'middle' })
    for (let i = 1; i <= 8; i++) await page.mouse.move(cx, fromY + ((toY - fromY) * i) / 8)
    await page.mouse.up({ button: 'middle' })
    // Let any damping tail run out.
    await page.waitForFunction(
      () => {
        const w = window as unknown as { __lastEye?: number[] }
        const eye = window.__hew_test!.getCameraState().eye
        const still = w.__lastEye !== undefined && eye.every((v, i) => Math.abs(v - w.__lastEye![i]) < 1e-6)
        w.__lastEye = [...eye]
        return still
      },
      null,
      { polling: 200 },
    )
  }

  // A drag down carries the eye over the pole: the view is inverted on the
  // north side, with the same heading.
  await drag(cy, cy + 80)
  await expectNorthUp()
  const over = await page.evaluate(() => window.__hew_test!.getCameraState())
  expect(over.up[2]).toBeCloseTo(-1, 6)
  expect(over.eye[1]).toBeGreaterThan(1)

  // Dragging back, and a little further, returns to the south side upright.
  await drag(cy + 80, cy - 40)
  await expectNorthUp()
  const back = await page.evaluate(() => window.__hew_test!.getCameraState())
  expect(back.up[2]).toBeCloseTo(1, 6)
  expect(back.eye[1]).toBeLessThan(-1)
})

test('a wheel zoom does not touch a plan view', async ({ page }) => {
  await setup(page)
  await page.evaluate(() =>
    window.__hew_test!.setCamera({ position: [0, 0, 12], target: [0, 0, 0], up: [0, 1, 0], fovDeg: 35 }),
  )
  const box = (await page.locator('canvas').first().boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.wheel(0, -200)
  await page.waitForTimeout(300)
  const cam = await page.evaluate(() => window.__hew_test!.getCameraState())
  expect(cam.up[1]).toBeCloseTo(1, 6)
  expect(Math.hypot(cam.eye[0], cam.eye[1])).toBeLessThan(1e-6)
})
