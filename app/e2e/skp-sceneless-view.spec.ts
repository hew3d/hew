import { test, expect, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { offerSavePicker } from './helpers/filePicker'

/**
 * A `.skp` with no scenes keeps its view on open: the active section plane
 * cuts, and the model axes stay hidden when the file says so. (With scenes,
 * activating the first one applies both, which is why only a sceneless file
 * shows a fault.) Real File menu and keys; only the file pickers are stubbed.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
    __sv?: { openName: string; openBytes: number[]; written: number[][] }
  }
}

const fixture = (relPath: string): number[] => Array.from(readFileSync(resolve(process.cwd(), relPath)))

// One active section plane at the root, 0.5 m up, and no scenes.
const SECTION_2017 = '../crates/skp-import/tests/fixtures/section-plane.skp'
const SECTION_2026 = '../crates/skp-import/tests/fixtures/2026/section-plane.skp'
const BOX = 'e2e/fixtures/skp/box.skp'

async function boot(page: Page): Promise<void> {
  await offerSavePicker(page)
  await page.addInitScript(() => {
    const state = { openName: '', openBytes: [] as number[], written: [] as number[][] }
    window.__sv = state
    // @ts-expect-error test override of the File System Access API
    window.showOpenFilePicker = async () => {
      const name = state.openName
      const bytes = state.openBytes
      return [{
        kind: 'file',
        name,
        getFile: async () => ({ name, arrayBuffer: async () => new Uint8Array(bytes).buffer }),
        queryPermission: async () => 'granted',
        requestPermission: async () => 'granted',
        createWritable: async () => {
          const chunks: number[] = []
          return {
            write: async (data: ArrayBufferView | ArrayBuffer) => {
              const view = data instanceof ArrayBuffer ? new Uint8Array(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
              for (const b of view) chunks.push(b)
            },
            close: async () => { state.written.push(chunks) },
          }
        },
      }]
    }
  })
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
}

/** File ▸ Open… through the real menu, then dismiss the open report. */
async function openViaMenu(page: Page, name: string, bytes: number[]): Promise<void> {
  await page.evaluate(([n, b]) => {
    window.__sv!.openName = n as string
    window.__sv!.openBytes = b as number[]
  }, [name, bytes] as [string, number[]])
  await page.getByTestId('menu-bar').getByRole('button', { name: 'File' }).click()
  await page.getByText('Open…', { exact: true }).click()
  const report = page.getByRole('dialog', { name: /open report/i })
  await expect(report).toContainText('Open Complete', { timeout: 20_000 })
  await report.getByRole('button', { name: 'OK' }).click()
  await expect(report).toHaveCount(0)
}

/** The View menu's Axes row (its checkmark span and label). */
const axesRow = (page: Page) => page.getByTestId('menu-bar').locator('span').filter({ hasText: /^\u2713?Axes$/ }).first()
const viewMenu = (page: Page) => page.getByTestId('menu-bar').getByRole('button', { name: 'View' })

/** The View menu's Axes item, checkmark included, then close the menu. */
async function axesMenuItemText(page: Page): Promise<string> {
  await viewMenu(page).click()
  const text = await axesRow(page).innerText()
  await viewMenu(page).click()
  return text
}

for (const [container, path] of [['2017', SECTION_2017], ['2026', SECTION_2026]] as const) {
  test(`a sceneless .skp (${container}) opens with its active section cutting`, async ({ page }) => {
    await boot(page)
    await openViaMenu(page, 'section-plane.skp', fixture(path))
    await page.waitForTimeout(500)
    const state = await page.evaluate(() => window.__hew_test!.getSectionState())
    expect(state).not.toBeNull()
    expect(state!.active).toBe(true)
    expect(state!.origin[2]).toBeCloseTo(0.5, 5)
    expect(state!.normal[2]).toBeCloseTo(1, 5)
  })
}

test('File ▸ Import of a sceneless .skp into a new document keeps its cut', async ({ page }) => {
  await boot(page)
  await page.evaluate(([b]) => {
    window.__sv!.openName = 'section-plane.skp'
    window.__sv!.openBytes = b as number[]
  }, [fixture(SECTION_2017)])
  await page.getByTestId('menu-bar').getByRole('button', { name: 'File' }).click()
  await page.getByText('Import…', { exact: true }).click()
  const report = page.getByRole('dialog', { name: /report/i })
  await expect(report).toBeVisible({ timeout: 20_000 })
  await report.getByRole('button', { name: 'OK' }).click()
  await page.waitForTimeout(500)
  const state = await page.evaluate(() => window.__hew_test!.getSectionState())
  expect(state).not.toBeNull()
  expect(state!.active).toBe(true)
  expect(state!.origin[2]).toBeCloseTo(0.5, 5)
})

test('a sceneless .skp saved with the axes hidden opens with them hidden', async ({ page }) => {
  await boot(page)
  // box.skp is SketchUp's own and shows its axes. Hide them through View ▸
  // Axes and save: the file now says hidden, and still has no scenes.
  await openViaMenu(page, 'box.skp', fixture(BOX))
  await viewMenu(page).click()
  await axesRow(page).click()
  expect(await axesMenuItemText(page)).not.toContain('\u2713')
  await page.keyboard.press('ControlOrMeta+s')
  // A one-time notice about what a .skp cannot hold may ask first.
  const saveAnyway = page.getByRole('button', { name: /^save( anyway)?$/i })
  await page.waitForTimeout(500)
  if (await saveAnyway.count() > 0) await saveAnyway.first().click()
  await page.waitForFunction(() => window.__sv!.written.length === 1)
  const saved = await page.evaluate(() => window.__sv!.written[0])

  // A fresh window, so nothing carries over from the document just closed.
  await page.reload()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
  expect(await axesMenuItemText(page)).toContain('\u2713')
  await openViaMenu(page, 'box.skp', saved)
  await page.waitForTimeout(500)
  const style = await page.evaluate(() => window.__hew_test!.getViewStyleJson())
  expect(JSON.parse(style!).axes, 'the saved file says the axes are hidden').toBe(false)
  expect(await axesMenuItemText(page)).not.toContain('\u2713')
})

/** The camera once it has stopped. An orbit coasts on under inertia for a
 * number of rendered frames, not for a fixed time, and the app renders only
 * while something is moving, so wait until no frame has been drawn over
 * several animation frames. */
async function restingCamera(page: Page) {
  return page.evaluate(() => new Promise<ReturnType<NonNullable<typeof window.__hew_test>['getCameraState']>>((done, fail) => {
    let drawn = -1
    let idle = 0
    const tick = (): void => {
      try {
        const now = window.__hew_test!.frameCount()
        idle = now === drawn ? idle + 1 : 0
        drawn = now
        if (idle >= 5) done(window.__hew_test!.getCameraState())
        else requestAnimationFrame(tick)
      } catch (err) {
        // A throw inside a frame callback would otherwise leave the promise pending forever.
        fail(err)
      }
    }
    requestAnimationFrame(tick)
  }))
}

test('a sceneless .skp opens at the view saved in the file, and stays clean', async ({ page }) => {
  await boot(page)
  await openViaMenu(page, 'box.skp', fixture(BOX))
  // Leave a view no zoom-to-fit would produce: orbit, then zoom well out.
  const canvas = (await page.locator('canvas').first().boundingBox())!
  const cx = canvas.x + canvas.width / 2
  const cy = canvas.y + canvas.height / 2
  await page.mouse.move(cx, cy)
  await page.mouse.down({ button: 'middle' })
  await page.mouse.move(cx + 160, cy + 60, { steps: 8 })
  await page.mouse.up({ button: 'middle' })
  for (let i = 0; i < 4; i++) await page.mouse.wheel(0, 240)
  const left = (await restingCamera(page))!
  await page.keyboard.press('ControlOrMeta+s')
  const saveAnyway = page.getByRole('button', { name: /^save( anyway)?$/i })
  await page.waitForTimeout(500)
  if (await saveAnyway.count() > 0) await saveAnyway.first().click()
  await page.waitForFunction(() => window.__sv!.written.length === 1)
  const saved = await page.evaluate(() => window.__sv!.written[0])

  await page.reload()
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
  await openViaMenu(page, 'box.skp', saved)
  await page.waitForTimeout(800)
  const opened = await page.evaluate(() => window.__hew_test!.getCameraState()!)
  // The eye is where it was left. (The orbit target may move along the view
  // direction on open, so it is not compared.)
  for (let i = 0; i < 3; i++) expect(opened.eye[i]).toBeCloseTo(left.eye[i], 3)
  expect(opened.projection).toBe(left.projection)
  expect(opened.fovDeg).toBeCloseTo(left.fovDeg, 3)
  await expect(page).not.toHaveTitle(/^\u2022/)
})
