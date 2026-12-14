import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * Two circles that touch at one point on a box's top (imprinted, so the top
 * face is a region whose two holes touch at (0.9, 1)). The Offset tool refuses
 * such a face in the kernel at every distance; it shows that BEFORE the click:
 * once the pointer moves after the pick, the reason is in the status line and
 * the ghost is red, and the click commits nothing (no toast, no history
 * entry, no model change). A face without touching holes offsets as before.
 *
 * Driven with REAL mouse events; only the scene is built through the harness.
 * Words carry the state here (the red itself is covered by the tool's unit
 * specs, since the cue shares a 3D overlay with other tints).
 */

const CAMERA = {
  position: [1, -3.6, 3.4] as [number, number, number],
  target: [1, 1, 0.6] as [number, number, number],
  up: [0, 0, 1] as [number, number, number],
  fovDeg: 45,
}

const REASON =
  'Offset can’t be used on a face where two holes touch at a point. Move one hole away first.'

type V3 = [number, number, number]

async function setup(page: Page, touching: boolean): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate(
    ({ cam, touching }) => {
      const h = window.__hew_test!
      const box = h.drawBox([0, 0, 0], [2, 2, 0], 1)
      const topAt = (x: number, y: number) => h.pickFace([x, y, 5], [0, 0, -1])!
      // Two 24-gon circles of radius 0.3; centers 0.6 apart touch at (0.9, 1),
      // 0.9 apart leave a gap.
      h.imprintCircleOnFace(box, topAt(1.9, 1.9).face, [0.6, 1, 1], 0.3, 24)
      h.imprintCircleOnFace(box, topAt(1.9, 1.9).face, [touching ? 1.2 : 1.5, 1, 1], 0.3, 24)
      h.setCamera(cam)
    },
    { cam: CAMERA, touching },
  )
  await page.waitForTimeout(250)
}

async function pagePoint(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function moveTo(page: Page, w: V3, steps = 10): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y, { steps })
  await page.waitForTimeout(150)
}

async function pickOffset(page: Page): Promise<void> {
  await page.getByRole('radiogroup', { name: 'Tools' }).getByRole('radio', { name: 'Offset' }).click()
}

const ON_FACE: V3 = [1.7, 1.7, 1] // on the top face, clear of both circles
const INWARD: V3 = [1.92, 1.5, 1] // 0.08 inside the right edge: a small inward offset the separated circles absorb

test.describe('Offset on a face whose holes touch is blocked before the click', () => {
  test('after the pick, moving shows the reason; the click commits nothing', async ({ page }) => {
    await setup(page, true)
    await pickOffset(page)
    const h = () => page.evaluate(() => ({
      depth: window.__hew_test!.getUndoDepth(),
      ids: window.__hew_test!.getObjectIds(),
      hash: window.__hew_test!.getModelStateHash(),
    }))
    const before = await h()

    await moveTo(page, ON_FACE)
    await page.mouse.down()
    await page.mouse.up()
    await moveTo(page, INWARD)
    await expect(page.getByText(REASON).first()).toBeVisible()

    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await h()).toEqual(before)
    // No refusal toast after the click (today's words for this refusal).
    await expect(page.getByText(/touches another shape at a point/)).toHaveCount(0)
    await expect(page.getByText(REASON).first()).toBeVisible()

    // Escape clears the red.
    await page.keyboard.press('Escape')
    await expect(page.getByText(REASON)).toHaveCount(0)
  })

  test('a face with separated circles is not blocked and offsets', async ({ page }) => {
    await setup(page, false)
    await pickOffset(page)
    const depth0 = await page.evaluate(() => window.__hew_test!.getUndoDepth())
    await moveTo(page, ON_FACE)
    await page.mouse.down()
    await page.mouse.up()
    await moveTo(page, INWARD)
    await expect(page.getByText(REASON)).toHaveCount(0)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await page.evaluate(() => window.__hew_test!.getUndoDepth())).toBe(depth0 + 1)
  })
})
