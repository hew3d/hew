import { test, expect } from '@playwright/test'
import {
  boot,
  COULD_NOT_READ,
  DAMAGED_SKP,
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
  snapshot,
  toastWith,
} from './helpers/failedOpen'

/**
 * What happens to the earlier document WHILE a file is being opened, and what
 * is written for it.
 *
 * An open that is refused late is held between its steps with the animation
 * frame gate (helpers/failedOpen.ts), so a spec can act while the overlay is
 * up, with real events, and then let the open run into its refusal.
 *
 *  - held keys: Undo, Redo, Delete and a palette command pressed while an
 *    open is pending reach nothing: no toast, no change to the earlier
 *    document;
 *  - a save started before the open wrote the earlier document, and the
 *    document is the saved one afterward;
 *  - a mutating frame sent on the live API during the open is held and runs
 *    afterward, on the earlier document.
 */

test.setTimeout(120_000)

/** Starts the refused open and stops it between steps, overlay up. */
async function startHeldOpen(page: import('@playwright/test').Page): Promise<void> {
  await serve(page, 'damaged.skp', DAMAGED_SKP())
  await holdFrames(page)
  await menu(page, 'File', 'Open…')
  await dontSave(page)
  await expect(overlay(page)).toBeVisible({ timeout: 15_000 })
}

test('keys pressed while an open is pending change nothing and raise no toast', async ({ page }) => {
  await boot(page)
  const before = await earlierDocument(page)
  const stored = await recoverySnapshot(page)
  await page.evaluate(() => window.__hew_test!.selectAll())

  await startHeldOpen(page)
  const selection = await page.evaluate(() => window.__hew_test!.getSelection())
  expect(selection.length).toBeGreaterThan(0)

  // Undo, Redo, Delete and a palette command, each a real key event.
  await page.keyboard.press('ControlOrMeta+z')
  await page.keyboard.press('ControlOrMeta+Shift+z')
  await page.keyboard.press('Delete')
  await page.keyboard.press('Backspace')
  await page.keyboard.press('ControlOrMeta+k')
  await page.keyboard.type('undo')
  await page.keyboard.press('Enter')
  // The events landed while the overlay was up.
  await expect(overlay(page)).toBeVisible()

  const during = await snapshot(page)
  expect(during.title, 'title while the open is pending').toBe(before.title)
  expect(during.objectIds, 'objects while the open is pending').toEqual(before.objectIds)
  expect(during.modelHash, 'document while the open is pending').toBe(before.modelHash)
  expect(during.undoDepth, 'undo history while the open is pending').toBe(before.undoDepth)
  expect(during.redoDepth, 'redo history while the open is pending').toBe(before.redoDepth)
  expect(await page.getByTestId('toast').count(), 'no toast while the open is pending').toBe(0)

  await releaseFrames(page)
  await expect(toastWith(page, COULD_NOT_READ)).toBeVisible({ timeout: 30_000 })
  // Only the open's own failure toast: nothing a held key raised.
  await expect(page.getByTestId('toast')).toHaveCount(1)
  await expectEarlierDocumentKept(page, before, stored)
})

test('a save started before the open writes the earlier document, which stays saved', async ({ page, context }) => {
  await boot(page)
  const before = await earlierDocument(page)

  // Ctrl+S on the document bound to box.skp: the bytes are taken at once; the
  // write to the file is held at its last step so the save is still in flight
  // when the open starts.
  await page.evaluate(() => { window.__fo!.stallWrites = true })
  await page.keyboard.press('ControlOrMeta+s')
  await expect.poll(() => page.evaluate(() => window.__fo!.stalledWrites)).toBe(1)

  await startHeldOpen(page)
  // Let the write land while the open is pending, then let the open run.
  await page.evaluate(() => window.__fo!.releaseWrites())
  await expect.poll(() => page.evaluate(() => window.__fo!.written.length)).toBe(1)
  await releaseFrames(page)
  await expect(toastWith(page, COULD_NOT_READ)).toBeVisible({ timeout: 30_000 })

  // The file written is the earlier document as it was saved: opened in a
  // fresh page it has both boxes.
  const written = await page.evaluate(() => window.__fo!.written[0]!)
  expect(written.handle).toMatch(/^open-/)
  const second = await context.newPage()
  await second.goto('/')
  await second.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
  await serve(second, 'box.skp', written.bytes)
  await menu(second, 'File', 'Open…')
  const report = second.getByRole('dialog', { name: /open report/i })
  await expect(report).toBeVisible({ timeout: 20_000 })
  expect(await second.evaluate(() => window.__hew_test!.getObjectCount())).toBe(before.objectCount)
  await second.close()

  // The document the person has is that saved document: its name, its
  // content, and now no unsaved mark; no save toast of any kind.
  await expect(page).toHaveTitle(/^box\.skp — Hew$/)
  const after = await snapshot(page)
  expect(after.objectIds).toEqual(before.objectIds)
  expect(after.modelHash).toBe(before.modelHash)
  await expect(toastWith(page, /Save (failed|was canceled)/)).toHaveCount(0)
  await expect(toastWith(page, /Saved|saved/)).toHaveCount(0)
})

test('a mutating live-API frame sent during the open runs after it, on the earlier document', async ({ page }) => {
  await boot(page)
  const before = await earlierDocument(page)
  const stored = await recoverySnapshot(page)

  await startHeldOpen(page)

  // A frame from a client of the live API (the harness is its connection in a
  // web window): a mutating call, sent while the overlay is up. Held or run,
  // the caller gets its answer; here it is read after the open has ended.
  const during = await page.evaluate(() => {
    const h = window.__hew_test!
    const win = window as unknown as { __frameReply: Promise<unknown> }
    try {
      win.__frameReply = Promise.resolve(
        h.apiDispatch({
          method: 'hew.sketch.draw_rect',
          params: { plane: { ground: true }, corner_a: [60, 0, 0], corner_b: [61, 1, 0] },
        }),
      )
    } catch (err) {
      win.__frameReply = Promise.reject(err)
    }
    return { undoDepth: h.getUndoDepth(), modelHash: h.getModelStateHash() }
  })
  // Held: the document it was meant for has not changed yet.
  expect(during.undoDepth, 'a mutating frame waits for the open').toBe(before.undoDepth)
  expect(during.modelHash).toBe(before.modelHash)

  await releaseFrames(page)
  await expect(toastWith(page, COULD_NOT_READ)).toBeVisible({ timeout: 30_000 })

  // It ran afterward, once, on the earlier document: one more undo step and
  // the rectangle; the rest as it was.
  const reply = (await page.evaluate(() => (window as unknown as { __frameReply: Promise<unknown> }).__frameReply)) as {
    result?: unknown
    error?: unknown
  }
  expect(reply.error, 'the frame was answered without an error').toBeUndefined()
  await expect.poll(() => page.evaluate(() => window.__hew_test!.getUndoDepth())).toBe(before.undoDepth + 1)
  const after = await snapshot(page)
  expect(after.title).toBe(before.title)
  expect(after.objectIds).toEqual(before.objectIds)
  expect(after.modelHash).not.toBe(before.modelHash)
  expect(await recoverySnapshot(page)).not.toBeNull()
  expect(stored).not.toBeNull()
})

// A good file opened over the same document still replaces it, as before
// (the guard on the refused path must not cost the working one).
test('a good .skp opened over the earlier document still replaces it', async ({ page }) => {
  await boot(page)
  await earlierDocument(page, { waitForAutosave: false })
  await serve(page, 'box.skp', GOOD_SKP())
  await menu(page, 'File', 'Open…')
  await dontSave(page)
  const report = page.getByRole('dialog', { name: /open report/i })
  await expect(report).toBeVisible({ timeout: 20_000 })
  await report.getByRole('button', { name: 'OK' }).click()
  await expect(page).toHaveTitle(/^box\.skp — Hew$/)
  expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(1)
})
