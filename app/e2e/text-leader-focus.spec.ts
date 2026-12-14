import { test, expect } from '@playwright/test'
import { isMac } from './helpers/platform'

/**
 * The Text tool's leader editor takes keyboard focus the moment it opens:
 * after the placing click, typing lands in it with no extra click, and Enter
 * commits. Real mouse events and real key presses only (no `fill`, which
 * focuses the field itself and would hide the defect).
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, {
    timeout: 15_000,
  })
})

test('Text tool: the leader editor has focus when it opens, so typing lands in it', async ({ page }) => {
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.setCamera({ position: [6, -8, 6], target: [1, 1, 0.5], fovDeg: 45 })
    h.drawBox([0, 0, 0], [2, 2, 0], 1)
  })
  const canvas = await page.locator('canvas').first().boundingBox()
  if (canvas === null) throw new Error('no canvas')
  const anchorWorld: [number, number, number] = [2, 0, 1]
  const p = await page.evaluate((w) => window.__hew_test!.worldToScreen(w), anchorWorld)
  const anchor = { x: canvas.x + p.x, y: canvas.y + p.y }
  const click = async (pt: { x: number; y: number }) => {
    await page.mouse.move(pt.x, pt.y)
    await page.mouse.down()
    await page.mouse.up()
  }

  await page.keyboard.press(isMac ? 'Meta+/' : 'Control+k')
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  await expect(palette).toBeVisible()
  await palette.getByRole('textbox', { name: 'Search' }).fill('Text')
  await palette.getByRole('option', { name: /^Text\b/ }).first().click()
  await expect(page.getByText('Click a face, edge, or point to anchor the leader text.')).toBeVisible()
  await click(anchor)
  await click({ x: anchor.x, y: anchor.y - 90 })

  const editor = page.getByTestId('annotation-editor')
  await expect(editor).toBeVisible()
  await expect(editor).toBeFocused()
  // Let the settle frame pass: focus must survive it, not just appear.
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))))
  await expect(editor).toBeFocused()

  await page.keyboard.type('Ships loose')
  await expect(editor).toHaveValue('Ships loose')
  await page.keyboard.press('Enter')
  await expect(editor).not.toBeVisible()
})
