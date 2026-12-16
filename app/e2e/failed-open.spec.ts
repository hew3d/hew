import { test, expect, type Page } from '@playwright/test'
import {
  autosaved,
  boot,
  COULD_NOT_READ,
  DAMAGED_SKP,
  dontSave,
  earlierDocument,
  expectEarlierDocumentKept,
  GARBAGE_GLB,
  GARBAGE_STL,
  menu,
  NOT_XML,
  recoverySnapshot,
  serve,
  snapshot,
  toastWith,
  waitReady,
} from './helpers/failedOpen'

/**
 * A failed open keeps the document. Every way to open or import a file as the document is
 * driven with a file the kernel refuses LATE, after the app has started to
 * replace the document, over an earlier document that has content, a name,
 * an unsaved mark and an autosave snapshot. After the refusal the failure
 * toast shows and the earlier document is as it was: name, unsaved mark,
 * content, undo history and recovery snapshot, with no change to anything
 * else.
 *
 * One test per entry point: File > Open, a dropped .skp, the web recents
 * shelf, Revert to Saved, and File > Import of a .skp, .dae, glTF and STL.
 * Each fails on today's app, which loads a blank document before the file is
 * read and leaves it blank when the read fails. The .skp input is built in
 * helpers/failedOpen.ts from a committed fixture.
 */

test.setTimeout(120_000)

/** The file picker routes through one of these menus, with the real UI. */
async function openThroughMenu(page: Page): Promise<void> {
  await menu(page, 'File', 'Open…')
}
async function importThroughMenu(page: Page): Promise<void> {
  await menu(page, 'File', 'Import…')
}

test('File > Open of a .skp the reader refuses late keeps the earlier document', async ({ page }) => {
  await boot(page)
  const before = await earlierDocument(page)
  const stored = await recoverySnapshot(page)

  await serve(page, 'damaged.skp', DAMAGED_SKP())
  await openThroughMenu(page)
  await dontSave(page)

  await expect(toastWith(page, COULD_NOT_READ)).toBeVisible({ timeout: 30_000 })
  await expect(page.getByRole('dialog', { name: /open report/i })).toHaveCount(0)
  await expectEarlierDocumentKept(page, before, stored)
})

test('dropping a .skp the reader refuses late keeps the earlier document', async ({ page }) => {
  await boot(page)
  const before = await earlierDocument(page)
  const stored = await recoverySnapshot(page)

  // A real drop event over the viewport, carrying the file as a browser does.
  await page.evaluate((bytes) => {
    // A synthetic drop's items never answer `getAsFileSystemHandle` (it waits
    // on a real drag); take the path a browser without it takes: no handle,
    // so Save would ask where.
    ;(DataTransferItem.prototype as { getAsFileSystemHandle?: unknown }).getAsFileSystemHandle = undefined
    const file = new File([new Uint8Array(bytes)], 'damaged.skp')
    const data = new DataTransfer()
    data.items.add(file)
    const target = document.querySelector('canvas')!
    target.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: data, clientX: 300, clientY: 300 }))
  }, DAMAGED_SKP())
  await dontSave(page)

  await expect(toastWith(page, COULD_NOT_READ)).toBeVisible({ timeout: 30_000 })
  await expectEarlierDocumentKept(page, before, stored)
})

test('opening a .skp the reader refuses late from the recents shelf keeps the earlier document', async ({ page }) => {
  await boot(page)
  // The shelf holds the damaged file, as it would after a good copy was
  // opened and the file on disk was damaged since. (Seeded straight into the
  // shelf's store: a refused file is never recorded by an open.)
  await page.evaluate(async (bytes) => {
    const db: IDBDatabase = await new Promise((res, rej) => {
      const req = indexedDB.open('hew-recents', 2)
      req.onupgradeneeded = () => {
        if (!req.result.objectStoreNames.contains('recents')) req.result.createObjectStore('recents', { keyPath: 'id' })
      }
      req.onsuccess = () => res(req.result)
      req.onerror = () => rej(req.error)
    })
    await new Promise<void>((res, rej) => {
      const tx = db.transaction('recents', 'readwrite')
      tx.objectStore('recents').put({
        id: 'damaged-1',
        bytes: new Uint8Array(bytes),
        name: 'damaged.skp',
        timestamp: Date.now(),
        source: 'open',
        format: 'skp2017',
      })
      tx.oncomplete = () => res()
      tx.onerror = () => rej(tx.error)
    })
    db.close()
    localStorage.removeItem('hew.settings.showWelcome')
  }, DAMAGED_SKP())
  await page.reload()
  await waitReady(page)

  // The shelf is on the Welcome screen of a fresh launch. The earlier
  // document is made behind it, as the harness can (the shelf is reachable
  // from nowhere else on the web).
  const welcome = page.getByRole('dialog', { name: /welcome to hew/i })
  await expect(welcome).toBeVisible()
  await page.evaluate(() => {
    const h = window.__hew_test!
    h.drawBox([0, 0, 0], [1, 1, 0], 1)
    h.drawBox([4, 0, 0], [5, 1, 0], 1)
  })
  await expect(page).toHaveTitle(/^• Untitled — Hew$/)
  await autosaved(page)
  const before = await snapshot(page)
  const stored = await recoverySnapshot(page)

  await welcome.getByText('damaged.skp').first().click()

  await expect(toastWith(page, COULD_NOT_READ)).toBeVisible({ timeout: 30_000 })
  await expectEarlierDocumentKept(page, before, stored)
})

test('Revert to Saved onto a .skp the reader now refuses keeps the unsaved changes', async ({ page }) => {
  await boot(page)
  const before = await earlierDocument(page)
  const stored = await recoverySnapshot(page)

  // The file on disk is damaged after it was opened.
  await page.evaluate((bytes) => {
    const fo = window.__fo!
    fo.handleBytes[fo.lastHandle] = bytes
  }, DAMAGED_SKP())

  await menu(page, 'File', 'Revert to Saved')
  await page.getByRole('dialog', { name: 'Revert to Saved?' }).getByRole('button', { name: 'Revert' }).click()

  await expect(toastWith(page, COULD_NOT_READ)).toBeVisible({ timeout: 30_000 })
  await expect(toastWith(page, 'Reverted to the saved file.')).toHaveCount(0)
  await expectEarlierDocumentKept(page, before, stored)
})

for (const input of [
  { label: '.skp', name: 'damaged.skp', bytes: DAMAGED_SKP, reason: COULD_NOT_READ },
  { label: '.dae', name: 'broken.dae', bytes: NOT_XML, reason: undefined },
  { label: 'glTF', name: 'broken.glb', bytes: GARBAGE_GLB, reason: undefined },
  { label: 'STL', name: 'garbage.stl', bytes: GARBAGE_STL, reason: undefined },
] as const) {
  test(`File > Import of a ${input.label} the importer refuses keeps the earlier document`, async ({ page }) => {
    await boot(page)
    const before = await earlierDocument(page)
    const stored = await recoverySnapshot(page)

    await serve(page, input.name, input.bytes())
    await importThroughMenu(page)
    await dontSave(page)
    if (input.label === 'STL') {
      // STL carries no units: the person answers the dialog first.
      const chooser = page.getByRole('dialog', { name: /stl import units/i })
      await expect(chooser).toBeVisible()
      await chooser.getByRole('button', { name: /^import$/i }).click()
    }

    await expect(toastWith(page, input.reason ?? /Import failed/)).toBeVisible({ timeout: 30_000 })
    await expect(page.getByRole('dialog', { name: /import report/i })).toHaveCount(0)
    await expectEarlierDocumentKept(page, before, stored)
  })
}
