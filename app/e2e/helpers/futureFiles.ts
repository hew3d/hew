/**
 * Shared driving for the future-proof-files specs (docs/design/future-proof-files.md section 8). A
 * fixture is opened through the app's real Open path (`Scene.load` via the harness), and every edit is
 * a real mouse, keyboard or menu event on the canvas, the Outliner or the Edit menu.
 *
 * The camera is fixed so that every fixture's boxes (x from 0 to 7, one meter tall) project inside the
 * canvas. A world point becomes a pixel with the canvas's box and the harness's `worldToScreen`.
 */
import type { Locator, Page } from '@playwright/test'
import { futureFixtureBytes, type FutureFixture } from './futureFixtures'

declare global {
  interface Window {
    __hew_test?: import('../../src/test/harness').HewTestHarness
  }
}

export type V3 = [number, number, number]

export const VIEW = {
  position: [12, -12, 9] as V3,
  target: [3, 1, 0.5] as V3,
  up: [0, 0, 1] as V3,
  fovDeg: 45,
}

/** Opens the app with the fixed camera. */
export async function openApp(page: Page): Promise<void> {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
  await page.evaluate((cam) => window.__hew_test!.setCamera(cam), VIEW)
  await page.waitForTimeout(100)
}

/** Frames the camera may take to settle after an open before the wait gives up. */
const SETTLE_FRAME_LIMIT = 300

/**
 * Opens a fixture through the app's Open path. Resolves true when it opened, false when the app refused
 * it (the refusal is a toast, and the previous document stays).
 *
 * After a successful open the app frames the camera itself: the post-open zoom extents (or the file's
 * saved view) is applied in the first animation frame after `load` returns (App.tsx, the open paths queue
 * it with requestAnimationFrame). A read taken before that frame still sees the spec's own view. So this
 * waits for the pose to be unchanged over two consecutive frames, which only happens once that framing
 * has run. It is a condition on the camera, not a timeout.
 */
export async function openFixture(page: Page, name: FutureFixture): Promise<boolean> {
  const bytes = futureFixtureBytes(name)
  return page.evaluate(
    async ([b, limit]) => {
      try {
        window.__hew_test!.load(b)
      } catch {
        return false
      }
      const pose = (): string => JSON.stringify(window.__hew_test!.getCameraState())
      await new Promise<void>((resolve, reject) => {
        let last = ''
        let unchanged = 0
        let frames = 0
        const tick = (): void => {
          const now = pose()
          unchanged = now === last ? unchanged + 1 : 0
          last = now
          if (unchanged >= 2) resolve()
          else if (++frames >= limit) reject(new Error('openFixture: the camera did not settle after the open'))
          else requestAnimationFrame(tick)
        }
        requestAnimationFrame(tick)
      })
      return true
    },
    [bytes, SETTLE_FRAME_LIMIT] as const,
  )
}

/** The document's window title, which carries a "• " prefix while it is unsaved. */
export async function titleIsDirty(page: Page): Promise<boolean> {
  return ((await page.title()) ?? '').startsWith('• ')
}

/** Object ids in left-to-right order (by their minimum x), with that x. */
export async function boxesByX(page: Page): Promise<{ id: string; x: number }[]> {
  const ids = await page.evaluate(() => window.__hew_test!.getObjectIds())
  const out: { id: string; x: number }[] = []
  for (const id of ids) {
    const b = await page.evaluate((i) => window.__hew_test!.getObjectBounds(i), id)
    out.push({ id, x: b[0] })
  }
  return out.sort((a, b) => a.x - b.x)
}

export async function boundsOf(page: Page, id: string): Promise<number[]> {
  return page.evaluate((i) => window.__hew_test!.getObjectBounds(i), id)
}

/** The canvas pixel of a world point. */
export async function pagePoint(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const box = await page.locator('canvas').first().boundingBox()
  if (box === null) throw new Error('no canvas')
  const p = await page.evaluate((world) => window.__hew_test!.worldToScreen(world as V3), w)
  if (p.behind) throw new Error(`world point ${w.join(',')} is behind the camera`)
  return { x: box.x + p.x, y: box.y + p.y }
}

/** A real click at a world point. */
export async function clickWorld(page: Page, w: V3): Promise<void> {
  const p = await pagePoint(page, w)
  await page.mouse.move(p.x, p.y)
  await page.waitForTimeout(120)
  await page.mouse.down()
  await page.mouse.up()
}

/** Press-and-drag on the top face of an object, with the Push/Pull tool, up by `distance` meters. */
export async function pushPullTop(page: Page, id: string, distance = 0.5): Promise<void> {
  const b = await boundsOf(page, id)
  const cx = (b[0] + b[3]) / 2
  const cy = (b[1] + b[4]) / 2
  await page.getByRole('radio', { name: 'Push/Pull' }).click()
  const from = await pagePoint(page, [cx, cy, b[5]])
  const to = await pagePoint(page, [cx, cy, b[5] + distance])
  await page.mouse.move(from.x, from.y)
  await page.waitForTimeout(120)
  await page.mouse.down()
  await page.mouse.move(to.x, to.y, { steps: 8 })
  await page.waitForTimeout(120)
  await page.mouse.up()
  await page.keyboard.press('Escape')
}

/** Edit ▸ <item>, the menu bar's Edit menu. */
export async function chooseEdit(page: Page, item: string): Promise<void> {
  await page.getByTestId('menu-bar').getByRole('button', { name: /^edit$/i }).click()
  await page.getByText(item, { exact: true }).first().dispatchEvent('mousedown')
}

/** The toast whose text matches `text` (a string, or a regular expression). */
export function toastWith(page: Page, text: string | RegExp): Locator {
  return page.getByTestId('toast').filter({ hasText: text })
}

/** The newer-data bar after open, the notice with the features' release. */
export function newerBar(page: Page): Locator {
  return page.getByTestId('newer-data-bar')
}

/** Outliner row for a top-level object, by its visible label. */
export function outlinerRow(page: Page, label: string): Locator {
  return page.getByTestId('outliner-row-label').filter({ hasText: label }).first()
}

/** Hides or shows an Outliner row with its eye button. */
export async function toggleOutlinerHidden(page: Page, label: string): Promise<void> {
  const row = outlinerRow(page, label).locator('xpath=ancestor::*[.//button[@title="Hide" or @title="Show"]][1]')
  await row.locator('button[title="Hide"], button[title="Show"]').first().click()
}

/** Padlocks shown as frozen by data from a newer Hew. */
export function newerPadlocks(page: Page): Locator {
  return page.locator('[data-testid="outliner-lock"][data-lock-state="newer"]')
}


