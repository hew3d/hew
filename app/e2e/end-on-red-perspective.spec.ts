import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * S37 oracle (ruling ultra-b54c011e): the END-ON lock red state in a
 * PERSPECTIVE view, driven with REAL mouse and key events. The state applies
 * in every projection whenever the kernel answers the anchor for a held lock.
 *
 * The first point and the green (Y) lock are placed from a camera above the
 * scene. The camera then moves (the harness's setCamera, while the gesture
 * stays open) to an eye at the height of the anchor, looking along +X, and
 * the pointer rests at the canvas centre, so the pick ray is perpendicular to
 * the lock (the geometries of lock_fallback_pin_specs.rs):
 *   case 4  eye 2 mm from the lock line (within 1/1000 of the anchor
 *           distance): the kernel answers the anchor: RED.
 *   case 5  the whole lock line behind the eye: the anchor: RED.
 *   front   the lock line 5 m in front of the eye: the nearest lock point is
 *           in front: NOT red, and the click commits there.
 * Red means the reason in the status bar and the cursor hint, a click that
 * does nothing (no toast, no history entry, gesture still open), and a typed
 * length that still commits along the lock.
 *
 * Today (parallel-only red state) the red tests fail: nothing is blocked, the
 * Line click raises the "landed on the last point" toast and Move's click
 * silently resets the gesture.
 */

const REASON =
  'The pointer can’t set a length along this lock from here. Type one, point at something to match it, or use Orbit to change the view.'

type V3 = [number, number, number]

/** The anchor is the near-left corner (1, 10, 0) of the box [1,2]x[10,11], 0.5 tall. */
const ANCHOR: V3 = [1, 10, 0]
const FACE: V3 = [1.5, 10, 0.25] // the front face the high camera sees, to select the box
const HIGH = { position: [1.5, 6, 5] as V3, target: [1.5, 10.5, 0.25] as V3, up: [0, 0, 1] as V3, fovDeg: 45 }

const EYES: Record<string, { pose: V3; red: boolean }> = {
  'case 4: eye 2 mm from the lock line': { pose: [0.998, 0, 0], red: true },
  'case 5: lock line behind the eye': { pose: [6, 0, 0], red: true },
  'lock line in front of the eye': { pose: [-4, 0, 0], red: false },
}

async function setup(page: Page): Promise<string> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  const box = await page.evaluate(
    ({ cam }) => {
      const t = window.__hew_test!
      t.setGridVisible(false)
      t.setAxesVisible(false)
      const id = t.drawBox([1, 10, 0], [2, 11, 0], 0.5)
      t.setCamera(cam)
      return id
    },
    { cam: HIGH },
  )
  await page.waitForFunction(() => window.__hew_test!.getProjection() === 'perspective')
  await page.waitForTimeout(200)
  return box
}

async function pagePoint(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function clickWorld(page: Page, w: V3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x - 3, p.y + 2)
  await page.mouse.move(p.x, p.y, { steps: 3 })
  await page.mouse.down()
  await page.mouse.up()
}

/** Move the eye to `pose` looking along +X and rest the pointer at the canvas centre (pick ray along +X). */
async function eyeAt(page: Page, pose: V3): Promise<void> {
  await page.evaluate((p) => {
    window.__hew_test!.setCamera({ position: p, target: [p[0] + 1, p[1], p[2]], up: [0, 0, 1], fovDeg: 45 })
  }, pose)
  await page.waitForTimeout(250)
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const cx = box.x + box.width / 2
  const cy = box.y + box.height / 2
  await page.mouse.move(cx - 6, cy + 4)
  await page.mouse.move(cx, cy, { steps: 4 })
  await page.waitForTimeout(200)
}

async function toasts(page: Page): Promise<string> {
  return (await page.getByTestId('toast').allTextContents()).join(' | ')
}

const undoDepth = (page: Page): Promise<number> => page.evaluate(() => window.__hew_test!.getUndoDepth())
const sketchSegments = (page: Page): Promise<number[][]> =>
  page.evaluate(() => {
    const t = window.__hew_test!
    return t.getSketchIds().flatMap((s) => t.getSketchSegmentsExact(s))
  })

async function expectBlocked(page: Page): Promise<void> {
  await expect(page.getByText(REASON).first()).toBeVisible()
  await expect(page.getByTestId('inference-tip-hint').filter({ hasText: REASON }).first()).toBeVisible()
}
async function expectNotBlocked(page: Page): Promise<void> {
  await expect(page.getByText(REASON)).toHaveCount(0)
}

for (const [name, eye] of Object.entries(EYES)) {
  test.describe(`end-on lock red state, perspective: ${name}`, () => {
    if (eye.red) {
      test('Line: red with the reason; the click does nothing; a typed length commits along the lock', async ({ page }, info) => {
        await setup(page)
        await page.getByRole('radio', { name: 'Line' }).click()
        await clickWorld(page, ANCHOR)
        await page.keyboard.press('ArrowLeft') // green
        await eyeAt(page, eye.pose)
        await expectBlocked(page)
        await page.screenshot({ path: info.outputPath('line-blocked-perspective.png') })

        const depth0 = await undoDepth(page)
        const hash0 = await page.evaluate(() => window.__hew_test!.getModelStateHash())
        await page.mouse.down()
        await page.mouse.up()
        await page.waitForTimeout(250)
        expect(await toasts(page)).toBe('') // no "landed on the last point" toast, none at all
        expect(await undoDepth(page)).toBe(depth0)
        expect(await page.evaluate(() => window.__hew_test!.getModelStateHash())).toBe(hash0)
        expect(await sketchSegments(page)).toHaveLength(0)
        await expectBlocked(page) // the chain is still open

        await page.keyboard.type('500')
        await page.keyboard.press('Enter')
        await page.waitForTimeout(150)
        expect(await toasts(page)).toBe('')
        const segs = await sketchSegments(page)
        expect(segs).toHaveLength(1)
        expect(Math.abs(segs[0][4] - segs[0][1])).toBeCloseTo(500, 3)
        expect(segs[0][3]).toBeCloseTo(segs[0][0], 3)
        expect(segs[0][5]).toBeCloseTo(segs[0][2], 3)
      })

      test('Move: red with the reason; the click does nothing and the gesture stays open; a typed length moves along the lock', async ({ page }, info) => {
        const boxA = await setup(page)
        await clickWorld(page, FACE) // select the box
        await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
        await page.keyboard.press('m')
        await clickWorld(page, ANCHOR) // pick-up at the corner
        await page.keyboard.press('ArrowLeft')
        await eyeAt(page, eye.pose)
        await expectBlocked(page)
        await page.screenshot({ path: info.outputPath('move-blocked-perspective.png') })

        const depth0 = await undoDepth(page)
        const b0 = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA)
        await page.mouse.down()
        await page.mouse.up()
        await page.waitForTimeout(250)
        expect(await toasts(page)).toBe('')
        expect(await undoDepth(page)).toBe(depth0)
        expect(await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA)).toEqual(b0)
        await expectBlocked(page) // not a silent reset

        await page.keyboard.type('500')
        await page.keyboard.press('Enter')
        await page.waitForTimeout(200)
        expect(await toasts(page)).toBe('')
        const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA)
        expect(b[1] - b0[1]).toBeCloseTo(500, 3)
        expect(b[0]).toBeCloseTo(b0[0], 3)
        expect(b[2]).toBeCloseTo(b0[2], 3)
      })
    } else {
      test('Line: NOT red, and the click commits at the lock point in front of the eye', async ({ page }) => {
        await setup(page)
        await page.getByRole('radio', { name: 'Line' }).click()
        await clickWorld(page, ANCHOR)
        await page.keyboard.press('ArrowLeft')
        await eyeAt(page, eye.pose)
        await expectNotBlocked(page)
        await page.mouse.down()
        await page.mouse.up()
        await page.waitForTimeout(250)
        expect(await toasts(page)).toBe('')
        const segs = await sketchSegments(page)
        expect(segs).toHaveLength(1)
        expect(segs[0][3]).toBeCloseTo(1, 3)
        expect(segs[0][4]).toBeCloseTo(0, 2) // the nearest lock point (1, 0, 0)
        expect(segs[0][5]).toBeCloseTo(0, 3)
      })
    }
  })
}
