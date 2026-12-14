import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * S37 oracle: the END-ON lock red state, driven with REAL mouse and key
 * events in Top, Front and Right views (Parallel Projection), each with the
 * axis lock that points straight at the camera (blue, green, red).
 *
 * Approved behavior: with the lock end-on and the cursor over empty space the
 * tool is BLOCKED before the click: the reason is in the status bar and in
 * the cursor hint beside the pointer (and the cue is the blocked red; a
 * pixel probe cannot tell it from the other tints, so the words carry the
 * state here, as in touching-holes-blocked.spec.ts). A click then does
 * nothing: no toast, no history entry, no change, the gesture stays open. A
 * typed length still commits along the lock. Pointing at a reference
 * (an endpoint of other geometry; for Move also a face) is NOT blocked and
 * commits at the reference's station.
 *
 * Tests named GUARD describe behavior that held before the blocked state
 * existed and must stay so. Before it, the blocked click toasted (Line's
 * "same point") or silently reset (Move).
 *
 * Not asserted (no harness getter exists): the tool's internal blocked flag;
 * the reason on screen stands in for it.
 */

const REASON =
  'The pointer can’t set a length along this lock from here. Type one, point at something to match it, or use Orbit to change the view.'

type V3 = [number, number, number]
type Key = 'ArrowUp' | 'ArrowRight' | 'ArrowLeft'

interface View {
  name: string
  camera: { position: V3; target: V3; up: V3; fovDeg: number }
  endOnKey: Key
  /** An axis lock lying in the screen plane (not end-on) and its axis index. */
  sideKey: Key
  sideAxis: 0 | 1 | 2
  axis: 0 | 1 | 2
  /** Line: first point, and an empty-space hover. */
  lineFrom: V3
  lineEmpty: V3
  /** An endpoint of the reference box (x 1.3..2, y 1..1.8, z 0..1) and its station along the end-on axis. */
  refCorner: V3
  refStation: number
  /** Move: pick-up point on box A (x 0..1, y 0..1, z 0..0.5), an empty hover, a face of the reference box
   *  and the station of that face. */
  moveBase: V3
  moveEmpty: V3
  refFace: V3
}

const VIEWS: View[] = [
  {
    name: 'Top view, blue lock',
    camera: { position: [0.2, 0.0, 4.3], target: [0.2, 0.0, 0], up: [0, 1, 0], fovDeg: 45 },
    endOnKey: 'ArrowUp', sideKey: 'ArrowRight', sideAxis: 0, axis: 2,
    lineFrom: [-1, 0.6, 0], lineEmpty: [-0.2, 1.3, 0],
    refCorner: [1.3, 1, 1], refStation: 1,
    moveBase: [0.5, 0.5, 0.5], moveEmpty: [-1.2, 1.4, 0], refFace: [1.65, 1.4, 1],
  },
  {
    name: 'Front view (looking along +Y), green lock',
    camera: { position: [0.2, -4.3, 0.2], target: [0.2, 0, 0.2], up: [0, 0, 1], fovDeg: 45 },
    endOnKey: 'ArrowLeft', sideKey: 'ArrowRight', sideAxis: 0, axis: 1,
    lineFrom: [-1, 0, 0.6], lineEmpty: [-0.2, 0, 1.3],
    refCorner: [1.3, 1, 1], refStation: 1,
    moveBase: [0.5, 0, 0.25], moveEmpty: [-1.2, 0, 1.4], refFace: [1.65, 1, 0.5],
  },
  {
    name: 'Right view (looking along -X), red lock',
    camera: { position: [4.3, 0.2, 0.2], target: [0, 0.2, 0.2], up: [0, 0, 1], fovDeg: 45 },
    endOnKey: 'ArrowRight', sideKey: 'ArrowLeft', sideAxis: 1, axis: 0,
    lineFrom: [0, -1, 0.6], lineEmpty: [0, -0.2, 1.3],
    refCorner: [2, 1, 1], refStation: 2,
    moveBase: [1, 0.5, 0.25], moveEmpty: [1, -1.2, 1.4], refFace: [2, 1.4, 0.5],
  },
]

async function setup(page: Page, view: View, withReferenceBox: boolean): Promise<{ boxA: string | null }> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  const boxA = await page.evaluate(
    ({ cam, ref }) => {
      const t = window.__hew_test!
      t.setGridVisible(false)
      t.setAxesVisible(false)
      let a: string | null = null
      if (ref) {
        a = t.drawBox([0, 0, 0], [1, 1, 0], 0.5)
        t.drawBox([1.3, 1, 0], [2, 1.8, 0], 1)
      }
      t.setCamera(cam)
      if (t.getProjection() !== 'parallel') t.toggleProjection()
      return a
    },
    { cam: view.camera, ref: withReferenceBox },
  )
  await page.waitForFunction(() => window.__hew_test!.getProjection() === 'parallel')
  await page.waitForTimeout(200)
  return { boxA }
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

async function moveToWorld(page: Page, w: V3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y, { steps: 4 })
  await page.waitForTimeout(150)
}

async function toasts(page: Page): Promise<string> {
  return (await page.getByTestId('toast').allTextContents()).join(' | ')
}

const undoDepth = (page: Page): Promise<number> => page.evaluate(() => window.__hew_test!.getUndoDepth())

/** The reason is on screen (status bar). */
async function expectBlocked(page: Page): Promise<void> {
  await expect(page.getByText(REASON).first()).toBeVisible()
  // The cursor hint beside the pointer carries it too.
  await expect(page.getByTestId('inference-tip-hint').filter({ hasText: REASON }).first()).toBeVisible()
}

async function expectNotBlocked(page: Page): Promise<void> {
  await expect(page.getByText(REASON)).toHaveCount(0)
}

const sketchSegments = (page: Page): Promise<number[][]> =>
  page.evaluate(() => {
    const t = window.__hew_test!
    return t.getSketchIds().flatMap((s) => t.getSketchSegmentsExact(s))
  })

for (const view of VIEWS) {
  test.describe(`end-on lock red state: ${view.name}`, () => {
    test('Line: empty space is red with the reason; the click does nothing; a typed length commits along the lock', async ({ page }, info) => {
      await setup(page, view, false)
      await page.getByRole('radio', { name: 'Line' }).click()
      await clickWorld(page, view.lineFrom)
      await page.keyboard.press(view.endOnKey)
      await moveToWorld(page, view.lineEmpty)
      await expectBlocked(page)
      await page.screenshot({ path: info.outputPath('line-blocked.png') })

      const depth0 = await undoDepth(page)
      const hash0 = await page.evaluate(() => window.__hew_test!.getModelStateHash())
      await page.mouse.down()
      await page.mouse.up()
      await page.waitForTimeout(250)
      expect(await toasts(page)).toBe('') // no "That click landed on the last point" toast, none at all
      expect(await undoDepth(page)).toBe(depth0)
      expect(await page.evaluate(() => window.__hew_test!.getModelStateHash())).toBe(hash0)
      expect(await sketchSegments(page)).toHaveLength(0)
      await expectBlocked(page) // still blocked, the chain is still open

      await page.keyboard.type('500')
      await page.keyboard.press('Enter')
      await page.waitForTimeout(150)
      expect(await toasts(page)).toBe('')
      const segs = await sketchSegments(page)
      expect(segs).toHaveLength(1)
      const d = [segs[0][3] - segs[0][0], segs[0][4] - segs[0][1], segs[0][5] - segs[0][2]]
      expect(Math.abs(d[view.axis])).toBeCloseTo(500, 3)
      for (const i of [0, 1, 2].filter((i) => i !== view.axis)) expect(d[i]).toBeCloseTo(0, 3)
    })

    test('GUARD Line: typed length over empty space (no click first) commits along the lock', async ({ page }) => {
      await setup(page, view, false)
      await page.getByRole('radio', { name: 'Line' }).click()
      await clickWorld(page, view.lineFrom)
      await page.keyboard.press(view.endOnKey)
      await moveToWorld(page, view.lineEmpty)
      await page.keyboard.type('500')
      await page.keyboard.press('Enter')
      await page.waitForTimeout(150)
      const segs = await sketchSegments(page)
      expect(segs).toHaveLength(1)
      expect(Math.abs(segs[0][3 + view.axis] - segs[0][view.axis])).toBeCloseTo(500, 3)
    })

    test('GUARD Line: pointing at a corner of other geometry is NOT red and the click commits at its station', async ({ page }) => {
      await setup(page, view, true)
      await page.getByRole('radio', { name: 'Line' }).click()
      await clickWorld(page, view.lineFrom)
      await page.keyboard.press(view.endOnKey)
      await moveToWorld(page, view.refCorner)
      await expectNotBlocked(page)
      await page.mouse.down()
      await page.mouse.up()
      await page.waitForTimeout(250)
      expect(await toasts(page)).toBe('')
      const segs = await sketchSegments(page)
      expect(segs).toHaveLength(1)
      expect(segs[0][3 + view.axis]).toBeCloseTo(view.refStation, 2)
      for (const i of [0, 1, 2].filter((i) => i !== view.axis)) expect(segs[0][3 + i]).toBeCloseTo(segs[0][i], 3)
    })

    test('Move: empty space is red with the reason; the click does nothing and the gesture stays open; a typed length moves along the lock', async ({ page }, info) => {
      const { boxA } = await setup(page, view, true)
      await clickWorld(page, view.moveBase) // select box A by the face the view sees
      await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
      await page.keyboard.press('m')
      await clickWorld(page, view.moveBase) // pick-up point
      await page.keyboard.press(view.endOnKey)
      await moveToWorld(page, view.moveEmpty)
      await expectBlocked(page)
      await page.screenshot({ path: info.outputPath('move-blocked.png') })

      const depth0 = await undoDepth(page)
      const b0 = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA!)
      await page.mouse.down()
      await page.mouse.up()
      await page.waitForTimeout(250)
      expect(await toasts(page)).toBe('')
      expect(await undoDepth(page)).toBe(depth0)
      expect(await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA!)).toEqual(b0)
      await expectBlocked(page) // before the blocked state: the gesture silently reset

      await page.keyboard.type('500')
      await page.keyboard.press('Enter')
      await page.waitForTimeout(200)
      expect(await toasts(page)).toBe('')
      const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA!)
      expect(b[view.axis] - b0[view.axis]).toBeCloseTo(500, 3)
      for (const i of [0, 1, 2].filter((i) => i !== view.axis)) expect(b[i]).toBeCloseTo(b0[i], 3)
    })

    test('GUARD Move: pointing at a face of other geometry is NOT red and the click moves to its station', async ({ page }) => {
      const { boxA } = await setup(page, view, true)
      await clickWorld(page, view.moveBase)
      await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
      await page.keyboard.press('m')
      await clickWorld(page, view.moveBase)
      await page.keyboard.press(view.endOnKey)
      const b0 = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA!)
      await moveToWorld(page, view.refFace)
      await expectNotBlocked(page)
      await page.mouse.down()
      await page.mouse.up()
      await page.waitForTimeout(250)
      expect(await toasts(page)).toBe('')
      const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA!)
      expect(b[view.axis] - b0[view.axis]).toBeCloseTo(view.refStation - view.moveBase[view.axis], 2)
    })
  })
}

test.describe('end-on lock red state: guards outside the state', () => {
  const top = VIEWS[0]

  test('GUARD Line: a non-end-on lock (red in Top view) is NOT red; the click commits along it', async ({ page }) => {
    await setup(page, top, false)
    await page.getByRole('radio', { name: 'Line' }).click()
    await clickWorld(page, top.lineFrom)
    await page.keyboard.press(top.sideKey)
    await moveToWorld(page, [1.0, 1.3, 0])
    await expectNotBlocked(page)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await toasts(page)).toBe('')
    const segs = await sketchSegments(page)
    expect(segs).toHaveLength(1)
    expect(segs[0][4]).toBeCloseTo(segs[0][1], 3) // along X only
    expect(segs[0][3]).toBeCloseTo(1.0, 1)
  })

  test('GUARD Line: no lock, empty space is NOT red and the click commits to the cursor', async ({ page }) => {
    await setup(page, top, false)
    await page.getByRole('radio', { name: 'Line' }).click()
    await clickWorld(page, top.lineFrom)
    await moveToWorld(page, [1.0, 1.3, 0])
    await expectNotBlocked(page)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await toasts(page)).toBe('')
    expect(await sketchSegments(page)).toHaveLength(1)
  })

  test('GUARD Move: a non-end-on lock (red in Top view) is NOT red; the click moves along it', async ({ page }) => {
    const { boxA } = await setup(page, top, true)
    await clickWorld(page, top.moveBase)
    await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
    await page.keyboard.press('m')
    await clickWorld(page, top.moveBase)
    await page.keyboard.press(top.sideKey)
    const b0 = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA!)
    await moveToWorld(page, [-1.2, 1.4, 0])
    await expectNotBlocked(page)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await toasts(page)).toBe('')
    const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), boxA!)
    expect(b[0] - b0[0]).toBeLessThan(-1) // moved toward -X
    expect(b[1]).toBeCloseTo(b0[1], 3)
  })
})
