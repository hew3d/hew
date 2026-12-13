import { test, expect, type Page, type TestInfo } from '@playwright/test'
import { settleFrame } from './helpers/render'
import { MULTI_CLICK_MS } from '../src/viewport/multiClick'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { requiresPreview } from './helpers/preview'

// Drives a Preview feature: skipped in the production-shape run (e2e/helpers/preview.ts).
requiresPreview('fillet')

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * What a Fillet resize says it removed or converted (the removed and converted notices), by real pointer and
 * keyboard events on a 100 x 60 x 40 mm box drawn with the Rectangle and
 * Push/Pull tools.
 *
 *  - removed chamfer: the legacy file chamfer_and_two_rounds.hew (saved before
 *    picks were recorded, so no blend has a pick): chamfer 1,2 on the back top
 *    edge, round 3 on the top-right edge, round 2 on the back-left upright;
 *    then round 3 is resized to 1 by dragging its handle. The chamfer no
 *    longer fits. While the drag is up
 *    the text beside the cursor says so; after the release a notice says
 *    so; Undo brings three intact fillets back.
 *  - own blend plain: chamfer 3,9 on the front top edge, round 2 on the left top edge,
 *    chamfer 9,3 on the front-left upright; then Alt on the upright's edit
 *    switches it to a round, which leaves it plain geometry. Alt commits at
 *    once, so only the notice is driven (no preview text on the way).
 *
 * Push/Pull and Delete: the kernel's "corner at y = 0" history (chamfer 5
 * on the left top edge, round 1 on the upright, chamfer 1 on the front top
 * edge) is pushed on the round's first facet by 0.5 mm, typed after the
 * click; Delete has no removing history, so its case only pins what a
 * Delete does on the golden file.
 *
 * Which face a typed chamfer pair's first number lands on follows the face
 * under the pointer at the pick; the specs click on the top-face side of
 * the edge, as the kernel histories do. The own-blend-plain band is found by hovering
 * both places its middle may be.
 *
 * The strings are asserted whole, in English (the source locale).
 * Set HEW_E2E_SHOTS to a directory to keep the screenshots there.
 */

type V3 = [number, number, number]

const m = (x: number, y: number, z: number): V3 => [x / 1000, y / 1000, z / 1000]
const SQ = Math.SQRT2

const PREVIEW_ALSO_REMOVES = 'Also removes 1 fillet beside it'
const NOTICE_REMOVED = 'Removed 1 fillet that no longer fits. Undo brings it back.'
const NOTICE_OWN_PLAIN = "This fillet is now plain geometry and can't be resized again. Undo brings it back."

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

/** Blends as `id kind size-in-mm intact`, by id. */
async function blends(page: Page, id: string): Promise<string[]> {
  const rows = await page.evaluate((id) => window.__hew_test!.blendFeatures(id), id)
  return rows
    .slice()
    .sort((a, b) => a.id - b.id)
    .map((r) => `${r.kind} ${r.size === null ? 'none' : +(r.size * 1000).toFixed(3)} ${r.intact ? 'intact' : 'broken'}`)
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

/** With the Fillet tool active: click `at` on an edge, type `size`, Enter. */
async function blend(page: Page, at: V3, size: string): Promise<void> {
  await clickWorld(page, at)
  await typeEnter(page, size)
}

/** Hover the band of a blend at `at` until the tool offers its resize, then
 *  click it: the edit opens with its handle. */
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

const undo = (page: Page): Promise<void> => page.keyboard.press('ControlOrMeta+z')

test('Fillet: resizing round 3 to 1 says it also removes the chamfer, notes it after, and Undo restores all three', async ({
  page,
}, info) => {
  test.setTimeout(180_000)
  // The removed-chamfer history, as a file saved before picks were recorded:
  // its chamfer on the back top edge has no pick, so resizing round 3 still
  // removes it. A history built in the app now records the pick and keeps
  // the chamfer (fillet-picked-edges.spec.ts, playtest line 1).
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate(() => window.__hew_test!.setLengthUnit('mm'))
  const bytes = Array.from(
    readFileSync(resolve(process.cwd(), '../crates/kernel/tests/golden/blend_records_sides/chamfer_and_two_rounds.hew')),
  )
  await page.evaluate((b) => window.__hew_test!.load(b), bytes)
  await settleFrame(page)
  await page.keyboard.press('Shift+F')
  const [id] = await page.evaluate(() => window.__hew_test!.getObjectIds())
  const built = await blends(page, id)
  expect(built).toHaveLength(3)
  expect(built.every((b) => b.endsWith(' intact')), built.join(', ')).toBe(true)
  expect(built.some((b) => b.startsWith('chamfer'))).toBe(true)

  // Edit round 3 from its band: its handle sits off the edge along the
  // bisector, `size` out. Drag it from 3 mm in to 1 mm.
  await look(page, m(190, 30, 120), m(90, 30, 35), 40)
  const arcMid = (r: number): V3 => m(100 - r + r / SQ, 30, 40 - r + r / SQ)
  const handle = (s: number): V3 => m(100 + s / SQ, 30, 40 + s / SQ)
  await openEdit(page, [arcMid(3)])
  await shot(page, info, 'removed-d19-edit-open')
  await page.waitForTimeout(MULTI_CLICK_MS + 100)
  await moveToWorld(page, handle(3))
  await page.mouse.down()
  // One move, and the pointer rests: the words are for the size it rests at,
  // not for the size the move before it had.
  const rest = await pagePoint(page, handle(1))
  await page.mouse.move(rest.x, rest.y)
  await expect(page.getByText(PREVIEW_ALSO_REMOVES, { exact: true })).toBeVisible()
  // Nothing is committed while the pointer is down.
  expect(await blends(page, id)).toEqual(built)
  await shot(page, info, 'removed-d19-preview-text')
  await page.mouse.up()
  await page.waitForTimeout(200)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(500)

  const after = await blends(page, id)
  expect(after, after.join(', ')).toHaveLength(2)
  expect(after.some((b) => b.startsWith('chamfer'))).toBe(false)
  // The handle drag lands a little under 1 mm, not on it: the round got
  // smaller than 1.5 mm.
  const round = after.find((b) => b.startsWith('fillet '))!
  expect(+round.split(' ')[1], round).toBeLessThan(1.5)
  await expect(page.getByText(NOTICE_REMOVED, { exact: true })).toBeVisible()
  // The preview's words are gone once the edit is done.
  await expect(page.getByText(PREVIEW_ALSO_REMOVES, { exact: true })).toHaveCount(0)
  await shot(page, info, 'removed-d19-notice')

  // Undo brings the chamfer and the old size back: three intact fillets.
  await page.keyboard.press('Escape')
  await undo(page)
  await page.waitForTimeout(300)
  const undone = await blends(page, id)
  expect(undone, undone.join(', ')).toEqual(built)
  await shot(page, info, 'removed-d19-undone')

  // The same resize with the size typed: exactly 1 mm.
  await look(page, m(190, 30, 120), m(90, 30, 35), 40)
  await openEdit(page, [arcMid(3)])
  await page.keyboard.type('1')
  await expect(page.getByText(PREVIEW_ALSO_REMOVES, { exact: true })).toBeVisible()
  expect(await blends(page, id)).toEqual(built)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(500)
  const typed = await blends(page, id)
  expect(typed, typed.join(', ')).toHaveLength(2)
  expect(typed.some((b) => b.startsWith('fillet 1 '))).toBe(true)
  await expect(page.getByText(NOTICE_REMOVED, { exact: true })).toBeVisible()
})

test('Fillet: switching a fillet to the other kind that leaves it plain says so', async ({ page }, info) => {
  test.setTimeout(180_000)
  const id = await drawBox(page)

  // The own-blend-plain history: chamfer 3,9 on the front top edge, round 2 on the
  // left top edge, chamfer 9,3 on the front-left upright.
  await page.keyboard.press('Shift+F')
  await page.keyboard.press('Alt')
  await look(page, m(50, -110, 130), m(50, 10, 35), 40)
  await blend(page, m(50, 0.4, 40), '3,9')
  await look(page, m(-110, 30, 130), m(10, 30, 35), 40)
  await page.keyboard.press('Alt') // back to Round
  await blend(page, m(0.3, 30, 40), '2')
  await page.keyboard.press('Alt')
  await look(page, m(-60, -90, 70), m(0, 0, 25), 40)
  await blend(page, m(0, 0, 20), '9,3')
  await page.keyboard.press('Alt') // back to Round
  const built = await blends(page, id)
  expect(built).toHaveLength(3)
  expect(built.every((b) => b.endsWith(' intact')), built.join(', ')).toBe(true)

  // Edit the upright's band (the chamfer cuts 9 along one face and 3 along
  // the other, so its middle is at one of two points). Alt in an edit
  // commits the switch to a round at once, and at this size the round
  // leaves the blend plain geometry: only the notice is reachable, there is
  // no preview text to see on the way.
  await look(page, m(-60, -90, 70), m(0, 0, 25), 40)
  await openEdit(page, [m(4.5, 1.5, 20), m(1.5, 4.5, 20)])
  await page.keyboard.press('Alt')
  await expect(page.getByText(NOTICE_OWN_PLAIN, { exact: false })).toBeVisible()
  await shot(page, info, 'converted-d17-notice')
  const after = await blends(page, id)
  // The switch also removed the chamfer beside it, or the switch's own
  // blend is plain and one neighbor goes with it: one fillet is left.
  expect(after.filter((b) => b.endsWith(' intact')), after.join(', ')).toHaveLength(1)

  await page.keyboard.press('Escape')
  await undo(page)
  await page.waitForTimeout(300)
  expect(await blends(page, id)).toEqual(built)
  await shot(page, info, 'converted-d17-undone')
})

test('Push/Pull: pushing a round beside a big chamfer says it also removes the chamfer, notes it after, and Undo restores both', async ({
  page,
}, info) => {
  test.setTimeout(180_000)
  const id = await drawBox(page)

  // The kernel's "corner at y = 0" history: a 5 mm chamfer on the left top
  // edge, a 1 mm round on the upright at (0, 0), a 1 mm chamfer on the front
  // top edge. Pushing a facet of the round next to the large chamfer by
  // half a millimeter leaves the chamfer no room.
  await page.keyboard.press('Shift+F')
  await page.keyboard.press('Alt')
  await look(page, m(-110, 30, 130), m(10, 30, 35), 40)
  await blend(page, m(0.4, 30, 40), '5,5')
  await page.keyboard.press('Alt') // Round
  await look(page, m(-60, -90, 70), m(0, 0, 25), 40)
  await blend(page, m(0.2, 0.2, 20), '1')
  await page.keyboard.press('Alt') // Chamfer
  await look(page, m(50, -110, 130), m(50, 10, 35), 40)
  await blend(page, m(50, 0.4, 40), '1,1')
  const built = await blends(page, id)
  expect(built, built.join(', ')).toEqual(['chamfer 5 intact', 'fillet 1 intact', 'chamfer 1 intact'])

  // The round has six facets; the first of them (nearest the left wall) is
  // the one whose push makes the chamfer give way.
  await look(page, m(-4, -4, 24), m(0, 0, 20), 25)
  const th = Math.PI + (Math.PI / 2) * (0.5 / 6)
  const facet = m(1 + Math.cos(th), 1 + Math.sin(th), 20)
  await page.keyboard.press('p')
  await clickWorld(page, facet)
  await page.keyboard.type('0.5')
  const pt = await pagePoint(page, facet)
  await page.mouse.move(pt.x + 2, pt.y + 2)
  await page.mouse.move(pt.x + 4, pt.y + 3)
  await expect(page.getByText(PREVIEW_ALSO_REMOVES, { exact: true })).toBeVisible()
  // Nothing is committed while the push is up.
  expect(await blends(page, id)).toEqual(built)
  await shot(page, info, 'removed-push-preview-text')

  await page.keyboard.press('Enter')
  await page.waitForTimeout(500)
  const after = await blends(page, id)
  expect(after.some((b) => b.startsWith('chamfer 5')), after.join(', ')).toBe(false)
  expect(after.length, after.join(', ')).toBeLessThan(built.length)
  await expect(page.getByText(NOTICE_REMOVED, { exact: true })).toBeVisible()
  await expect(page.getByText(PREVIEW_ALSO_REMOVES, { exact: true })).toHaveCount(0)
  await shot(page, info, 'removed-push-notice')

  await undo(page)
  await page.waitForTimeout(300)
  const undone = await blends(page, id)
  expect(undone, undone.join(', ')).toEqual(built)
  await shot(page, info, 'removed-push-undone')
})

test('Fillet Delete: removing the later chamfer of a saved history has nothing to report, and Undo restores it', async ({
  page,
}, info) => {
  // No history is known where Remove removes or converts a neighbor (the
  // kernel's sweep of 47 removes finds none), so there is no notice to
  // drive. What does happen on the golden two_chamfers_and_a_round file:
  // blend 1 (a 3,6 chamfer) is plain geometry, blend 2 (chamfer 1,2) and
  // blend 3 (round 2) are intact; deleting blend 2 gives blend 1 back as an
  // intact chamfer, silently, which is a gain and not a loss.
  test.setTimeout(120_000)
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 60_000 })
  await page.evaluate(() => window.__hew_test!.setLengthUnit('mm'))
  const bytes = Array.from(
    readFileSync(resolve(process.cwd(), '../crates/kernel/tests/golden/blend_records_v33/two_chamfers_and_a_round.hew')),
  )
  await page.evaluate((b) => window.__hew_test!.load(b), bytes)
  await settleFrame(page)
  const [id] = await page.evaluate(() => window.__hew_test!.getObjectIds())
  const loaded = await blends(page, id)
  expect(loaded, loaded.join(', ')).toEqual(['chamfer none broken', 'chamfer 1 intact', 'fillet 2 intact'])

  await page.keyboard.press('Shift+F')
  await look(page, m(-60, 30, 90), m(0, 30, 30), 30)
  await moveToWorld(page, m(1, 30, 39.5))
  await expect(page.getByText('Delete to remove it', { exact: false })).toBeVisible()
  await shot(page, info, 'delete-hover')
  await page.keyboard.press('Delete')
  await page.waitForTimeout(500)
  const after = await blends(page, id)
  expect(after, after.join(', ')).toEqual(['chamfer 3 intact', 'fillet 2 intact'])
  await expect(page.getByText('Removed ', { exact: false })).toHaveCount(0)
  await shot(page, info, 'delete-after')

  await undo(page)
  await page.waitForTimeout(300)
  const undone = await blends(page, id)
  expect(undone, undone.join(', ')).toEqual(loaded)
})
