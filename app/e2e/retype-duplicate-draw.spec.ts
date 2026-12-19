import { test, expect, type Page } from '@playwright/test'

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

/**
 * Drawing a shape over identical existing geometry records no history step
 * (the kernel treats an unchanged draft as a no-op), so the retype window
 * must stay closed: a size typed right after it used to undo the PREVIOUS
 * step, which belongs to a different shape. Driven with real pointer and
 * keyboard events on every draw tool that carries a retype window.
 *
 * Flow per tool: draw A, Esc, draw B, Esc, draw A again (identical), type a
 * size + Enter. B must still exist and the undo depth must not move.
 */

const CAMERA = {
  position: [4, -8, 6] as [number, number, number],
  target: [1.5, 1, 0] as [number, number, number],
  up: [0, 0, 1] as [number, number, number],
  fovDeg: 45,
}

async function setup(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate((cam) => window.__hew_test!.setCamera(cam), CAMERA)
  await page.waitForTimeout(100)
}

async function click(page: Page, w: [number, number, number]): Promise<void> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), w)
  await page.mouse.move(box.x + p.x, box.y + p.y)
  await page.mouse.move(box.x + p.x + 0.5, box.y + p.y + 0.5)
  await page.mouse.move(box.x + p.x, box.y + p.y)
  await page.waitForTimeout(60)
  await page.mouse.down()
  await page.mouse.up()
  await page.waitForTimeout(60)
}

interface Snapshot {
  depth: number
  /** Edge count and x extent over every sketch, rounded to 1 mm. */
  edges: number
  extent: [number, number]
}

async function snapshot(page: Page): Promise<Snapshot> {
  return page.evaluate(() => {
    const h = window.__hew_test!
    let lo = Infinity
    let hi = -Infinity
    let edges = 0
    for (const id of h.getSketchIds()) {
      const l = h.getSketchLines(id)
      edges += l.length / 6
      for (let i = 0; i < l.length; i += 3) {
        lo = Math.min(lo, l[i])
        hi = Math.max(hi, l[i])
      }
    }
    const r = (v: number) => Math.round(v * 1000) / 1000
    return { depth: h.getUndoDepth(), edges, extent: [r(lo), r(hi)] as [number, number] }
  })
}

interface Case {
  name: string
  key: string
  typed: string
  /** Draw one shape at x offset `o` (a Line is left mid-chain: the caller presses Escape). */
  draw: (p: Page, o: number) => Promise<void>
}

const cases: Case[] = [
  { name: 'rectangle', key: 'r', typed: '3,2', draw: async (p, o) => { await click(p, [o, 0, 0]); await click(p, [o + 1, 1, 0]) } },
  { name: 'circle', key: 'c', typed: '2', draw: async (p, o) => { await click(p, [o + 0.5, 0.5, 0]); await click(p, [o + 1, 0.5, 0]) } },
  { name: 'polygon', key: 'p', typed: '2', draw: async (p, o) => { await click(p, [o + 0.5, 0.5, 0]); await click(p, [o + 1, 0.5, 0]) } },
  {
    name: 'arc',
    key: 'a',
    typed: '1',
    draw: async (p, o) => { await click(p, [o, 0, 0]); await click(p, [o + 2, 0, 0]); await click(p, [o + 1, 0.5, 0]) },
  },
  { name: 'line', key: 'l', typed: '3', draw: async (p, o) => { await click(p, [o, 0, 0]); await click(p, [o + 1, 1, 0]) } },
]

for (const c of cases) {
  test(`${c.name}: a duplicate draw then a typed size leaves the previous shape alone`, async ({ page }, info) => {
    test.setTimeout(120_000)
    await setup(page)
    if (c.name === 'polygon') await page.getByRole('radio', { name: 'Polygon' }).click() // no shortcut
    else await page.keyboard.press(c.key)
    await c.draw(page, 0)
    await page.keyboard.press('Escape')
    await c.draw(page, 3)
    await page.keyboard.press('Escape')
    const before = await snapshot(page)
    expect(before.depth).toBe(2)
    expect(before.extent[1]).toBeGreaterThan(3.5) // both shapes exist

    await c.draw(page, 0) // identical to the first shape: records no step
    await page.waitForTimeout(100)
    const afterDup = await snapshot(page)
    expect(afterDup.depth).toBe(before.depth)
    await page.screenshot({ path: info.outputPath(`${c.name}-after-duplicate.png`) })

    await page.keyboard.type(c.typed)
    await page.keyboard.press('Enter')
    await page.waitForTimeout(150)
    const after = await snapshot(page)
    await page.screenshot({ path: info.outputPath(`${c.name}-after-typing.png`) })
    // The second shape (and everything else) survives; nothing was undone.
    expect(after.edges).toBe(before.edges)
    expect(after.extent).toEqual(before.extent)
    expect(after.depth).toBe(before.depth)
  })
}

test('rectangle: the normal retype still resizes in place, repeatedly, and one undo removes it', async ({ page }, info) => {
  test.setTimeout(120_000)
  await setup(page)
  await page.keyboard.press('r')
  await click(page, [3, 0, 0])
  await click(page, [4, 1, 0])
  const drawn = await snapshot(page)
  expect(drawn.depth).toBe(1)
  await page.keyboard.type('3,2')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  const first = await snapshot(page)
  expect(first.depth).toBe(drawn.depth)
  expect(first.extent[1] - first.extent[0]).toBeCloseTo(3, 2)
  await page.keyboard.type('1,1')
  await page.keyboard.press('Enter')
  await page.waitForTimeout(150)
  const second = await snapshot(page)
  expect(second.depth).toBe(drawn.depth)
  expect(second.extent[1] - second.extent[0]).toBeCloseTo(1, 2)
  await page.screenshot({ path: info.outputPath('rectangle-retyped-twice.png') })
  await page.evaluate(() => window.__hew_test!.undo())
  expect((await snapshot(page)).edges).toBe(0)
})
