import { expect, test } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import { chooseHoldItem, HOLD_ITEM, HOLD_WRITE_ITEM, installHoldPlugin, releaseHold } from './helpers/holdPlugin'

/**
 * The test plugin that holds the document: its menu item makes the window
 * busy, the notice names the command, and the Release button in the plugin's
 * window ends the run. "Hold With a Write" leaves one box behind.
 */

requiresPreview('plugins')
test.setTimeout(120_000)

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

test('hold and release, with and without a write', async ({ page }) => {
  await installHoldPlugin(page)
  const notice = page.getByTestId('busy-notice')
  const objects = () => page.evaluate(() => window.__hew_test!.getObjectCount())
  const busy = () => page.evaluate(() => window.__hew_test!.isBusy())
  const before = await objects()

  for (const [item, added] of [
    [HOLD_ITEM, 0],
    [HOLD_WRITE_ITEM, 1],
  ] as const) {
    await chooseHoldItem(page, item)
    await expect(notice).toContainText(`${item} is working`)
    expect(await busy()).toBe(true)
    await releaseHold(page)
    await expect(notice).toBeHidden()
    expect(await busy()).toBe(false)
    expect(await objects()).toBe(before + added)
  }
})
