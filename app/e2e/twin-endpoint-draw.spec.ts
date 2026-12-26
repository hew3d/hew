import { test, expect, type Page } from './helpers/pointer'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * A Line from a box's top corner to the midpoint of a top edge, then Esc,
 * leaves a partial twin (a detached sketch edge lying on the Object's edge)
 * whose endpoint sits exactly on the box edge's midpoint. A draw started from
 * that endpoint must still land on the top face at any sub-pixel cursor
 * position, as it does from a bare box. Companion to twin-edge-draw.spec.ts.
 *
 * Production-shape build, real pointer events (run with HEW_PREVIEW=0).
 */

type V3 = [number, number, number]

// A 2 m box on the ground at (1,1)-(3,3), 1 m high. Camera in front and above,
// steeply enough that the top face is the more camera-facing of the two
// faces meeting at the top front edge (so the ranked boundary pick, which
// prefers the most camera-facing face, answers the top face).
const CAMERA = {
  position: [2, -1.5, 7] as V3,
  target: [2, 1.5, 0.8] as V3,
  up: [0, 0, 1] as V3,
  fovDeg: 45,
}
const TOP_Z = 1
const FRONT_Y = 1

async function setup(page: Page): Promise<string> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  const box = await page.evaluate((cam) => {
    const h = window.__hew_test!
    h.setGridVisible(false)
    h.setAxesVisible(false)
    const id = h.drawBox([1, 1, 0], [3, 3, 0], 1)
    h.setCamera(cam)
    return id
  }, CAMERA)
  await page.waitForTimeout(250)
  return box
}

async function screenOf(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  return { x: box.x + p.x, y: box.y + p.y }
}

/** Hover world point `w`, shifted by (`dx`, `dy`) screen pixels (sub-pixel
 *  allowed), settle, then click. */
async function click(page: Page, w: V3, dx = 0, dy = 0): Promise<void> {
  const at = await screenOf(page, w)
  await page.mouse.move(at.x - 3, at.y + 2)
  await page.waitForTimeout(60)
  await page.mouse.move(at.x + dx, at.y + dy)
  await page.waitForTimeout(150)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(150)
}

async function chooseTool(page: Page, name: string): Promise<void> {
  await page.getByRole('radio', { name }).click()
  await page.waitForTimeout(100)
}

interface Drawn {
  sketches: number
  /** Every sketch segment endpoint's coordinates, rounded to 1 mm. */
  points: V3[]
  imprints: number
  error: string | null
}

async function drawn(page: Page, box: string): Promise<Drawn> {
  return page.evaluate((box) => {
    const h = window.__hew_test!
    const r = (v: number) => Math.round(v * 1000) / 1000
    const points: [number, number, number][] = []
    for (const id of h.getSketchIds()) {
      for (const s of h.getSketchSegmentsExact(id)) {
        points.push([r(s[0]), r(s[1]), r(s[2])], [r(s[3]), r(s[4]), r(s[5])])
      }
    }
    return {
      sketches: h.getSketchIds().length,
      points,
      imprints: h.getImprints(box).length,
      error: h.getLastError(),
    }
  }, box)
}

/** Line from the top front-left corner to the edge midpoint, then Esc: a
 *  partial twin whose endpoint is the edge midpoint (2, 1, 1). */
async function makePartialTwin(page: Page): Promise<void> {
  await chooseTool(page, 'Line')
  await click(page, [1, FRONT_Y, TOP_Z])
  await click(page, [2, FRONT_Y, TOP_Z])
  await page.keyboard.press('Escape')
  await page.waitForTimeout(150)
}

/** The draw landed on the top face: nothing left the top height (a ground
 *  landing puts points at z = 0), no new sketch row (the drawing went into
 *  the face), and the face took the new drawing (its imprint count or the
 *  point list grew). */
function expectOnTopFace(after: Drawn, twin: Drawn, what: string): void {
  const dump = JSON.stringify(after.points)
  for (const p of after.points) expect(p[2], `${what}: a point left the top face: ${dump}`).toBeCloseTo(TOP_Z, 3)
  // A ground landing is a new row at z = 0, caught above; a face landing is a
  // row (a line) or an imprint (a closed shape) at the top height.
  expect(after.points.length + after.imprints, `${what}: the face took nothing: ${dump}`).toBeGreaterThan(twin.points.length + twin.imprints)
}

/** Sub-pixel cursor offsets to each side of the edge. */
const OFFSETS = [-0.45, -0.2, 0, 0.2, 0.45]

test.describe('a draw from a partial twin endpoint on a box edge lands on the face', () => {
  test('the partial twin exists after the Line', async ({ page }) => {
    test.setTimeout(120_000)
    const box = await setup(page)
    await makePartialTwin(page)
    const twin = await drawn(page, box)
    expect(twin.sketches).toBe(1)
    expect(twin.points.length).toBe(2)
    expect(twin.error).toBeNull()
  })

  for (const dy of OFFSETS) {
    test(`Rectangle from the twin endpoint (the edge midpoint), dy ${dy}px`, async ({ page }) => {
      test.setTimeout(120_000)
      const box = await setup(page)
      await makePartialTwin(page)
      const twin = await drawn(page, box)
      expect(twin.sketches).toBe(1)

      await chooseTool(page, 'Rectangle')
      await click(page, [2, FRONT_Y, TOP_Z], 0, dy)
      await click(page, [2.7, 2, TOP_Z])
      await page.waitForTimeout(200)

      const after = await drawn(page, box)
      expect(after.error).toBeNull()
      expectOnTopFace(after, twin, `rectangle dy=${dy}`)
    })

    test(`Line from the twin endpoint (the edge midpoint) into the top face, dy ${dy}px`, async ({ page }) => {
      test.setTimeout(120_000)
      const box = await setup(page)
      await makePartialTwin(page)
      const twin = await drawn(page, box)
      expect(twin.sketches).toBe(1)

      await chooseTool(page, 'Line')
      await click(page, [2, FRONT_Y, TOP_Z], 0, dy)
      await click(page, [2, 2, TOP_Z])
      await page.keyboard.press('Escape')
      await page.waitForTimeout(200)

      const after = await drawn(page, box)
      expect(after.error).toBeNull()
      expectOnTopFace(after, twin, `line dy=${dy}`)
      const seg = after.points.some((p, i) => i % 2 === 0 && Math.abs(p[0] - 2) < 2e-3 && Math.abs(p[1] - 1) < 2e-3
        && Math.abs(after.points[i + 1][0] - 2) < 2e-3 && Math.abs(after.points[i + 1][1] - 2) < 2e-3)
      expect(seg, `the line from the midpoint into the face is missing: ${JSON.stringify(after.points)}`).toBe(true)
    })
  }

  test('control, bare box: a Rectangle from the edge midpoint lands on the top face', async ({ page }) => {
    test.setTimeout(120_000)
    const box = await setup(page)
    const before = await drawn(page, box)
    await chooseTool(page, 'Rectangle')
    await click(page, [2, FRONT_Y, TOP_Z], 0, 0.45)
    await click(page, [2.7, 2, TOP_Z])
    await page.waitForTimeout(200)
    expectOnTopFace(await drawn(page, box), before, 'rectangle (bare box)')
  })

  test('control, bare box: a Line from the edge midpoint lands on the top face', async ({ page }) => {
    test.setTimeout(120_000)
    const box = await setup(page)
    const before = await drawn(page, box)
    await chooseTool(page, 'Line')
    await click(page, [2, FRONT_Y, TOP_Z], 0, 0.45)
    await click(page, [2, 2, TOP_Z])
    await page.keyboard.press('Escape')
    await page.waitForTimeout(200)
    const after = await drawn(page, box)
    expect(after.error).toBeNull()
    expectOnTopFace(after, before, 'line (bare box)')
  })
})
