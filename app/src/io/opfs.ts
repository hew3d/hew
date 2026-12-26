/**
 * Directory-handle helpers shared by the browser stores that keep files in
 * the origin-private file system (or a picked folder, which speaks the same
 * handle API).
 */

import { memoryDirectory } from './memoryDirectory'

export async function subdir(
  root: FileSystemDirectoryHandle,
  name: string,
  create: boolean,
): Promise<FileSystemDirectoryHandle | null> {
  try {
    return await root.getDirectoryHandle(name, { create })
  } catch {
    return null
  }
}

let privateRoot: FileSystemDirectoryHandle | null = null

/**
 * The origin-private file system, or in a private window a directory held in
 * memory: there WebKit refuses every call, and the window's other storage is
 * gone when it closes anyway. The memory root lasts until the page does.
 * Any other failure is the caller's: a person's kept files must never be
 * swapped for an empty directory because one call failed.
 */
export async function originRoot(): Promise<FileSystemDirectoryHandle> {
  if (privateRoot !== null) return privateRoot
  try {
    return await navigator.storage.getDirectory()
  } catch (err) {
    if ((err as { name?: unknown }).name !== 'UnknownError' || !(await refusesBlobs())) throw err
    privateRoot ??= memoryDirectory('')
    return privateRoot
  }
}

/** The second sign of a WebKit private window, beside the refused directory:
 * its IndexedDB takes a string and no Blob. A full or failing disk refuses
 * both, and that is not a private window. */
async function refusesBlobs(): Promise<boolean> {
  const name = 'hew-private-window-probe'
  const db = await new Promise<IDBDatabase | null>((resolve) => {
    try {
      const open = indexedDB.open(name, 1)
      open.onupgradeneeded = () => open.result.createObjectStore('probe')
      open.onerror = () => resolve(null)
      open.onsuccess = () => resolve(open.result)
    } catch {
      resolve(null)
    }
  })
  if (db === null) return false
  const takes = (value: unknown) =>
    new Promise<boolean>((resolve) => {
      try {
        const tx = db.transaction('probe', 'readwrite')
        tx.objectStore('probe').put(value, 'probe')
        tx.oncomplete = () => resolve(true)
        tx.onerror = tx.onabort = () => resolve(false)
      } catch {
        resolve(false)
      }
    })
  const refused = (await takes('x')) && !(await takes(new Blob(['x'])))
  db.close()
  indexedDB.deleteDatabase(name)
  return refused
}

/** How many times `readFileIn` opens a file that keeps changing under it. */
const READ_ATTEMPTS = 5

export async function readFileIn(dir: FileSystemDirectoryHandle, base: string): Promise<Uint8Array> {
  const handle = await dir.getFileHandle(base)
  for (let attempt = 1; ; attempt++) {
    const file = await handle.getFile()
    try {
      return new Uint8Array(await file.arrayBuffer())
    } catch (err) {
      // A write that lands between opening and reading, from this tab or
      // another, makes the opened file unreadable; a fresh one reads fine.
      const changed = (err as { name?: unknown }).name === 'NotReadableError'
      if (!changed || attempt === READ_ATTEMPTS) throw err
    }
  }
}

export async function writeFileIn(
  dir: FileSystemDirectoryHandle,
  base: string,
  bytes: Uint8Array,
): Promise<void> {
  // Only a file known to be absent counts as created here; any other
  // answer keeps it from being removed.
  const created = await dir.getFileHandle(base).then(
    () => false,
    (err: unknown) => String(err).includes('NotFoundError'),
  )
  const handle = await dir.getFileHandle(base, { create: true })
  let writable: FileSystemWritableFileStream | null = null
  try {
    writable = await handle.createWritable()
    // Copy into a fresh ArrayBuffer-backed view: `bytes` may be a view into a
    // larger (or SharedArrayBuffer-backed, on some wasm paths) buffer, which
    // FileSystemWritableFileStream.write would either over-write or reject.
    await writable.write(new Uint8Array(bytes).buffer as ArrayBuffer)
    await writable.close()
  } catch (err) {
    await removeIfEmpty(dir, base, handle, writable, created)
    throw err
  }
}

/** After a failed write: an empty file this write created holds nothing but
 * the name it reserved, and would be listed as an unreadable item. A file
 * that was already there, or has contents, is left alone (a failed write
 * never changes them). */
async function removeIfEmpty(
  dir: FileSystemDirectoryHandle,
  base: string,
  handle: FileSystemFileHandle,
  writable: FileSystemWritableFileStream | null,
  created: boolean,
): Promise<void> {
  try {
    await writable?.abort()
  } catch {
    /* already closed or errored */
  }
  try {
    if (created && (await handle.getFile()).size === 0) await dir.removeEntry(base)
  } catch {
    /* the write's own error is the one to report */
  }
}
