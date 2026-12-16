import { test, expect } from '@playwright/test'
import {
  boot,
  dontSave,
  earlierDocument,
  GOOD_SKP,
  holdFrames,
  menu,
  overlay,
  releaseFrames,
  serve,
} from './helpers/failedOpen'

/**
 * A mutating live-API frame sent while a file is being opened is held and
 * runs once the open has ended.
 * When the open lands, that frame edits the NEW document, and the unsaved
 * mark of that edit must survive the open's own commit of the session: a
 * document with an unsaved edit that reads as clean is skipped by the close
 * prompt and by the autosave.
 */

test.setTimeout(120_000)

test('a frame held during an open that lands leaves the new document marked unsaved', async ({ page }) => {
  await boot(page)
  await earlierDocument(page, { waitForAutosave: false })
  await serve(page, 'box.skp', GOOD_SKP())
  await holdFrames(page)
  await menu(page, 'File', 'Open…')
  await dontSave(page)
  await expect(overlay(page)).toBeVisible({ timeout: 15_000 })

  await page.evaluate(() => {
    const h = window.__hew_test!
    const win = window as unknown as { __frameReply: Promise<unknown> }
    win.__frameReply = Promise.resolve(
      h.apiDispatch({
        method: 'hew.sketch.draw_rect',
        params: { plane: { ground: true }, corner_a: [60, 0, 0], corner_b: [61, 1, 0] },
      }),
    )
  })

  await releaseFrames(page)
  const report = page.getByRole('dialog', { name: /open report/i })
  await expect(report).toBeVisible({ timeout: 30_000 })
  await report.getByRole('button', { name: 'OK' }).click()
  await page.evaluate(() => (window as unknown as { __frameReply: Promise<unknown> }).__frameReply)

  // The frame ran on the opened document: it has one more undo step than the
  // fresh open. Its unsaved mark is on the title.
  await expect.poll(() => page.evaluate(() => window.__hew_test!.canUndo())).toBe(true)
  await expect(page).toHaveTitle(/^• box\.skp — Hew$/)
})
