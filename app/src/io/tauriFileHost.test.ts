/**
 * io/tauriFileHost.ts — the desktop host's picture pick: a cancel, a read,
 * and a pick whose bytes cannot be read, which must reject with
 * FileReadError (the FileHost contract) so both shells say so instead of
 * treating it as a cancel.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { FileReadError, UnsupportedFileError, type FileRef } from './fileHost'
import { TauriFileHost, resolveImportPickFromPath } from './tauriFileHost'

const mockInvoke = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke: mockInvoke }))

beforeEach(() => mockInvoke.mockReset())

describe('TauriFileHost.openImage', () => {
  it('answers null when the picker is canceled, reading nothing', async () => {
    mockInvoke.mockResolvedValueOnce(null)
    await expect(new TauriFileHost().openImage()).resolves.toBeNull()
    expect(mockInvoke).toHaveBeenCalledTimes(1)
  })

  it('reads the picked picture, named after its file', async () => {
    mockInvoke.mockResolvedValueOnce('/Users/someone/Pictures/wall.png')
    mockInvoke.mockResolvedValueOnce(new Uint8Array([1, 2, 3]).buffer)
    const got = await new TauriFileHost().openImage()
    expect(got?.name).toBe('wall.png')
    expect(Array.from(got?.bytes ?? [])).toEqual([1, 2, 3])
    expect(mockInvoke).toHaveBeenLastCalledWith('read_file', { path: '/Users/someone/Pictures/wall.png' })
  })

  it('a picked picture whose bytes cannot be read rejects with FileReadError, not a cancel', async () => {
    const reason = new Error('No such file or directory')
    mockInvoke.mockResolvedValueOnce('/Users/someone/Pictures/wall.png')
    mockInvoke.mockRejectedValueOnce(reason)
    const err = await new TauriFileHost().openImage().catch((e: unknown) => e)
    expect(err).toBeInstanceOf(FileReadError)
    expect((err as FileReadError).fileName).toBe('wall.png')
    expect((err as FileReadError).reason).toBe(reason)
  })
})

describe('TauriFileHost.exportBinary start folder (Save PDF)', () => {
  const pdf = { description: 'PDF', ext: 'pdf', mime: 'application/pdf' }
  const filters = [{ name: 'PDF', extensions: ['pdf'] }]

  /**
   * Runs one Save PDF pick with the given start (the fourth argument, absent
   * for a caller that passes none) and returns the arguments pick_save_path
   * was invoked with.
   */
  async function pickArgs(...start: [{ near: FileRef | null }?]): Promise<Record<string, unknown>> {
    mockInvoke.mockResolvedValueOnce('/picked/plan.pdf') // pick_save_path
    mockInvoke.mockResolvedValueOnce(undefined) // write_file_bytes
    await new TauriFileHost().exportBinary(new Uint8Array([7]), 'plan.pdf', pdf, ...start)
    const call = mockInvoke.mock.calls.find(([cmd]) => cmd === 'pick_save_path')
    return call?.[1] as Record<string, unknown>
  }

  const near = (handle: unknown): FileRef => ({ name: 'plan.hew', format: 'hew', handle })

  it('sends the same arguments as today when no start is passed', async () => {
    expect(await pickArgs()).toStrictEqual({ defaultName: 'plan.pdf', filters })
  })

  it.each([
    ['a POSIX path', '/Users/k/Docs/plan.hew', '/Users/k/Docs'],
    ['a Windows path', 'C:\\Users\\k\\Docs\\plan.hew', 'C:\\Users\\k\\Docs'],
    ['a path with mixed separators', 'C:\\Users/k\\Docs/plan.hew', 'C:\\Users/k\\Docs'],
    ['a file on a drive root', 'C:\\plan.hew', 'C:\\'],
    ['a file on a drive root with forward slashes', 'C:/plan.hew', 'C:/'],
  ])('starts the dialog in the folder of %s', async (_label, handle, directory) => {
    expect(await pickArgs({ near: near(handle) })).toStrictEqual({
      defaultName: 'plan.pdf',
      filters,
      directory,
    })
  })

  it('leaves the key out for a file at the root of the filesystem', async () => {
    const args = await pickArgs({ near: near('/plan.hew') })
    expect(Object.keys(args)).not.toContain('directory')
    expect(args).toStrictEqual({ defaultName: 'plan.pdf', filters })
  })

  it.each([
    ['no document was ever saved (near null)', null],
    ['the saved handle is empty', near('')],
    ['the handle is not a path string', near({ kind: 'file' })],
  ])('leaves the key out when %s', async (_label, start) => {
    const args = await pickArgs({ near: start as FileRef | null })
    expect(Object.keys(args)).not.toContain('directory')
    expect(args).toStrictEqual({ defaultName: 'plan.pdf', filters })
  })

  it('still writes to the path the person picked, not the start folder', async () => {
    mockInvoke.mockResolvedValueOnce('/elsewhere/other.pdf')
    mockInvoke.mockResolvedValueOnce(undefined)
    const written = await new TauriFileHost().exportBinary(new Uint8Array([7]), 'plan.pdf', pdf, {
      near: near('/Users/k/Docs/plan.hew'),
    })
    expect(written).toBe('/elsewhere/other.pdf')
    expect(mockInvoke).toHaveBeenLastCalledWith('write_file_bytes', new Uint8Array([7]), {
      headers: { path: encodeURIComponent('/elsewhere/other.pdf') },
    })
  })
})

describe('TauriFileHost.saveAs', () => {
  it('writes the path the shell approved, unchanged', async () => {
    // The shell settles a doubled extension before approving the path, so
    // the answer is written as it is: any other name would be refused.
    mockInvoke.mockResolvedValueOnce('/d/kb10test.hew') // pick_save_path
    mockInvoke.mockResolvedValueOnce(undefined) // write_file_bytes
    const ref = await new TauriFileHost().saveAs(new Uint8Array([1]), 'Untitled.hew', 'hew')
    expect(ref).toMatchObject({ name: 'kb10test.hew', handle: '/d/kb10test.hew' })
    expect(mockInvoke).toHaveBeenLastCalledWith('write_file_bytes', new Uint8Array([1]), {
      headers: { path: encodeURIComponent('/d/kb10test.hew') },
    })
  })

  it.each(['/d/a.pdf', '/d/second.pdf.pdf'])('never renames %s after the pick', async (picked) => {
    mockInvoke.mockResolvedValueOnce(picked)
    mockInvoke.mockResolvedValueOnce(undefined)
    const pdf = { description: 'PDF', ext: 'pdf', mime: 'application/pdf' }
    expect(await new TauriFileHost().exportBinary(new Uint8Array([1]), 'a.pdf', pdf)).toBe(picked)
  })
})

describe('Tauri import dispatch by extension', () => {
  const bytes = new Uint8Array([1, 2, 3])

  it.each(['/d/notes.txt', '/d/tool.hewplugin', '/d/README', '/d/model.dae.bak'])(
    'refuses %s before any directory scan',
    async (path) => {
      const err = await resolveImportPickFromPath(path, bytes).catch((e: unknown) => e)
      expect(err).toBeInstanceOf(UnsupportedFileError)
      expect(mockInvoke).not.toHaveBeenCalledWith('list_dir', expect.anything())
    },
  )

  it('an upper-case .DAE is still COLLADA', async () => {
    mockInvoke.mockResolvedValue([]) // list_dir: no textures
    const pick = await resolveImportPickFromPath('/d/MODEL.DAE', bytes)
    expect(pick).toMatchObject({ kind: 'dae', name: 'MODEL.DAE', path: '/d/MODEL.DAE' })
  })

  it('openAny() refuses a picked file of an unknown kind', async () => {
    mockInvoke.mockResolvedValueOnce('/d/notes.txt') // pick_open_path
    mockInvoke.mockResolvedValueOnce(bytes.buffer) // read_file
    await expect(new TauriFileHost().openAny()).rejects.toBeInstanceOf(UnsupportedFileError)
  })

  it('openForImport() refuses a picked file of an unknown kind', async () => {
    mockInvoke.mockResolvedValueOnce('/d/notes.txt')
    mockInvoke.mockResolvedValueOnce(bytes.buffer)
    await expect(new TauriFileHost().openForImport()).rejects.toBeInstanceOf(UnsupportedFileError)
  })
})
