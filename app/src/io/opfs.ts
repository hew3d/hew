/**
 * Directory-handle helpers shared by the browser stores that keep files in
 * the origin-private file system (or a picked folder, which speaks the same
 * handle API).
 */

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
  const handle = await dir.getFileHandle(base, { create: true })
  const writable = await handle.createWritable()
  // Copy into a fresh ArrayBuffer-backed view: `bytes` may be a view into a
  // larger (or SharedArrayBuffer-backed, on some wasm paths) buffer, which
  // FileSystemWritableFileStream.write would either over-write or reject.
  await writable.write(new Uint8Array(bytes).buffer as ArrayBuffer)
  await writable.close()
}
