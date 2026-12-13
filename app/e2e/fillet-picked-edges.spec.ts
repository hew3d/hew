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
 * Picked edges, by real pointer and keyboard events on a 100 x 60 x 40 mm
 * box drawn with the Rectangle and Push/Pull tools. These are the acceptance
 * playtest's lines 1 and 3 (docs/design/curves-e1-picked-edges.md section 8),
 * which the design says become specs.
 *
 *  - line 1: chamfer 2 (even) on the back top edge, round 3 on the top-right
 *    edge, round 2 on the back-left upright; then round 3 is resized to 1.
 *    The edge the chamfer was clicked on is recorded in the round's history,
 *    so the chamfer stays on its whole back edge: no "Also removes" text
 *    during the drag, no "Removed" notice after.
 *  - line 3: chamfer 1,2 on the back top edge with Ctrl (Cmd) held, its
 *    pointer on the top face; then round 2 on the back-left upright with
 *    Ctrl held. The round builds, the chamfer also runs along the left top
 *    edge; the drag shows "Also extends 1 fillet along the next edge" and
 *    the notice after reads "Extended 1 fillet along the next edge.".
 *
 * Set HEW_E2E_SHOTS to a directory to keep the screenshots there.
 */

type V3 = [number, number, number]

const m = (x: number, y: number, z: number): V3 => [x / 1000, y / 1000, z / 1000]
const SQ = Math.SQRT2

const PREVIEW_ALSO_REMOVES = 'Also removes 1 fillet beside it'
const PREVIEW_ALSO_EXTENDS = 'Also extends 1 fillet along the next edge'
const NOTICE_EXTENDED = 'Extended 1 fillet along the next edge.'

async function look(page: Page, position: V3, target: V3, fovDeg: number): Promise<void> {
  await page.evaluate((pose) => window.__hew_test!.setCamera(pose), { position, target, up: [0, 0, 1] as V3, fovDeg })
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

/** A click with Ctrl (Cmd on macOS) held: edge following is off for this
 *  blend, so its pick is exact. */
async function ctrlClickWorld(page: Page, w: V3): Promise<void> {
  await page.keyboard.down('ControlOrMeta')
  await clickWorld(page, w)
  await page.keyboard.up('ControlOrMeta')
}

async function typeEnter(page: Page, text: string): Promise<void> {
  await page.keyboard.type(text)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(400)
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  await settleFrame(page)
  const dir = process.env.HEW_E2E_SHOTS
  await page.screenshot({ path: dir ? `${dir}/${name}.png` : info.outputPath(`${name}.png`) })
}

/** Blends as `kind size-in-mm intact`, by id. */
async function blends(page: Page, id: string): Promise<string[]> {
  const rows = await page.evaluate((id) => window.__hew_test!.blendFeatures(id), id)
  return rows
    .slice()
    .sort((a, b) => a.id - b.id)
    .map((r) => `${r.kind} ${r.size === null ? 'none' : +(r.size * 1000).toFixed(3)} ${r.intact ? 'intact' : 'broken'}`)
}

const solid = (page: Page, id: string) => page.evaluate((id) => window.__hew_test!.isObjectSolid(id), id)

/** Hover the band of a blend at one of `candidates` until the tool offers its
 *  resize, then click it: the edit opens with its handle. */
async function openEdit(page: Page, candidates: V3[]): Promise<void> {
  for (const at of candidates) {
    await page.waitForTimeout(MULTI_CLICK_MS + 100)
    await moveToWorld(page, at)
    if (await page.getByText('Click to resize this fillet', { exact: false }).isVisible()) {
      await page.mouse.down()
      await page.mouse.up()
      await page.waitForTimeout(200)
      await expect(page.getByText('Drag the handle or type a size', { exact: false })).toBeVisible()
      return
    }
  }
  throw new Error('no band under any candidate point offers the resize')
}

/** A fresh document in millimeters holding the box. */
async function drawBox(page: Page): Promise<string> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate(() => window.__hew_test!.setLengthUnit('mm'))
  await page.evaluate(
    ([a, b]) => {
      window.__hew_test!.addGuidePoint(...a)
      window.__hew_test!.addGuidePoint(...b)
    },
    [m(0, 0, 0), m(100, 60, 0)] as const,
  )
  await look(page, m(50, -60, 250), m(50, 30, 0), 45)
  await page.keyboard.press('r')
  await clickWorld(page, m(0, 0, 0))
  await clickWorld(page, m(100, 60, 0))
  await page.evaluate(() => window.__hew_test!.deleteAllGuides())
  await settleFrame(page)
  await page.keyboard.press('p')
  await clickWorld(page, m(50, 30, 0))
  await moveToWorld(page, m(50, 30, 12))
  await typeEnter(page, '40')
  await page.keyboard.press(' ')
  const ids = await page.evaluate(() => window.__hew_test!.getObjectIds())
  expect(ids).toHaveLength(1)
  return ids[0]
}

test('Fillet picks, line 1: resizing round 3 to 1 beside a picked chamfer keeps the chamfer on its whole edge', async ({
  page,
}, info) => {
  test.setTimeout(180_000)
  const id = await drawBox(page)

  // Chamfer 2 (even) on the back top edge, clicked on the top-face side.
  await page.keyboard.press('Shift+F')
  await page.keyboard.press('Alt')
  await look(page, m(50, 170, 130), m(50, 40, 35), 40)
  await clickWorld(page, m(50, 59.6, 40))
  await typeEnter(page, '2')
  await page.keyboard.press('Alt') // back to Round
  // The top-right edge: round 3.
  await look(page, m(190, 30, 120), m(90, 30, 35), 40)
  await clickWorld(page, m(99.6, 30, 40))
  await typeEnter(page, '3')
  // The back-left upright: round 2.
  await look(page, m(-80, 150, 80), m(0, 50, 25), 40)
  await clickWorld(page, m(0.3, 59.7, 20))
  await typeEnter(page, '2')
  const built = await blends(page, id)
  expect(built, built.join(', ')).toHaveLength(3)
  expect(built.every((b) => b.endsWith(' intact')), built.join(', ')).toBe(true)
  expect(built.some((b) => b.startsWith('chamfer 2 '))).toBe(true)

  // Edit round 3 from its band and drag its handle from 3 mm in to 1 mm.
  await look(page, m(190, 30, 120), m(90, 30, 35), 40)
  const arcMid = (r: number): V3 => m(100 - r + r / SQ, 30, 40 - r + r / SQ)
  const handle = (s: number): V3 => m(100 + s / SQ, 30, 40 + s / SQ)
  await openEdit(page, [arcMid(3)])
  await shot(page, info, 'line1-edit-open')
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await moveToWorld(page, handle(3))
  await page.mouse.down()
  await moveToWorld(page, handle(1))
  // The drag shows no removal: the picked chamfer is kept.
  await expect(page.getByText(PREVIEW_ALSO_REMOVES, { exact: false })).toHaveCount(0)
  await shot(page, info, 'line1-drag')
  await page.mouse.up()
  await page.waitForTimeout(200)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(500)

  // No "Removed" notice; three intact blends, the chamfer among them, and the
  // round is now about 1 mm.
  await expect(page.getByText(/Removed \d+ fillet/)).toHaveCount(0)
  const after = await blends(page, id)
  expect(after, after.join(', ')).toHaveLength(3)
  expect(after.every((b) => b.endsWith(' intact')), after.join(', ')).toBe(true)
  expect(after.some((b) => b.startsWith('chamfer 2 '))).toBe(true)
  const round = after.find((b) => b.startsWith('fillet '))!
  expect(+round.split(' ')[1], round).toBeLessThan(1.5)
  expect(await solid(page, id)).toBe(true)
  await shot(page, info, 'line1-after')

  // Hovering the chamfer with the Fillet tool lights it as one fillet, and its
  // size can still be edited.
  await look(page, m(50, 170, 130), m(50, 40, 35), 40)
  await openEdit(page, [m(50, 58.6, 38.6), m(50, 59.6, 40)])
  await shot(page, info, 'line1-chamfer-edit')
  await page.keyboard.press('Escape')
})

test('Fillet picks, line 3: a Ctrl-picked chamfer extends along the next edge when a round is added beside it', async ({
  page,
}, info) => {
  test.setTimeout(180_000)
  const id = await drawBox(page)

  // Ctrl-click the back top edge with the pointer on the top face, type 1,2.
  await page.keyboard.press('Shift+F')
  await page.keyboard.press('Alt')
  await look(page, m(50, 170, 130), m(50, 40, 35), 40)
  await ctrlClickWorld(page, m(50, 59.6, 40))
  await typeEnter(page, '1,2')
  const chamfered = await blends(page, id)
  expect(chamfered, chamfered.join(', ')).toEqual(['chamfer 1 intact'])
  await page.keyboard.press('Alt') // back to Round

  // Ctrl-click the back-left upright and round it 2 mm. The drag beside the
  // round shows the extension before the release.
  await look(page, m(-80, 150, 80), m(0, 50, 25), 40)
  // Arm the upright with Ctrl held, then press on it and drag its handle out
  // to 2 mm (the handle sits off the edge along the bisector of the back and
  // left faces); the extension text shows while the drag is held.
  await page.keyboard.down('ControlOrMeta')
  await clickWorld(page, m(0.3, 59.7, 20))
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await moveToWorld(page, m(0.3, 59.7, 20))
  await page.mouse.down()
  await moveToWorld(page, m(-2 / SQ, 60 + 2 / SQ, 20))
  await expect(page.getByText(PREVIEW_ALSO_EXTENDS, { exact: false })).toBeVisible()
  await shot(page, info, 'line3-extend-drag')
  await page.mouse.up()
  await page.keyboard.up('ControlOrMeta')
  await page.waitForTimeout(200)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(500)

  // The round builds; the chamfer is still there, two intact blends, and the
  // notice after the commit says what was extended.
  const built = await blends(page, id)
  expect(built, built.join(', ')).toHaveLength(2)
  expect(built.every((b) => b.endsWith(' intact')), built.join(', ')).toBe(true)
  expect(built.some((b) => b.startsWith('chamfer 1 '))).toBe(true)
  // The drag lands near 2 mm, not on it.
  const round2 = built.find((b) => b.startsWith('fillet '))!
  expect(+round2.split(' ')[1], round2).toBeGreaterThan(1.5)
  expect(+round2.split(' ')[1], round2).toBeLessThan(2.5)
  expect(await solid(page, id)).toBe(true)
  await expect(page.getByText(NOTICE_EXTENDED, { exact: true })).toBeVisible()
  await shot(page, info, 'line3-after')
})
