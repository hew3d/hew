import { test, expect, type Page } from '@playwright/test'
import {
  buildViewProjection,
  worldToPagePixel,
  type CameraParams,
  type Mat4,
} from './helpers/projectWorldToScreen'

/**
 * The reference edge (`app/src/tools/referenceEdge.ts`), driven with real
 * pointer events: during a move, resting on an edge for a second makes it
 * the reference; the move then snaps parallel to it, and a typed distance
 * runs along it. The reference goes with the gesture.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

const CAMERA: CameraParams = {
  position: { x: 3, y: -6, z: 9 },
  target: { x: 2.5, y: 1, z: 0 },
  up: { x: 0, y: 0, z: 1 },
  fovDeg: 50,
  near: 0.1,
  far: 1000,
}

interface Ctx {
  vp: Mat4
  rect: { left: number; top: number; width: number; height: number }
}

function px(ctx: Ctx, x: number, y: number, z: number): { x: number; y: number } {
  const p = worldToPagePixel({ x, y, z }, ctx.vp, ctx.rect)
  if (p === null) throw new Error(`world (${x},${y},${z}) does not project onto the canvas`)
  return p
}

async function ready(page: Page): Promise<Ctx> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate(
    (c) =>
      window.__hew_test!.setCamera({
        position: [c.position.x, c.position.y, c.position.z],
        target: [c.target.x, c.target.y, c.target.z],
        up: [c.up.x, c.up.y, c.up.z],
        fovDeg: c.fovDeg,
      }),
    CAMERA,
  )
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('viewport canvas has no bounding box')
  const rect = { left: box.x, top: box.y, width: box.width, height: box.height }
  return { vp: buildViewProjection(CAMERA, rect.width / rect.height), rect }
}

test('Move: an edge rested on for a second becomes the reference; the move runs parallel to it', async ({ page }) => {
  const ctx = await ready(page)
  const c = Math.cos(Math.PI / 6)
  const s = Math.sin(Math.PI / 6)
  const id = await page.evaluate(
    ([c, s]) => {
      const h = window.__hew_test!
      const b = h.drawBox([0, 0, 0], [1, 1, 0], 1)
      // A drawn line at 30° to red, well clear of the box.
      h.drawLineChain([[3, 0, 0], [3 + 3 * c, 3 * s, 0]])
      return b
    },
    [c, s],
  )

  await page.keyboard.press('m')
  await page.waitForTimeout(100)
  // Base point: the box's top corner nearest the camera.
  const corner = px(ctx, 1, 0, 1)
  await page.mouse.move(corner.x - 4, corner.y - 4)
  await page.mouse.move(corner.x, corner.y)
  await page.waitForTimeout(200)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(150)

  // Rest on the drawn line for more than a second.
  const mid = px(ctx, 3 + 1.5 * c, 1.5 * s, 0)
  await page.mouse.move(mid.x, mid.y, { steps: 6 })
  await page.waitForTimeout(1300)
  await expect(page.getByText(/magenta reference edge/)).toBeVisible()

  // Toward a point on the line through the base point along the edge (back
  // along it, where nothing else is under the cursor), then type the
  // distance: the box moves 2 m along the edge's direction.
  const aim = px(ctx, 1 - 1.5 * c, -1.5 * s, 1)
  await page.mouse.move(aim.x, aim.y, { steps: 8 })
  await page.waitForTimeout(150)
  await page.keyboard.type('2')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(250)

  const b = await page.evaluate((o) => window.__hew_test!.getObjectBounds(o), id)
  // [min x, min y, min z, ...]: the box started at the origin.
  expect(b[0]).toBeCloseTo(-2 * c, 4)
  expect(b[1]).toBeCloseTo(-2 * s, 4)
  expect(b[2]).toBeCloseTo(0, 6)
  // The gesture ended: the reference went with it.
  await expect(page.getByText(/magenta reference edge/)).toHaveCount(0)
})

test('Line on a face: an edge rested on for a second makes the segment run parallel to it', async ({ page }) => {
  const ctx = await ready(page)
  const c = Math.cos(Math.PI / 6)
  const s = Math.sin(Math.PI / 6)
  const before = await page.evaluate(
    ([c, s]) => {
      const h = window.__hew_test!
      // A box whose top face the line is drawn on, and a drawn line at 30°
      // to red on the ground beside it.
      h.drawBox([-1.5, -1.5, 0], [2, 1.6, 0], 1)
      h.drawLineChain([[3, 0, 0], [3 + 3 * c, 3 * s, 0]])
      return h.getSketchIds()
    },
    [c, s],
  )

  await page.keyboard.press('l')
  await page.waitForTimeout(100)
  const start = px(ctx, 0, 0, 1)
  await page.mouse.move(start.x - 3, start.y - 3)
  await page.mouse.move(start.x, start.y)
  await page.waitForTimeout(200)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(150)

  const mid = px(ctx, 3 + 1.5 * c, 1.5 * s, 0)
  await page.mouse.move(mid.x, mid.y, { steps: 6 })
  await page.waitForTimeout(1300)
  await expect(page.getByText(/magenta reference edge/)).toBeVisible()

  // Back onto the top face, a little off the parallel line: the click lands on it.
  const aim = px(ctx, 1.5 * c + 0.03, 1.5 * s - 0.02, 1)
  await page.mouse.move(aim.x, aim.y, { steps: 8 })
  await page.waitForTimeout(150)
  await expect(page.getByText('Parallel to Edge')).toBeVisible()
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(200)
  await page.keyboard.press('Escape')
  await page.waitForTimeout(150)

  const segs = await page.evaluate((b) => {
    const h = window.__hew_test!
    return h.getSketchIds().filter((id) => !b.includes(id)).flatMap((id) => h.getSketchSegmentsExact(id))
  }, before)
  expect(segs).toHaveLength(1)
  const [x0, y0, z0, x1, y1, z1] = segs[0]
  expect(z0).toBeCloseTo(1, 6)
  expect(z1).toBeCloseTo(1, 6)
  expect(Math.atan2(y1 - y0, x1 - x0)).toBeCloseTo(Math.PI / 6, 5)
})
