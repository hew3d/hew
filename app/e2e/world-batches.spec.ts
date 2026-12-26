import { test, expect, type Page } from '@playwright/test'

/**
 * Large models draw their objects in merged buffers (`worldBatches.ts`).
 * Here a small model is drawn that way and, beside it, object by object as
 * small models are: after every step both show the same picture, and no
 * object rests in a buffer it does not look like.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/** How far a color channel may be off, for antialiased edges. */
const TOLERANCE = 12
/** The same where faces are see-through (X-ray, the dimmed rest of the
 *  model): merged ones blend in another order, so a line behind a face is a
 *  little stronger or weaker. */
const TOLERANCE_BLENDED = 130
/** Pixels that may still differ. */
const PIXELS = 40

async function open(page: Page, minimum: number | null): Promise<string[]> {
  await page.addInitScript((n) => {
    localStorage.setItem('hew.settings.showWelcome', 'false')
    if (n !== null) window.__hewWorldBatchMinimum = n
  }, minimum)
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  return page.evaluate(() => {
    const h = window.__hew_test!
    const ids: string[] = []
    for (let x = 0; x < 6; x++) {
      for (let y = 0; y < 5; y++) ids.push(h.drawBox([x * 2, y * 2, 0], [x * 2 + 1.4, y * 2 + 1.2, 0], 0.6 + ((x + y) % 3) * 0.7))
    }
    const red = h.addMaterial('Red', 200, 30, 30, 255)
    const glass = h.addMaterial('Glass', 40, 90, 200, 110)
    for (const i of [3, 8, 21]) h.paintObject(ids[i], red)
    for (const i of [12, 17]) h.paintObject(ids[i], glass)
    h.setCamera({ position: [15, -13, 11], target: [5.5, 4.5, 0.5], up: [0, 0, 1], fovDeg: 40 })
    return ids
  })
}

/** How many pixels of the two pages' viewports differ. */
async function difference(a: Page, b: Page, tolerance: number): Promise<number> {
  // Bars and menus over the viewport fade in and out: only the canvas counts.
  const style = 'body * { visibility: hidden !important } canvas { visibility: visible !important }'
  const [x, y] = [a, b].map((p) => p.locator('canvas').first().screenshot({ style }))
  const shots = [(await x).toString('base64'), (await y).toString('base64')]
  const { drawn, differing } = await a.evaluate(async ([shots, tolerance]) => {
    const [p, q] = await Promise.all(shots.map(async (b64) => {
      const img = new Image()
      img.src = `data:image/png;base64,${b64}`
      await img.decode()
      const c = document.createElement('canvas')
      c.width = img.width
      c.height = img.height
      const ctx = c.getContext('2d')!
      ctx.drawImage(img, 0, 0)
      return ctx.getImageData(0, 0, c.width, c.height).data
    }))
    const channels = [0, 1, 2]
    let drawn = 0
    let differing = p.length === q.length ? 0 : Infinity
    for (let i = 0; i < p.length; i += 4) {
      if (channels.some((k) => Math.abs(p[i + k] - p[k]) > 20)) drawn++
      if (channels.some((k) => Math.abs(p[i + k] - q[i + k]) > tolerance)) differing++
    }
    return { drawn, differing }
  }, [shots, tolerance] as const)
  expect(drawn, 'the picture shows something').toBeGreaterThan(5000)
  return differing
}

test('a model drawn in merged buffers looks like the same model drawn object by object', async ({ browser }) => {
  test.setTimeout(180_000)
  // One device pixel per CSS pixel: PIXELS counts device pixels.
  const pages = await Promise.all([0, 1].map(async () => (await browser.newContext({ viewport: { width: 1000, height: 700 }, deviceScaleFactor: 1 })).newPage()))
  const [merged, single] = pages
  const [ids, same] = [await open(merged, 1), await open(single, null)]
  expect(same).toEqual(ids)

  const info = () => merged.evaluate(() => window.__hew_test!.getWorldBatchInfo())
  const step = async (what: string, act: (h: import('../src/test/harness').HewTestHarness, ids: string[]) => unknown, tolerance = TOLERANCE) => {
    await test.step(what, async () => {
      for (const p of pages) {
        await p.evaluate(([src, list]) => { (0, eval)(`(${src})`)(window.__hew_test, list) }, [act.toString(), ids] as const)
        await p.mouse.move(2, 300)
        await p.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
      }
      expect.soft(await difference(merged, single, tolerance), what).toBeLessThanOrEqual(PIXELS)
      expect.soft((await info()).strays, `${what}: strays`).toBe(0)
    })
  }

  await step('as drawn', () => {})
  expect(await single.evaluate(() => window.__hew_test!.getWorldBatchInfo().active)).toBe(false)
  // Glass is drawn on its own; everything else rests.
  expect(await info()).toMatchObject({ active: true, resting: 28, single: 2, hidden: 0 })

  await step('select', (h, l) => h.selectObjects([l[0], l[3], l[12]]))
  expect(await info()).toMatchObject({ resting: 26, single: 4 })
  await step('select nothing', (h) => h.selectObjects([]))
  expect(await info()).toMatchObject({ resting: 28, single: 2 })
  await step('move', (h, l) => h.moveObject(l[7], 0.4, 0.3, 0.9))
  await step('hide', (h, l) => h.toggleNodeHidden({ kind: 'object', id: l[2] }))
  await step('hide a painted one', (h, l) => h.toggleNodeHidden({ kind: 'object', id: l[21] }))
  expect((await info()).hidden).toBe(2)
  await step('show one', (h, l) => h.toggleNodeHidden({ kind: 'object', id: l[2] }))
  await step('section', (h) => h.setSectionPlane({ origin: [0, 0, 0.9], normal: [0, 0, 1], active: true }))
  await step('section off', (h) => h.setSectionPlane(null))
  await step('X-ray', (h) => h.setRenderMode('xray'), TOLERANCE_BLENDED)
  await step('select in X-ray', (h, l) => h.selectObjects([l[14]]), TOLERANCE_BLENDED)
  await step('wireframe', (h) => h.setRenderMode('wireframe'))
  await step('shaded', (h) => { h.setRenderMode('shaded'); h.selectObjects([]) })
  await step('paint', (h, l) => h.paintObject(l[9], h.addMaterial('Green', 30, 150, 60, 255)))
  await step('delete', (h, l) => h.deleteObject(l[15]))
  await step('undo', (h) => { h.undo(); h.undo() })
  await step('group and undo its delete', (h, l) => {
    const g = h.groupNodes([l[4], l[5], l[10]].map((id) => ({ kind: 'object', id })))
    h.deleteNode('group', g)
    h.undo()
  })
  await step('undo the move', (h) => { for (let i = 0; i < 2; i++) h.undo() })

  // One object entered: the rest dims, and stays merged.
  for (const p of pages) {
    const at = await p.evaluate((id) => {
      const h = window.__hew_test!
      const b = h.getObjectBounds(id)
      return h.worldToScreen([(b[0] + b[3]) / 2, (b[1] + b[4]) / 2, b[5]])
    }, ids[18])
    await p.mouse.dblclick(at.x, at.y)
  }
  await step('enter an object', () => {}, TOLERANCE_BLENDED)
  const entered = await info()
  // (Besides it: glass, and what the steps above edited.)
  expect(entered.single).toBeLessThan(10)
  expect(entered.resting).toBeGreaterThan(18)
  for (const p of pages) { await p.keyboard.press('Escape'); await p.keyboard.press('Escape') }
  await step('leave it', () => {})
})
