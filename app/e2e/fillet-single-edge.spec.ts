import { test, expect, type Page, type TestInfo } from './helpers/pointer'
import { settleFrame } from './helpers/render'
import { MULTI_CLICK_MS } from '../src/viewport/multiClick'
import { requiresPreview } from './helpers/preview'

// Drives a Preview feature: skipped in the production-shape run (e2e/helpers/preview.ts).
requiresPreview('fillet')

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * Rounding single base edges of a boss: a 60 mm square plate 4 mm thick with
 * a 20 mm square boss 5 mm tall in its middle, drawn with the Rectangle and
 * Push/Pull tools, then rounded with the Fillet tool by real pointer and
 * keyboard events. The harness only places guide points to click on, sets the
 * camera, and reads back the model.
 *
 * The checks are on the built solid: its exact vertex set at each rounded
 * end, and its volume against the section area of the faceted round times the
 * edge length, plus the volume under both profiles at a corner.
 *
 * Set HEW_E2E_SHOTS to a directory to keep the screenshots there.
 */

type V3 = [number, number, number]

/** Millimeters to the meters the harness speaks. */
const m = (x: number, y: number, z: number): V3 => [x / 1000, y / 1000, z / 1000]

const SEGMENTS = 6
const EDGE = 20

/** The faceted quarter-round of radius `r` as (distance out from the wall,
 *  height above the plate), from the plate rail to the wall rail. */
function profile(r: number): Array<[number, number]> {
  return Array.from({ length: SEGMENTS + 1 }, (_, i) => {
    const t = (i * Math.PI) / 2 / SEGMENTS
    return [r - r * Math.sin(t), r - r * Math.cos(t)]
  })
}

/** Section area a concave round of radius `r` adds. */
const section = (r: number): number => r * r * (1 - (SEGMENTS / 2) * Math.sin(Math.PI / 2 / SEGMENTS))

/** Height of the faceted round of radius `r` at distance `w` from its wall.
 *  The profile is symmetric, so this is also the distance at height `w`. */
function heightAt(r: number, w: number): number {
  if (w >= r) return 0
  const p = profile(r)
  for (let i = 0; i < SEGMENTS; i++) {
    const [a, b] = [p[i], p[i + 1]]
    if (w <= a[0] && w >= b[0]) return b[1] + ((w - b[0]) / (a[0] - b[0])) * (a[1] - b[1])
  }
  return 0
}

/** Volume added in the square past a boss corner where rounds of radius `r1`
 *  and `r2` meet: everything under both profiles. */
function cornerVolume(r1: number, r2: number): number {
  const top = Math.min(r1, r2)
  const n = 100_000
  let sum = 0
  for (let i = 0; i < n; i++) {
    const h = ((i + 0.5) * top) / n
    sum += heightAt(r1, h) * heightAt(r2, h)
  }
  return (sum * top) / n
}

// The four base edges in order round the boss, each with a point to click just
// out on the plate from its middle and a camera looking at it from outside.
const EDGES = {
  front: { at: m(0, -10.15, 4), eye: m(25, -55, 55) },
  right: { at: m(10.15, 0, 4), eye: m(55, 25, 55) },
  back: { at: m(0, 10.15, 4), eye: m(-25, 55, 55) },
  left: { at: m(-10.15, 0, 4), eye: m(-55, -25, 55) },
} as const
type EdgeName = keyof typeof EDGES

async function look(page: Page, position: V3, target: V3 = m(0, 0, 4), fovDeg = 40): Promise<void> {
  await page.evaluate((pose) => window.__hew_test!.setCamera(pose), {
    position,
    target,
    up: [0, 0, 1] as V3,
    fovDeg,
  })
  // `setCamera` leaves the matrices stale until the next frame, and
  // `worldToScreen` projects through them.
  await settleFrame(page)
}

async function pagePoint(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

async function moveToWorld(page: Page, w: V3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y, { steps: 3 })
  await page.waitForTimeout(150)
}

async function clickWorld(page: Page, w: V3): Promise<void> {
  // Clear of the double-click window, so each click is a click of its own.
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await moveToWorld(page, w)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(150)
}

async function typeEnter(page: Page, text: string): Promise<void> {
  await page.keyboard.type(text)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(250)
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  // Off the canvas, so no hover highlight or snap cue covers the geometry.
  await page.mouse.move(1100, 200)
  await settleFrame(page)
  const dir = process.env.HEW_E2E_SHOTS
  await page.screenshot({ path: dir ? `${dir}/${name}.png` : info.outputPath(`${name}.png`) })
}

const hash = (page: Page): Promise<string> => page.evaluate(() => window.__hew_test!.getModelStateHash())
const volume = async (page: Page, id: string): Promise<number> =>
  (await page.evaluate((id) => window.__hew_test!.getObjectVolume(id), id)) * 1e9
const solid = (page: Page, id: string) => page.evaluate((id) => window.__hew_test!.isObjectSolid(id), id)

/** The object's vertices in millimeters. */
async function vertices(page: Page, id: string): Promise<V3[]> {
  const v = await page.evaluate((id) => window.__hew_test!.getObjectVertices(id), id)
  return v.map((p) => [p[0] * 1000, p[1] * 1000, p[2] * 1000])
}

/** Blends as `kind size-in-mm intact`, smallest first. */
async function blends(page: Page, id: string): Promise<string[]> {
  const rows = await page.evaluate((id) => window.__hew_test!.blendFeatures(id), id)
  return rows
    .map((r) => `${r.kind} ${r.size === null ? 'none' : +(r.size * 1000).toFixed(6)} ${r.intact ? 'intact' : 'broken'}`)
    .sort()
}

const near = (a: V3, b: V3): boolean => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) < 2e-3
const has = (set: V3[], p: V3): boolean => set.some((q) => near(p, q))
const show = (set: V3[]): string => set.map((p) => `(${p.map((c) => +c.toFixed(4)).join(', ')})`).join(' ')

function expectSameVertices(actual: V3[], expected: V3[], what: string): void {
  const missing = expected.filter((p) => !has(actual, p))
  const extra = actual.filter((p) => !has(expected, p))
  expect({ missing: show(missing), extra: show(extra) }, what).toEqual({ missing: '', extra: '' })
}

/** A fresh document in millimeters holding the plate and boss, as one solid. */
async function drawBossOnPlate(page: Page): Promise<string> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate(() => window.__hew_test!.setLengthUnit('mm'))

  const rectangle = async (z: number, half: number): Promise<void> => {
    await page.evaluate(
      ([a, b]) => {
        window.__hew_test!.addGuidePoint(...a)
        window.__hew_test!.addGuidePoint(...b)
      },
      [m(-half, -half, z), m(half, half, z)] as const,
    )
    await look(page, m(0, -45, 130), m(0, 0, 0), 45)
    await page.keyboard.press('r')
    await clickWorld(page, m(-half, -half, z))
    await clickWorld(page, m(half, half, z))
    await page.evaluate(() => window.__hew_test!.deleteAllGuides())
    await settleFrame(page)
  }
  const pushUp = async (on: V3, distance: string): Promise<void> => {
    await page.keyboard.press('p')
    await clickWorld(page, on)
    // Head upward so the typed distance goes out of the face.
    await moveToWorld(page, [on[0], on[1], on[2] + 0.008])
    await typeEnter(page, distance)
  }

  await rectangle(0, 30)
  await pushUp(m(5, 5, 0), '4')
  await rectangle(4, 10)
  await pushUp(m(3, 3, 4), '5')
  await page.keyboard.press(' ')

  const ids = await page.evaluate(() => window.__hew_test!.getObjectIds())
  expect(ids).toHaveLength(1)
  const id = ids[0]
  expect(await volume(page, id)).toBeCloseTo(60 * 60 * 4 + 20 * 20 * 5, 2)
  const expected: V3[] = []
  for (const [half, zs] of [[30, [0, 4]], [10, [4, 9]]] as const) {
    for (const x of [-half, half]) for (const y of [-half, half]) for (const z of zs) expected.push([x, y, z])
  }
  expectSameVertices(await vertices(page, id), expected, 'the drawn plate and boss')
  return id
}

/** With the Fillet tool already active: click one base edge, type, Enter. */
async function roundEdge(page: Page, edge: EdgeName, size: string): Promise<void> {
  await look(page, EDGES[edge].eye)
  await clickWorld(page, EDGES[edge].at)
  await typeEnter(page, size)
}

/** The front base edge rounded alone at `r`: the whole solid. The round runs
 *  wall to wall, each end a flat outline in the neighboring wall's plane, and
 *  the old corner vertex is gone. */
async function expectFrontRound(page: Page, id: string, plain: V3[], r: number): Promise<void> {
  expect(await blends(page, id)).toEqual([`fillet ${r} intact`])
  expect(await solid(page, id)).toBe(true)
  const corners: V3[] = [[-10, -10, 4], [10, -10, 4]]
  const expected = plain.filter((p) => !has(corners, p))
  for (const x of [-10, 10]) for (const [w, h] of profile(r)) expected.push([x, -10 - w, 4 + h])
  expectSameVertices(await vertices(page, id), expected, `one base edge at ${r} mm`)
  expect((await volume(page, id)) - 16400).toBeCloseTo(section(r) * EDGE, 3)
}

/** Close views of the four boss corners, with the Select tool active so no
 *  blend highlight covers them. Leaves Select active. */
async function cornerShots(page: Page, info: TestInfo, prefix: string): Promise<void> {
  await page.keyboard.press(' ')
  for (const [name, sx, sy] of [['front-right', 1, -1], ['back-right', 1, 1], ['back-left', -1, 1], ['front-left', -1, -1]] as const) {
    await look(page, m(sx * 28, sy * 22, 22), m(sx * 10, sy * 10, 4.5), 28)
    await shot(page, info, `${prefix}-${name}`)
  }
}

test('Fillet: one base edge of a boss rounds at 1 mm, then after Undo at 0.2 and 3 mm', async ({ page }, info) => {
  test.setTimeout(120_000)
  const id = await drawBossOnPlate(page)
  const plain = await vertices(page, id)
  const sharp = await hash(page)

  await page.keyboard.press('Shift+F')
  await roundEdge(page, 'front', '1')
  await shot(page, info, 'single-1mm')
  await expectFrontRound(page, id, plain, 1)
  await cornerShots(page, info, 'single-1mm')

  for (const [typed, r] of [['0.2', 0.2], ['3', 3]] as const) {
    await page.keyboard.press('ControlOrMeta+z')
    await expect.poll(() => hash(page), { message: 'Undo returns the sharp boss' }).toBe(sharp)
    await page.keyboard.press('Shift+F')
    await roundEdge(page, 'front', typed)
    await shot(page, info, `single-${typed}mm`)
    await expectFrontRound(page, id, plain, r)
  }
})

test('Fillet: the four base edges of a boss round one at a time into one mitered round', async ({ page }, info) => {
  test.setTimeout(120_000)
  const id = await drawBossOnPlate(page)
  const plain = await vertices(page, id)

  await page.keyboard.press('Shift+F')
  await roundEdge(page, 'front', '1')
  await expectFrontRound(page, id, plain, 1)

  let before = await volume(page, id)
  for (const edge of ['right', 'back', 'left'] as const) {
    await roundEdge(page, edge, '1')
    await shot(page, info, `four-after-${edge}`)
    expect(await blends(page, id), `after the ${edge} edge`).toEqual(['fillet 1 intact'])
    expect(await solid(page, id)).toBe(true)
    const now = await volume(page, id)
    expect(now - before, `the ${edge} edge added material`).toBeGreaterThan(section(1) * EDGE * 0.9)
    before = now
  }

  // One continuous round with a 45 degree miter at each corner: the whole
  // solid is the plate, the boss top, and one profile on each corner diagonal.
  const sharpCorners: V3[] = [[-10, -10, 4], [10, -10, 4], [10, 10, 4], [-10, 10, 4]]
  const expected = plain.filter((p) => !has(sharpCorners, p))
  for (const sx of [-1, 1]) {
    for (const sy of [-1, 1]) {
      for (const [w, h] of profile(1)) expected.push([sx * (10 + w), sy * (10 + w), 4 + h])
    }
  }
  expectSameVertices(await vertices(page, id), expected, 'four base edges one at a time')
  expect((await volume(page, id)) - 16400).toBeCloseTo(4 * section(1) * EDGE + 4 * cornerVolume(1, 1), 3)
  await cornerShots(page, info, 'four')
  await look(page, m(0, -5, 90), m(0, 0, 4), 30)
  await shot(page, info, 'four-top')
})

/** A boss corner as seen from itself: `u` out past the wall of the second
 *  edge, `w` out past the wall of the first, `h` above the plate. */
function cornerPoints(all: V3[], map: (p: V3) => V3): V3[] {
  return all
    .map(map)
    .filter(([u, w, h]) => u > -5 && w > -5 && u < 5 && w < 5 && h > -1e-3 && h < 4)
}

/** Rounds of 1 mm and 0.5 mm meeting: the larger ends flat above the smaller,
 *  and the two surfaces meet along a crease. */
function expectUnequalCorner(corner: V3[], what: string): void {
  // `u`, `w`, `h` with the 1 mm round running along the wall `w` is measured
  // from, so its end is in the plane u = 0.
  const flat = corner.filter(([u]) => Math.abs(u) < 2e-3)
  expect(has(flat, [0, 0, 1]), `${what}: the larger round's wall rail reaches the corner: ${show(corner)}`).toBe(true)
  // The remaining flat end stands on the smaller round's wall rail height.
  const foot = flat.filter(([, w, h]) => w > 0.05 && Math.abs(h - 0.5) < 2e-3)
  expect(foot.length, `${what}: the flat end stops at 0.5 mm height: ${show(corner)}`).toBeGreaterThan(0)
  expect(
    flat.filter(([, w, h]) => w > 2e-3 && h < 0.5 - 2e-3),
    `${what}: nothing of the flat end below the smaller round`,
  ).toEqual([])
  // The plate rails meet past both walls.
  expect(has(corner, [0.5, 1, 0]), `${what}: plate rails meet: ${show(corner)}`).toBe(true)
  // The crease: points out past both walls that lie on both surfaces.
  const crease = corner.filter(([u, w]) => u > 2e-3 && w > 2e-3)
  expect(crease.length, `${what}: a crease past both walls`).toBeGreaterThan(2)
  for (const [u, w, h] of crease) {
    expect(Math.abs(heightAt(1, w) - h), `${what}: (${u}, ${w}, ${h}) on the 1 mm round`).toBeLessThan(2e-3)
    expect(Math.abs(heightAt(0.5, u) - h), `${what}: (${u}, ${w}, ${h}) on the 0.5 mm round`).toBeLessThan(2e-3)
  }
}

test('Fillet: adjacent base edges at 1 and 0.5 mm meet along a crease, in either order', async ({ page }, info) => {
  test.setTimeout(120_000)
  const id = await drawBossOnPlate(page)
  const plain = await vertices(page, id)

  await page.keyboard.press('Shift+F')
  await roundEdge(page, 'front', '1')
  await expectFrontRound(page, id, plain, 1)
  await roundEdge(page, 'right', '0.5')
  await shot(page, info, 'unequal-1-then-05')
  expect(await blends(page, id)).toEqual(['fillet 0.5 intact', 'fillet 1 intact'])
  expect(await solid(page, id)).toBe(true)
  expect((await volume(page, id)) - 16400).toBeCloseTo((section(1) + section(0.5)) * EDGE + cornerVolume(1, 0.5), 3)

  // Front right corner: the 1 mm round is on the front wall (y = -10).
  const frontRight = (p: V3): V3 => [p[0] - 10, -10 - p[1], p[2] - 4]
  const first = cornerPoints(await vertices(page, id), frontRight)
  expectUnequalCorner(first, '1 then 0.5')
  await page.keyboard.press(' ')
  await look(page, m(28, -22, 20), m(10, -10, 4.5), 22)
  await shot(page, info, 'unequal-1-then-05-corner')
  await page.keyboard.press('Shift+F')

  // The other way round on the opposite corner: 0.5 on the back edge first,
  // then 1 on the left edge.
  await roundEdge(page, 'back', '0.5')
  expect(await blends(page, id)).toEqual(['fillet 0.5 intact', 'fillet 1 intact'])
  await roundEdge(page, 'left', '1')
  await shot(page, info, 'unequal-05-then-1')
  expect(await blends(page, id)).toEqual(['fillet 0.5 intact', 'fillet 1 intact'])
  expect(await solid(page, id)).toBe(true)
  const corners = cornerVolume(1, 0.5) + cornerVolume(0.5, 0.5) + cornerVolume(0.5, 1) + cornerVolume(1, 1)
  expect((await volume(page, id)) - 16400).toBeCloseTo(2 * (section(1) + section(0.5)) * EDGE + corners, 3)

  // Back left corner: the 1 mm round is on the left wall (x = -10).
  const backLeft = (p: V3): V3 => [p[1] - 10, -10 - p[0], p[2] - 4]
  const second = cornerPoints(await vertices(page, id), backLeft)
  expectUnequalCorner(second, '0.5 then 1')
  expectSameVertices(second, first, 'the corner made in the other order has the same shape')
  await page.keyboard.press(' ')
  await look(page, m(-22, 28, 20), m(-10, 10, 4.5), 22)
  await shot(page, info, 'unequal-05-then-1-corner')
  await cornerShots(page, info, 'unequal')
})

test('Fillet: with edge following off, a base edge that cannot end alone beside a rounded corner takes the whole run', async ({ page }, info) => {
  test.setTimeout(120_000)
  const id = await drawBossOnPlate(page)

  await page.keyboard.press('Shift+F')
  // The upright edge at the front right corner of the boss.
  await look(page, m(40, -34, 30), m(10, -10, 6), 30)
  await clickWorld(page, m(10, -10, 6.5))
  await typeEnter(page, '0.5')
  expect(await blends(page, id)).toEqual(['fillet 0.5 intact'])
  const rounded = await volume(page, id)

  // Ctrl (Cmd) turns edge following off; the base edge beside that round
  // cannot end on its own, so its whole smooth run lights up and is made.
  await look(page, EDGES.front.eye)
  await page.keyboard.down('ControlOrMeta')
  await clickWorld(page, EDGES.front.at)
  await page.keyboard.up('ControlOrMeta')
  await shot(page, info, 'whole-run-armed')
  await typeEnter(page, '0.5')
  await shot(page, info, 'whole-run-built')
  // The run goes round the first round's end, so the two are now one.
  expect(await blends(page, id)).toEqual(['fillet 0.5 intact'])
  expect(await solid(page, id)).toBe(true)
  // Both base edges of the run, not the clicked one alone.
  expect((await volume(page, id)) - rounded).toBeGreaterThan(1.5 * section(0.5) * EDGE)
})
