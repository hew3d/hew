import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * S37 oracle (second round): the END-ON lock red state on SCALE and TAPE
 * MEASURE, driven with REAL mouse and key events in the Top view (Parallel
 * Projection), where the blue axis points straight at the camera.
 *
 * Scale: the +Z face grip carries the blue lock by itself. Over empty space it
 * is BLOCKED before the click (the reason in the status bar and in the cursor
 * hint). A click then does nothing: no toast, no history entry, no change, the
 * drag stays open (before, it silently closed). A typed factor still scales.
 * Pointing at a corner of other geometry is NOT blocked and scales to that
 * corner's height.
 *
 * Tape Measure: after the first click, ArrowUp locks the measurement to blue.
 * Over empty space it is BLOCKED (before, it read a bogus length, ~22 m, and a
 * click silently created two guides). A click then does nothing: no toast, no
 * history entry, no guide, the measurement stays open. A typed distance still
 * commits along the lock. Pointing at a corner of other geometry is NOT
 * blocked.
 *
 * Tests named GUARD describe behavior that held before and must stay so.
 * Tape uses the shared predicate (no band of its own), stated in
 * src/tools/TapeMeasureTool.endOnRed.wasm.test.ts.
 */

const REASON =
  'The pointer can’t set a length along this lock from here. Type one, point at something to match it, or use Orbit to change the view.'

type V3 = [number, number, number]

const TOP = { position: [0.2, 0.0, 4.3] as V3, target: [0.2, 0.0, 0] as V3, up: [0, 1, 0] as V3, fovDeg: 45 }
const GRIP: V3 = [0.5, 0.5, 0.5] // box A's +Z face grip
const BOX_A_TOP: V3 = [0.5, 0.5, 0.5]
const EMPTY: V3 = [-1.2, 1.4, 0]
const REF_CORNER: V3 = [1.3, 1, 1] // box B (x 1.3..2, y 1..1.8, z 0..1), 1 m up
const TAPE_FROM: V3 = [-1, 0.6, 0]
const TAPE_EMPTY: V3 = [-0.2, 1.3, 0]
/** Perspective: 28 degrees off the lock line seen from the camera (the kernel gives a real lock point here: not blocked). */
const PERSP_FAR: V3 = [-1.5, 1.5, 0]

async function setup(page: Page, perspective = false): Promise<{ boxA: string }> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  const boxA = await page.evaluate(
    ({ cam, perspective }) => {
      const t = window.__hew_test!
      t.setGridVisible(false)
      t.setAxesVisible(false)
      const a = t.drawBox([0, 0, 0], [1, 1, 0], 0.5)
      t.drawBox([1.3, 1, 0], [2, 1.8, 0], 1)
      t.setCamera(cam)
      if (!perspective && t.getProjection() !== 'parallel') t.toggleProjection()
      return a
    },
    { cam: TOP, perspective },
  )
  if (!perspective) await page.waitForFunction(() => window.__hew_test!.getProjection() === 'parallel')
  await page.waitForTimeout(200)
  return { boxA: boxA! }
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


const bounds = (page: Page, id: string): Promise<number[]> => page.evaluate((i) => window.__hew_test!.getObjectBounds(i), id)
const hashNow = (page: Page): Promise<unknown> => page.evaluate(() => window.__hew_test!.getModelStateHash())

/** Select box A, switch to Scale and grab its +Z grip (a real click on the grip). */
async function grabTopGrip(page: Page): Promise<void> {
  await clickWorld(page, BOX_A_TOP)
  await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
  await page.keyboard.press('s')
  await clickWorld(page, GRIP)
}

test.describe('end-on lock red state: Scale, Top view, +Z grip', () => {
  test('empty space is red with the reason; the click does nothing and the drag stays open; a typed factor scales', async ({ page }, info) => {
    const { boxA } = await setup(page)
    await grabTopGrip(page)
    await moveToWorld(page, EMPTY)
    await expectBlocked(page)
    await page.screenshot({ path: info.outputPath('scale-blocked.png') })

    const depth0 = await undoDepth(page)
    const hash0 = await hashNow(page)
    const b0 = await bounds(page, boxA)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await toasts(page)).toBe('')
    expect(await undoDepth(page)).toBe(depth0)
    expect(await hashNow(page)).toEqual(hash0)
    expect(await bounds(page, boxA)).toEqual(b0)
    await expectBlocked(page) // before the blocked state: the gesture silently closed

    await page.keyboard.type('2')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(200)
    expect(await toasts(page)).toBe('')
    expect(await undoDepth(page)).toBe(depth0 + 1)
    expect((await bounds(page, boxA))[5]).toBeCloseTo(2 * b0[5], 3)
  })

  test('GUARD: pointing at a corner of other geometry is NOT red and the click scales to its height', async ({ page }) => {
    const { boxA } = await setup(page)
    await grabTopGrip(page)
    await moveToWorld(page, REF_CORNER)
    await expectNotBlocked(page)
    const depth0 = await undoDepth(page)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await toasts(page)).toBe('')
    expect(await undoDepth(page)).toBe(depth0 + 1)
    expect((await bounds(page, boxA))[5]).toBeCloseTo(1, 2)
  })

  test('GUARD: a face grip in the screen plane (+X) is NOT red over empty space', async ({ page }) => {
    await setup(page)
    await clickWorld(page, BOX_A_TOP)
    await page.waitForFunction(() => window.__hew_test!.getSelection().length === 1)
    await page.keyboard.press('s')
    await clickWorld(page, [1, 0.5, 0.5]) // the +X face grip, in the top face's plane
    await moveToWorld(page, [-1.2, 0.5, 0.5])
    await expectNotBlocked(page)
  })

  test('GUARD: in a perspective view the +Z grip is NOT red away from the grip', async ({ page }) => {
    await setup(page, true)
    await grabTopGrip(page)
    await moveToWorld(page, EMPTY)
    await expectNotBlocked(page)
  })
})

test.describe('end-on lock red state: Tape Measure, Top view, blue lock', () => {
  test('empty space is red with the reason; the click does nothing and the measurement stays open; a typed distance commits along the lock', async ({ page }, info) => {
    await setup(page)
    await page.getByRole('radio', { name: 'Tape Measure' }).click()
    await clickWorld(page, TAPE_FROM)
    await page.keyboard.press('ArrowUp')
    await moveToWorld(page, TAPE_EMPTY)
    await expectBlocked(page)
    await page.screenshot({ path: info.outputPath('tape-blocked.png') })

    const depth0 = await undoDepth(page)
    const hash0 = await hashNow(page)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await toasts(page)).toBe('')
    expect(await undoDepth(page)).toBe(depth0) // before the blocked state: +2 (a line and a point guide at ~22 m)
    expect(await hashNow(page)).toEqual(hash0)
    await expectBlocked(page) // the measurement is still open

    await page.keyboard.type('5')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(200)
    expect(await toasts(page)).toBe('')
    expect(await undoDepth(page)).toBeGreaterThan(depth0)
    await expect(page.getByText(REASON)).toHaveCount(0) // the gesture is over
  })

  test('GUARD: a typed distance over empty space (no click first) commits along the lock', async ({ page }) => {
    await setup(page)
    await page.getByRole('radio', { name: 'Tape Measure' }).click()
    await clickWorld(page, TAPE_FROM)
    await page.keyboard.press('ArrowUp')
    await moveToWorld(page, TAPE_EMPTY)
    const depth0 = await undoDepth(page)
    await page.keyboard.type('5')
    await page.keyboard.press('Enter')
    await page.waitForTimeout(200)
    expect(await toasts(page)).toBe('')
    expect(await undoDepth(page)).toBeGreaterThan(depth0)
  })

  test('GUARD: pointing at a corner of other geometry is NOT red and the click reads its height', async ({ page }) => {
    await setup(page)
    await page.getByRole('radio', { name: 'Tape Measure' }).click()
    await clickWorld(page, TAPE_FROM)
    await page.keyboard.press('ArrowUp')
    await moveToWorld(page, REF_CORNER)
    await expectNotBlocked(page)
    await page.mouse.down()
    await page.mouse.up()
    await page.waitForTimeout(250)
    expect(await toasts(page)).toBe('')
    await expectNotBlocked(page)
  })

  test('GUARD: a non-end-on lock (red) is NOT red over empty space', async ({ page }) => {
    await setup(page)
    await page.getByRole('radio', { name: 'Tape Measure' }).click()
    await clickWorld(page, TAPE_FROM)
    await page.keyboard.press('ArrowRight')
    await moveToWorld(page, TAPE_EMPTY)
    await expectNotBlocked(page)
  })

  test('GUARD: no lock, empty space is NOT red', async ({ page }) => {
    await setup(page)
    await page.getByRole('radio', { name: 'Tape Measure' }).click()
    await clickWorld(page, TAPE_FROM)
    await moveToWorld(page, TAPE_EMPTY)
    await expectNotBlocked(page)
  })

  test('GUARD: in a perspective view the blue lock is NOT red away from the anchor', async ({ page }) => {
    await setup(page, true)
    await page.getByRole('radio', { name: 'Tape Measure' }).click()
    await clickWorld(page, TAPE_FROM)
    await page.keyboard.press('ArrowUp')
    await moveToWorld(page, PERSP_FAR)
    await expectNotBlocked(page)
  })
})
