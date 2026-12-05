import { test, expect, type Page } from '@playwright/test'

/**
 * A Push/Pull refusal belongs to the face it refused: opening another
 * document takes both the click's toast and the line beside the cursor with
 * it, even when the pointer never moves (File ▸ Open by keyboard). Real keys
 * and clicks; only the file pickers are stubbed.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
    __td?: { blank: number[] }
  }
}

test.skip(({ browserName }) => browserName !== 'chromium', 'pointer-driven spec, chromium only')

type V3 = [number, number, number]

const REFUSAL = /inside a group/

async function toPage(page: Page, w: V3): Promise<{ x: number; y: number }> {
  const canvas = (await page.locator('canvas').first().boundingBox())!
  const p = await page.evaluate((world) => window.__hew_test!.worldToScreen(world as V3), w)
  return { x: canvas.x + p.x, y: canvas.y + p.y }
}

/** A saved (clean) document holding a grouped box, Push/Pull armed, and the
 *  pointer resting on the group's top face. */
async function hoverGroupedFace(page: Page): Promise<void> {
  await page.addInitScript(() => {
    window.__td = { blank: [] }
    const handle = (name: string) => ({
      kind: 'file',
      name,
      getFile: async () => ({ name, arrayBuffer: async () => new Uint8Array(window.__td!.blank).buffer }),
      queryPermission: async () => 'granted',
      requestPermission: async () => 'granted',
      createWritable: async () => ({ write: async () => {}, close: async () => {} }),
    })
    // @ts-expect-error test override of the File System Access API
    window.showOpenFilePicker = async () => [handle('empty.hew')]
    // @ts-expect-error test override of the File System Access API
    window.showSaveFilePicker = async () => handle('group.hew')
  })
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 30_000 })
  await page.evaluate(() => {
    const t = window.__hew_test!
    window.__td!.blank = t.save()
    const a = t.drawBox([0, 0, 0], [1, 1, 0], 1)
    const b = t.drawBox([2, 0, 0], [3, 1, 0], 1)
    t.groupNodes([{ kind: 'object', id: a }, { kind: 'object', id: b }])
    t.setCamera({ position: [3, -4, 3], target: [0.5, 0.5, 0.5], up: [0, 0, 1], fovDeg: 45 })
  })
  await page.waitForTimeout(400)
  // Save, so the open that follows asks nothing and the pointer can stay put.
  await page.keyboard.press('ControlOrMeta+s')
  const saveAs = page.getByRole('dialog', { name: 'Save As' })
  await saveAs.getByRole('radio', { name: /Hew document/ }).check()
  await saveAs.getByRole('button', { name: 'Continue' }).click()
  await expect(saveAs).toHaveCount(0)
  await page.keyboard.press('p')
  const p = await toPage(page, [0.5, 0.5, 1])
  await page.mouse.move(p.x + 4, p.y + 4)
  await page.mouse.move(p.x, p.y, { steps: 3 })
  await expect(page.getByTestId('inference-tip-hint')).toHaveText(REFUSAL)
}

async function openEmptyDocument(page: Page): Promise<void> {
  await page.keyboard.press('ControlOrMeta+o')
  await page.waitForFunction(() => window.__hew_test!.getObjectCount() === 0)
  await page.waitForTimeout(300)
}

test('a refused click’s toast does not outlive its document', async ({ page }) => {
  await hoverGroupedFace(page)
  const toast = page.getByTestId('toast').filter({ hasText: REFUSAL })
  const clickedAt = Date.now()
  await page.mouse.down()
  await page.mouse.up()
  await expect(toast).toHaveCount(1)

  await openEmptyDocument(page)
  const left = await toast.count()
  // The toast times itself out after 7 s: a slower run would prove nothing.
  expect(Date.now() - clickedAt, 'checked within the toast’s own lifetime').toBeLessThan(6_000)
  expect(left).toBe(0)
})

test('the refusal beside a resting cursor does not outlive its document', async ({ page }) => {
  await hoverGroupedFace(page)
  await openEmptyDocument(page)
  expect(await page.getByTestId('inference-tip-hint').allInnerTexts()).toEqual([])
})

test('a toast raised by a load itself still shows', async ({ page }) => {
  await hoverGroupedFace(page)
  await page.mouse.down()
  await page.mouse.up()
  await expect(page.getByTestId('toast').filter({ hasText: REFUSAL })).toHaveCount(1)

  // A load that fails raises its own toast, from the same path a successful
  // open takes; the toast it raises must not be swept away with the old one.
  // The harness throws on a rejected load by contract; the toast is what this checks.
  await page.evaluate(() => {
    try {
      window.__hew_test!.load([1, 2, 3])
    } catch {
      /* expected: the load was rejected */
    }
  })
  await expect(page.getByTestId('toast').filter({ hasNotText: REFUSAL })).toHaveCount(1)
})
