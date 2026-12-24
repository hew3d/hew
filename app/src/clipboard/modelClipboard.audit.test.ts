/**
 * Audit test (area G): the clipboard as a second desktop window reads it.
 * The shell stands in as one shared byte buffer, as `clipboard_set` and
 * `clipboard_get` are.
 */

import { describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({ bytes: new ArrayBuffer(0) }))
vi.mock('../io/fileHost', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../io/fileHost')>()),
  isTauri: true,
}))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: async (cmd: string, body?: Uint8Array) => {
    if (cmd === 'clipboard_set') shell.bytes = Uint8Array.from(body!).buffer
    return cmd === 'clipboard_get' ? shell.bytes : undefined
  },
}))

import { clearClipboard, getClipboard, refreshClipboardFromShell, setClipboardBytes } from './modelClipboard'

describe('a copy read in another window', () => {
  it('G6: still knows where it was copied from, so Paste In Place lands there', async () => {
    const affine = [1, 0, 0, 5, 0, 1, 0, 2, 0, 0, 1, 0]
    await setClipboardBytes(Uint8Array.of(1, 2, 3, 4), 1, ['object'], 'a', affine)
    clearClipboard() // the other window holds nothing of its own
    await refreshClipboardFromShell()
    expect(getClipboard()?.placementAffine).toEqual(affine)
  })
})

describe('the same shape copied from two places', () => {
  it('the place of the newer copy wins, though the item bytes are the same', async () => {
    const at = (x: number) => [1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 0]
    const bytes = Uint8Array.of(1, 2, 3, 4)
    await setClipboardBytes(bytes, 1, ['object'], 'b', at(9))
    const otherWindow = shell.bytes
    await setClipboardBytes(bytes, 1, ['object'], 'a', at(1))
    // The other window copies the same shape after this one did.
    shell.bytes = otherWindow
    await refreshClipboardFromShell()
    expect(getClipboard()?.placementAffine).toEqual(at(9))
    expect(Array.from(getClipboard()!.bytes)).toEqual([1, 2, 3, 4])
  })
})
