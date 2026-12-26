import { test, expect, type Page, type TestInfo } from '@playwright/test'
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
 * A blend profile whose two sides differ, and a custom profile made at its
 * limit, by real pointer and keyboard events in the Fillet tool. The case
 * numbers are those of the acceptance playtest's line 3.
 *
 *  - 3a / 3b: a profile with two differing sides on a 100 x 60 x 40 mm box,
 *    top front edge. The deeper side must cut the other face when the pointer
 *    moves from the top face to the front face. The ogee's two sides are
 *    equal; of the built-in profiles only Thumbnail has a deeper side (half as
 *    deep as it is wide), so it is used here.
 *  - 3c: an ogee on a 100 x 60 x 5 mm plate, typed past the limit from the
 *    narrow front face. It builds at the limit with the fitted note and no
 *    toast. A drag past the limit on a fresh edge stops at the limit and says
 *    so, in its own test.
 *  - 3d: the same, with the top front edge clicked and the pointer just off it,
 *    in front of the edge. The ray there still strikes the front face, so the
 *    commit names that face; the typed width builds at the limit.
 *
 * Set HEW_E2E_SHOTS to a directory to keep the screenshots there.
 */

type V3 = [number, number, number]

/** Millimeters to the meters the harness speaks. */
const m = (x: number, y: number, z: number): V3 => [x / 1000, y / 1000, z / 1000]

const SQRT2 = Math.SQRT2

async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate(() => window.__hew_test!.setLengthUnit('mm'))
}

async function look(page: Page, position: V3, target: V3, fovDeg = 40): Promise<void> {
  await page.evaluate((pose) => window.__hew_test!.setCamera(pose), { position, target, up: [0, 0, 1] as V3, fovDeg })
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
  await page.waitForTimeout(200)
}

async function typeEnter(page: Page, text: string): Promise<void> {
  await page.keyboard.type(text)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(400)
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  // Off the canvas, so no hover highlight or snap cue covers the geometry.
  await page.mouse.move(1100, 200)
  await settleFrame(page)
  const dir = process.env.HEW_E2E_SHOTS
  await page.screenshot({ path: dir ? `${dir}/${name}.png` : info.outputPath(`${name}.png`) })
}

const hash = (page: Page): Promise<string> => page.evaluate(() => window.__hew_test!.getModelStateHash())
const undo = (page: Page): Promise<void> => page.keyboard.press('ControlOrMeta+z')
const solid = (page: Page, id: string) => page.evaluate((id) => window.__hew_test!.isObjectSolid(id), id)
const toasts = (page: Page) => page.getByTestId('toast')

/** The object's vertices in millimeters. */
async function vertices(page: Page, id: string): Promise<V3[]> {
  const v = await page.evaluate((id) => window.__hew_test!.getObjectVertices(id), id)
  return v.map((p) => [p[0] * 1000, p[1] * 1000, p[2] * 1000])
}

/** Blends as `kind size-in-mm intact`, by id. */
async function blends(page: Page, id: string): Promise<Array<{ kind: string; size: number | null; intact: boolean }>> {
  const rows = await page.evaluate((id) => window.__hew_test!.blendFeatures(id), id)
  return rows
    .slice()
    .sort((a, b) => a.id - b.id)
    .map((r) => ({ kind: r.kind, size: r.size === null ? null : +(r.size * 1000).toFixed(4), intact: r.intact }))
}

const near = (a: number, b: number, tol = 1e-3): boolean => Math.abs(a - b) < tol
const hasVertex = (set: V3[], p: V3): boolean => set.some((q) => Math.hypot(q[0] - p[0], q[1] - p[1], q[2] - p[2]) < 2e-3)
const show = (set: V3[]): string => set.map((p) => `(${p.map((c) => +c.toFixed(3)).join(', ')})`).join(' ')

/** A box of `w x d x h` mm with its base corner at (x0, 0, 0), drawn by the
 *  harness as one solid. */
function drawBox(page: Page, x0: number, w: number, d: number, h: number): Promise<string> {
  return page.evaluate(
    ([x0, w, d, h]) => window.__hew_test!.drawBox([x0 / 1000, 0, 0], [(x0 + w) / 1000, d / 1000, 0], h / 1000),
    [x0, w, d, h] as const,
  )
}

/** The top front chamfer of a 100 x 60 x 40 box at `x0`, measured. The setbacks
 *  are read from the geometry: the top face's front boundary (its least y at
 *  the top height) and the front face's drop (the height of its top edge). */
async function frontSetbacks(page: Page, id: string, x0: number, top: number): Promise<{ onTop: number; onFront: number }> {
  const v = await vertices(page, id)
  const topPts = v.filter((p) => near(p[2], top))
  const frontPts = v.filter((p) => near(p[1], 0))
  expect(topPts.length, `no vertices on the top face at z ${top}; vertices ${show(v)}`).toBeGreaterThan(0)
  expect(frontPts.length, `no vertices on the front face at y 0; vertices ${show(v)}`).toBeGreaterThan(0)
  const onTop = Math.min(...topPts.map((p) => p[1]))
  const frontTop = Math.max(...frontPts.map((p) => p[2]))
  return { onTop, onFront: top - frontTop }
}

/** The click took the one edge, not the front face's whole loop: the bottom
 *  front edge is still sharp at both corners. */
async function expectBottomFrontSharp(page: Page, id: string, step: string): Promise<void> {
  const v = await vertices(page, id)
  expect(hasVertex(v, [0, 0, 0]) && hasVertex(v, [100, 0, 0]), `${step}: only the top front edge is cut; vertices ${show(v)}`).toBe(true)
}

/** Choose a built-in profile from the card's More shapes menu. */
async function pickShape(page: Page, name: 'Ogee' | 'Thumbnail'): Promise<void> {
  const card = page.getByRole('region', { name: 'Fillet options' })
  await card.getByRole('button', { name: /^More shapes/ }).click()
  const menu = card.getByRole('menu', { name: 'Additional edge profiles' })
  await menu.getByRole('menuitemradio', { name: new RegExp(`^${name}\\b`) }).click()
  await expect(menu).toHaveCount(0)
}

/** The fresh 100 x 60 x 40 mm box with the Fillet tool armed and Thumbnail chosen. */
async function thumbnailOnBox(page: Page): Promise<string> {
  await setup(page)
  const id = await drawBox(page, 0, 100, 60, 40)
  await look(page, m(50, -220, 160), m(50, 30, 20))
  await page.keyboard.press('Shift+F')
  await pickShape(page, 'Thumbnail')
  return id
}

test('Playtest 3a and 3b: the thumbnail profile on the top front edge cuts its deeper side into the other face when the pointer moves to the front', async ({ page }, info) => {
  test.setTimeout(180_000)
  const id = await thumbnailOnBox(page)
  const sharp = await hash(page)

  // 3a: pointer on the top face.
  await clickWorld(page, m(50, 1, 40))
  await typeEnter(page, '10')
  await expect(toasts(page), '3a: no toast').toHaveCount(0)
  await shot(page, info, '3a-top')
  await expectBottomFrontSharp(page, id, '3a')
  const a = await frontSetbacks(page, id, 0, 40)
  expect(a.onTop, '3a: the profile cuts the top face').toBeGreaterThan(0.01)
  expect(a.onFront, '3a: the profile cuts the front face').toBeGreaterThan(0.01)
  expect.soft(Math.abs(a.onTop - a.onFront), `3a: the two sides differ (top ${a.onTop}, front ${a.onFront})`).toBeGreaterThan(0.1)
  expect(await solid(page, id)).toBe(true)
  const deeperA = a.onFront > a.onTop ? 'front' : 'top'

  // Undo back to the sharp box, then the same edge with the pointer on the front.
  await undo(page)
  await expect.poll(() => hash(page), { message: 'Undo returns the sharp box' }).toBe(sharp)
  // The tool and Thumbnail stay chosen through the Undo; pressing Shift+F
  // again would put the profile back to Round.
  // 1 mm down the front face, within the edge pick's aperture: farther down and
  // the click takes the face, which blends all four of its edges.
  await clickWorld(page, m(50, 0, 39))
  await typeEnter(page, '10')
  await expect(toasts(page), '3b: no toast').toHaveCount(0)
  await shot(page, info, '3b-front')
  await expectBottomFrontSharp(page, id, '3b')
  const b = await frontSetbacks(page, id, 0, 40)
  expect.soft(Math.abs(b.onTop - b.onFront), '3b: the two sides differ').toBeGreaterThan(0.1)
  const deeperB = b.onFront > b.onTop ? 'front' : 'top'
  expect.soft(deeperB, `3a deeper side was on the ${deeperA} face; 3b deeper side must be on the other`).not.toBe(deeperA)
  expect(await solid(page, id)).toBe(true)
})

/** A 100 x 60 x 5 mm plate with the Fillet tool armed, the Ogee chosen. */
async function ogeeOnPlate(page: Page): Promise<string> {
  await setup(page)
  const id = await drawBox(page, 0, 100, 60, 5)
  await look(page, m(50, -150, 90), m(50, 30, 2.5), 40)
  await page.keyboard.press('Shift+F')
  await pickShape(page, 'Ogee')
  return id
}

test('Playtest 3c: an ogee typed past the limit on the narrow face builds at the limit with the fitted note, no toast', async ({ page }, info) => {
  test.setTimeout(180_000)
  const id = await ogeeOnPlate(page)

  // Pointer on the narrow front face, the edge at its top: 1 mm down, within
  // the edge pick's aperture.
  await clickWorld(page, m(50, 0, 4))
  await typeEnter(page, '40')
  await shot(page, info, '3c-built')
  await expect(toasts(page), '3c: no toast').toHaveCount(0)
  await expect(page.getByText('Fits up to', { exact: false })).toBeVisible()
  const rows = await blends(page, id)
  expect(rows, '3c: one blend, intact').toHaveLength(1)
  expect(rows[0].intact).toBe(true)
  expect(rows[0].size!, '3c: built below the typed 40 mm').toBeLessThan(40)
  expect(rows[0].size!, '3c: built at a real size').toBeGreaterThan(0.1)
  await expectBottomFrontSharp(page, id, '3c')
  const sb = await frontSetbacks(page, id, 0, 5)
  expect(sb.onTop, '3c: the top face cut stays on the 5 mm plate').toBeLessThanOrEqual(5 + 1e-3)
  expect(sb.onFront, '3c: the front face cut stays on the 5 mm plate').toBeLessThanOrEqual(5 + 1e-3)
  expect(await solid(page, id), '3c: solid').toBe(true)
})

/** The measurement box's first millimeter value. */
async function readMm(page: Page): Promise<number> {
  const text = await page.getByTestId('measurement-box').innerText()
  const mm = /(\d[\d,.]*)\s*mm/.exec(text)
  if (mm === null) throw new Error(`no millimeter value in the measurement box: ${text}`)
  return parseFloat(mm[1].replace(/,/g, ''))
}

/** The limit the status line names ("... limited to 3.2 mm by ..."). */
async function limitMm(page: Page): Promise<number> {
  const text = await page.getByText('limited to', { exact: false }).first().innerText()
  const mm = /limited to\s+(\d[\d,.]*)\s*mm/.exec(text)
  if (mm === null) throw new Error(`no limit in the status line: ${text}`)
  return parseFloat(mm[1].replace(/,/g, ''))
}

test('Playtest 3c, drag: an ogee dragged past its limit on the 5 mm plate stops at the limit and says so, then commits with the fitted note', async ({ page }, info) => {
  test.setTimeout(180_000)
  const id = await ogeeOnPlate(page)

  // Arm the top front edge with the pointer on the narrow front face. The
  // handle sits on the bisector of the two faces, `s` out from the edge.
  await clickWorld(page, m(50, 0, 4))
  await page.waitForTimeout(150)
  const armed = await readMm(page)
  const handle = (s: number): V3 => [0.05, -s / 1000 / SQRT2, 0.005 + s / 1000 / SQRT2]
  // Far enough to stay in view of this camera; the limit is well under it.
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await moveToWorld(page, handle(armed))
  await page.mouse.down()
  await moveToWorld(page, handle(60))
  await page.waitForTimeout(250)
  await expect(page.getByText('limited to', { exact: false })).toBeVisible()
  const limit = await limitMm(page)
  expect(limit, 'the limit is well under the 60 mm drag').toBeLessThan(60)
  await shot(page, info, '3c-drag-held')
  expect(await readMm(page), 'while the handle is held, the size stops at the limit').toBeCloseTo(limit, 0)
  await page.mouse.up()
  await page.waitForTimeout(250)
  await shot(page, info, '3c-drag-released')
  await clickWorld(page, handle(limit))
  await page.waitForTimeout(200)
  await expect(toasts(page), '3c drag: no toast').toHaveCount(0)
  await expect(page.getByText('Fits up to', { exact: false })).toBeVisible()
  const rows = await blends(page, id)
  expect(rows, '3c drag: one blend, intact').toHaveLength(1)
  expect(rows[0].intact).toBe(true)
  await expectBottomFrontSharp(page, id, '3c drag')
  expect(await solid(page, id), '3c drag: solid').toBe(true)
  await shot(page, info, '3c-drag-committed')
})

test('Playtest 3d: the top front edge clicked with the pointer just off it, the typed width past the limit builds at the limit, no toast; the commit names the clicked face', async ({ page }, info) => {
  test.setTimeout(180_000)
  const id = await ogeeOnPlate(page)

  // The top front edge clicked from 0.6 mm in front of it, off the edge. The
  // ray through that point still strikes the front face (y 0, z 4.7 mm on the
  // plate), so the commit names the front face.
  await clickWorld(page, m(50, -0.6, 5))
  await typeEnter(page, '40')
  await shot(page, info, '3d-built')
  await expect(toasts(page), '3d: no toast').toHaveCount(0)
  await expect(page.getByText('Fits up to', { exact: false })).toBeVisible()
  const rows = await blends(page, id)
  expect(rows, '3d: one blend, intact').toHaveLength(1)
  expect(rows[0].intact).toBe(true)
  expect(rows[0].size!, '3d: built below the typed 40 mm').toBeLessThan(40)
  await expectBottomFrontSharp(page, id, '3d')
  expect(await solid(page, id), '3d: solid').toBe(true)
})
