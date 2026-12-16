import { test, expect } from '@playwright/test'
import {
  boot,
  dontSave,
  earlierDocument,
  expectEarlierDocumentKept,
  GOOD_SKP,
  holdFrames,
  menu,
  overlay,
  recoverySnapshot,
  releaseFrames,
  serve,
  toastWith,
} from './helpers/failedOpen'

/**
 * An open the app gives up on after the kernel has begun it (a script error
 * between the begin and a step: a paint, a progress update) must end that
 * open. The kernel keeps a begun open until something ends it, and while one
 * is pending it refuses every edit (`DocumentBusy`); the earlier document
 * must stay, intact and editable. See `abandonOpen` in App.tsx.
 */

test.setTimeout(120_000)

test('a script error between the begin and a step ends the open and leaves the earlier document editable', async ({ page }) => {
  await boot(page)
  const before = await earlierDocument(page)
  const stored = await recoverySnapshot(page)

  await serve(page, 'box.skp', GOOD_SKP())
  await holdFrames(page)
  await menu(page, 'File', 'Open…')
  await dontSave(page)
  await expect(overlay(page)).toBeVisible({ timeout: 15_000 })

  // From the first paint after the begin on, the paint helper throws: the
  // progress line then no longer reads like the reading phase it started in.
  await page.evaluate(() => {
    const readText = document.querySelector('[data-testid="open-progress"]')?.textContent ?? ''
    const nativeRaf = window.requestAnimationFrame.bind(window)
    window.requestAnimationFrame = (cb: FrameRequestCallback): number => {
      const now = document.querySelector('[data-testid="open-progress"]')?.textContent ?? ''
      if (now !== readText && now !== '') throw new Error('injected paint failure')
      return nativeRaf(cb)
    }
  })
  await releaseFrames(page)

  await expect(toastWith(page, /injected paint failure/)).toBeVisible({ timeout: 30_000 })
  await expect(overlay(page)).toHaveCount(0)
  await expectEarlierDocumentKept(page, before, stored)

  // The kernel is not left holding the open: an edit goes through.
  const reply = await page.evaluate(() =>
    window.__hew_test!.apiDispatch({
      method: 'hew.sketch.draw_rect',
      params: { plane: { ground: true }, corner_a: [60, 0, 0], corner_b: [61, 1, 0] },
    }),
  )
  expect(JSON.stringify(reply)).not.toContain('DocumentBusy')
  expect(JSON.stringify(reply)).not.toContain('"error"')
})
