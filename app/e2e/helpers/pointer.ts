import { test as base, type Page } from '@playwright/test'

/**
 * `test` for specs that aim the pointer at world points.
 *
 * A WebKit mouse event carries whole CSS pixels only, so a move to
 * (412.6, 300.2) arrives as (412, 300) and lands up to a pixel away: a
 * centimeter or so on the ground at the cameras these specs use, and more
 * than the sub-pixel offsets some of them aim at. Chromium carries the
 * fraction. So on WebKit, `page.mouse` moves and clicks give the fraction to the canvas
 * origin instead: the app reads that origin at every pointer event, and
 * `clientX - left` comes out as the position the spec asked for.
 *
 * The events stay real and whole-pixel, nothing is drawn elsewhere, and
 * Playwright's own `boundingBox()` does not see the shift.
 */
export * from '@playwright/test'

export const test = base.extend<{ exactPointer: void }>({
  exactPointer: [
    async ({ page, browserName }, use) => {
      if (browserName === 'webkit') await carryPointerFraction(page)
      await use()
    },
    { auto: true },
  ],
})

async function carryPointerFraction(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const read = HTMLCanvasElement.prototype.getBoundingClientRect
    HTMLCanvasElement.prototype.getBoundingClientRect = function () {
      const r = read.call(this)
      const f = (window as { __pointerFraction?: { x: number; y: number } }).__pointerFraction
      return f === undefined ? r : new DOMRect(r.x - f.x, r.y - f.y, r.width, r.height)
    }
  })
  const carry = async (x: number, y: number): Promise<void> => {
    await page.evaluate(
      (f) => {
        ;(window as { __pointerFraction?: { x: number; y: number } }).__pointerFraction = f
      },
      { x: x - Math.floor(x), y: y - Math.floor(y) },
    )
  }
  // `click` and `dblclick` move without going through `move`.
  for (const name of ['move', 'click', 'dblclick'] as const) {
    const send = page.mouse[name].bind(page.mouse) as (x: number, y: number, options?: object) => Promise<void>
    page.mouse[name] = async (x: number, y: number, options?: object) => {
      await carry(x, y)
      await send(Math.floor(x), Math.floor(y), options)
    }
  }
}
