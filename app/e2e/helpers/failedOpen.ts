/**
 * Shared pieces for the failed-open specs (`failed-open.spec.ts`,
 * `failed-open-during.spec.ts`): an open or import that the kernel refuses
 * LATE, after the app has already started replacing the document, must leave
 * the earlier document exactly as it was.
 *
 * What lives here:
 *
 * - the damaged inputs, built in the spec from committed fixtures (no second
 *   binary is committed);
 * - the File System Access stubs (open picker with a live per-handle byte
 *   getter so Revert can read different bytes than the open did, save picker,
 *   a writable whose close can be stalled so a save stays in flight);
 * - an animation-frame gate, which holds an open between its steps so a spec
 *   can act while the overlay is up;
 * - the "earlier document" builder and the snapshot every spec compares
 *   against, including the autosave recovery snapshot read straight from
 *   IndexedDB.
 */

import { expect, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

declare global {
  interface Window {
    __hew_test?: import('../../src/test/harness').HewTestHarness
    __fo?: FoState
  }
}

/** In-page state of the stubs; installed by `installStubs`. */
export interface FoState {
  /** What the next open or import picker serves. */
  pickName: string
  pickBytes: number[]
  /** Live bytes per open-picker handle id; a handle's `getFile` reads these
   * at call time, so a spec can change a file on "disk" after the open. */
  handleBytes: Record<string, number[]>
  /** Id of the handle the last open pick returned. */
  lastHandle: string
  /** Name the next save picker returns. */
  saveName: string
  written: Array<{ handle: string; name: string; bytes: number[] }>
  /** While true, a writable's `close` waits for `releaseWrites()`. */
  stallWrites: boolean
  stalledWrites: number
  releaseWrites: () => void
  /** The animation-frame gate. */
  gate: { held: boolean; queued: Array<FrameRequestCallback>; release: () => void }
}

// ---------------------------------------------------------------- inputs

const fromRepo = (rel: string): number[] => Array.from(readFileSync(resolve(process.cwd(), rel)))

/** A good .skp: the 2017-container box the other .skp specs open. */
export const GOOD_SKP = (): number[] => fromRepo('e2e/fixtures/skp/box.skp')

/**
 * The one late-refusing .skp: the skp-import crate's `box-component.skp` with
 * 64 bytes of 0xff written at offset 10,752. `import_begin` accepts it and
 * `ImportJob::finish` refuses it as `SkpError::Unreadable` ("could not read
 * the model"), inside `open_skp_step`, after the app's blank load. The offset
 * and length are pinned against reader changes by
 * `crates/skp-import/tests/import_specs.rs:370-388`; keep them in step with
 * that test, here and nowhere else.
 */
const DAMAGE_OFFSET = 10_752
const DAMAGE_LENGTH = 64
export const DAMAGED_SKP = (): number[] => {
  const bytes = fromRepo('../crates/skp-import/tests/fixtures/box-component.skp')
  bytes.fill(0xff, DAMAGE_OFFSET, DAMAGE_OFFSET + DAMAGE_LENGTH)
  return bytes
}

/** What each importer refuses, per `checks.md` B. */
export const NOT_XML = (): number[] => Array.from(new TextEncoder().encode('this is not a COLLADA file, not even XML'))
export const GARBAGE_GLB = (): number[] => Array.from({ length: 64 }, (_, i) => (i * 37 + 11) & 0xff)
export const GARBAGE_STL = (): number[] => fromRepo('../crates/stl-import/tests/fixtures/garbage.stl')

/** The failure toast of a damaged .skp names this. */
export const COULD_NOT_READ = /could not read the model/i

// ---------------------------------------------------------------- stubs

/**
 * Installs, for every page of the context: both File System Access pickers,
 * a refusing directory picker (a COLLADA import offers one), and the frame
 * gate. Call before the first `goto`.
 */
export async function installStubs(page: Page): Promise<void> {
  await page.context().addInitScript(() => {
    const state = {
      pickName: '',
      pickBytes: [] as number[],
      handleBytes: {} as Record<string, number[]>,
      lastHandle: '',
      saveName: 'Saved.skp',
      written: [] as Array<{ handle: string; name: string; bytes: number[] }>,
      stallWrites: false,
      stalledWrites: 0,
      pendingReleases: [] as Array<() => void>,
      releaseWrites: () => {
        state.stallWrites = false
        for (const r of state.pendingReleases.splice(0)) r()
      },
      gate: {
        held: false,
        queued: [] as FrameRequestCallback[],
        release: () => {},
      },
    }
    const nativeRaf = window.requestAnimationFrame.bind(window)
    window.requestAnimationFrame = (cb: FrameRequestCallback): number => {
      if (!state.gate.held) return nativeRaf(cb)
      state.gate.queued.push(cb)
      return -state.gate.queued.length
    }
    state.gate.release = () => {
      state.gate.held = false
      for (const cb of state.gate.queued.splice(0)) nativeRaf(cb)
    }
    window.__fo = state as unknown as NonNullable<Window['__fo']>

    const handleFor = (id: string, name: string, read: () => number[]) => ({
      kind: 'file',
      name,
      getFile: async () => {
        const buf = new Uint8Array(read())
        return { name, arrayBuffer: async () => buf.buffer }
      },
      queryPermission: async () => 'granted',
      requestPermission: async () => 'granted',
      createWritable: async () => {
        const chunks: number[] = []
        return {
          write: async (data: ArrayBufferView | ArrayBuffer) => {
            const view = data instanceof ArrayBuffer ? new Uint8Array(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
            for (const b of view) chunks.push(b)
          },
          close: async () => {
            if (state.stallWrites) {
              state.stalledWrites += 1
              await new Promise<void>((resolveStall) => state.pendingReleases.push(resolveStall))
              state.stalledWrites -= 1
            }
            state.written.push({ handle: id, name, bytes: chunks })
          },
        }
      },
    })
    let seq = 0
    // @ts-expect-error test override of the File System Access API
    window.showOpenFilePicker = async () => {
      const id = `open-${++seq}`
      state.handleBytes[id] = state.pickBytes
      state.lastHandle = id
      return [handleFor(id, state.pickName, () => state.handleBytes[id]!)]
    }
    // @ts-expect-error test override of the File System Access API
    window.showSaveFilePicker = async () => handleFor(`save-${++seq}`, state.saveName, () => [])
    // A COLLADA import offers a texture folder; decline it as a person may.
    // @ts-expect-error test override of the File System Access API
    window.showDirectoryPicker = async () => {
      throw new DOMException('declined', 'AbortError')
    }
  })
}

export async function boot(page: Page): Promise<void> {
  await installStubs(page)
  await page.goto('/')
  await waitReady(page)
}

export async function waitReady(page: Page): Promise<void> {
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 20_000 })
}

/** What the next open or import picker serves. */
export async function serve(page: Page, name: string, bytes: number[]): Promise<void> {
  await page.evaluate(([n, b]) => {
    window.__fo!.pickName = n as string
    window.__fo!.pickBytes = b as number[]
  }, [name, bytes] as [string, number[]])
}

export const holdFrames = (page: Page): Promise<void> => page.evaluate(() => { window.__fo!.gate.held = true })
export const releaseFrames = (page: Page): Promise<void> => page.evaluate(() => window.__fo!.gate.release())

// ---------------------------------------------------------------- menus

export async function menu(page: Page, bar: string, item: string): Promise<void> {
  await page.getByTestId('menu-bar').getByRole('button', { name: bar, exact: true }).click()
  await page.getByText(item, { exact: true }).click()
}

/** The unsaved-changes dialog a replacing open raises over a dirty document:
 * the person discards, as the task's own words say ("the open replaces it"). */
export async function dontSave(page: Page): Promise<void> {
  const dialog = page.getByRole('dialog', { name: 'Unsaved changes' })
  await expect(dialog).toBeVisible()
  await dialog.getByRole('button', { name: /Don.t Save/ }).click()
  await expect(dialog).toHaveCount(0)
}

/** The overlay an open or import shows while it works. */
export const overlay = (page: Page) => page.locator('[role="status"][aria-busy="true"]')

// ---------------------------------------------------------------- the earlier document

export interface Snapshot {
  title: string
  objectCount: number
  objectIds: string[]
  modelHash: string
  undoDepth: number
  redoDepth: number
  canUndo: boolean
}

export async function snapshot(page: Page): Promise<Snapshot> {
  const [title, state] = await Promise.all([
    page.title(),
    page.evaluate(() => {
      const h = window.__hew_test!
      return {
        objectCount: h.getObjectCount(),
        objectIds: h.getObjectIds(),
        modelHash: h.getModelStateHash(),
        undoDepth: h.getUndoDepth(),
        redoDepth: h.getRedoDepth(),
        canUndo: h.canUndo(),
      }
    }),
  ])
  return { title, ...state }
}

/**
 * The earlier document: box.skp opened through the real menu (bound to its
 * file handle, title `box.skp`), then one more box drawn, so it has content,
 * a name and the unsaved mark. Returns once the autosave has written its
 * recovery snapshot, so a spec can tell that snapshot is untouched.
 */
export async function earlierDocument(page: Page, opts?: { waitForAutosave?: boolean }): Promise<Snapshot> {
  await serve(page, 'box.skp', GOOD_SKP())
  await menu(page, 'File', 'Open…')
  const report = page.getByRole('dialog', { name: /open report/i })
  await expect(report).toBeVisible({ timeout: 20_000 })
  await report.getByRole('button', { name: 'OK' }).click()
  await expect(report).toHaveCount(0)
  await expect(page).toHaveTitle(/^box\.skp — Hew$/)
  await page.evaluate(() => window.__hew_test!.drawBox([40, 40, 0], [41, 41, 0], 1))
  await expect(page).toHaveTitle(/^• box\.skp — Hew$/)
  if (opts?.waitForAutosave !== false) await autosaved(page)
  return snapshot(page)
}

/** Waits for the autosave tick (12 s) to store a snapshot of the document as
 * it stands now. */
export async function autosaved(page: Page): Promise<RecoverySnapshotInfo> {
  const since = Date.now() - 1_000
  let found: RecoverySnapshotInfo | null = null
  await expect
    .poll(
      async () => {
        found = await recoverySnapshot(page)
        return found !== null && found.savedAt >= since
      },
      { timeout: 45_000, message: 'the autosave never wrote a recovery snapshot' },
    )
    .toBe(true)
  return found!
}

export interface RecoverySnapshotInfo {
  slot: string
  name: string
  savedAt: number
  size: number
  digest: string
}

/** The web recovery store's snapshot for this tab, read from IndexedDB, or
 * null when there is none. (`#src` and `#src-page` records are sources.) */
export function recoverySnapshot(page: Page): Promise<RecoverySnapshotInfo | null> {
  return page.evaluate(async () => {
    const db: IDBDatabase | null = await new Promise((res) => {
      const req = indexedDB.open('hew-recovery')
      req.onsuccess = () => res(req.result)
      req.onerror = () => res(null)
      req.onupgradeneeded = () => {
        req.transaction?.abort()
        res(null)
      }
    })
    if (db === null || !db.objectStoreNames.contains('snapshot')) return null
    const read = <T,>(req: IDBRequest<T>): Promise<T> =>
      new Promise((res, rej) => {
        req.onsuccess = () => res(req.result)
        req.onerror = () => rej(req.error)
      })
    const tx = db.transaction('snapshot', 'readonly')
    const store = tx.objectStore('snapshot')
    const keys = (await read(store.getAllKeys())) as string[]
    for (const key of keys) {
      if (String(key).includes('#src')) continue
      const rec = (await read(store.get(key))) as { bytes?: Uint8Array; meta?: { name: string; savedAt: number } } | undefined
      if (rec?.bytes === undefined || rec.meta === undefined) continue
      const hash = await crypto.subtle.digest('SHA-256', rec.bytes as BufferSource)
      db.close()
      return {
        slot: String(key),
        name: rec.meta.name,
        savedAt: rec.meta.savedAt,
        size: rec.bytes.byteLength,
        digest: Array.from(new Uint8Array(hash)).map((b) => b.toString(16).padStart(2, '0')).join(''),
      }
    }
    db.close()
    return null
  })
}

/** The toast that carries `text`. */
export const toastWith = (page: Page, text: RegExp | string) => page.getByTestId('toast').filter({ hasText: text })

/**
 * After a late refusal the earlier document is as it was: same name and
 * unsaved mark (the title carries both), same content, same undo history,
 * and its autosave snapshot is still stored, byte for byte. Undo still works.
 */
export async function expectEarlierDocumentKept(
  page: Page,
  before: Snapshot,
  snapshotBefore: RecoverySnapshotInfo | null,
): Promise<void> {
  const after = await snapshot(page)
  expect(after.title, 'name and unsaved mark').toBe(before.title)
  expect(after.objectCount, 'object count').toBe(before.objectCount)
  expect(after.objectIds, 'objects').toEqual(before.objectIds)
  expect(after.modelHash, 'document content').toBe(before.modelHash)
  expect(after.undoDepth, 'undo history').toBe(before.undoDepth)
  expect(after.redoDepth, 'redo history').toBe(before.redoDepth)
  expect(after.canUndo, 'can undo').toBe(true)
  if (snapshotBefore !== null) {
    const kept = await recoverySnapshot(page)
    expect(kept, 'the recovery snapshot is still stored').not.toBeNull()
    expect(kept!.name, 'recovery snapshot name').toBe(snapshotBefore.name)
    expect(kept!.digest, 'recovery snapshot bytes').toBe(snapshotBefore.digest)
  }
  // Undo still works: it removes the box drawn after the open, and redo
  // puts it back.
  await page.evaluate(() => window.__hew_test!.undo())
  expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(before.objectCount - 1)
  await page.evaluate(() => window.__hew_test!.redo())
  expect(await page.evaluate(() => window.__hew_test!.getObjectCount())).toBe(before.objectCount)
}
