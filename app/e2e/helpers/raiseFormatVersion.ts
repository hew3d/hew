/**
 * A copy of a `.hew` file that claims to come from a newer Hew: the same
 * container with the manifest's `format_version` set to 99, far past any
 * container this build reads, and no `needs_hew` (so the refusal carries no
 * release). A `.hew` is a
 * stored (uncompressed) zip, so the entry is rewritten in place and the zip
 * rebuilt with every other entry's bytes untouched. Nothing else in the
 * manifest changes, not even its formatting.
 */
import { storedZip } from '../../src/plugins/storedZip'

const END_RECORD = 0x06054b50
const CENTRAL_HEADER = 0x02014b50

/** The entries of a stored zip, in central-directory order. */
export function readStoredZip(zip: Uint8Array): [string, Uint8Array][] {
  const view = new DataView(zip.buffer, zip.byteOffset, zip.byteLength)
  let end = zip.length - 22
  while (end >= 0 && view.getUint32(end, true) !== END_RECORD) end--
  if (end < 0) throw new Error('not a zip: no end record')
  const count = view.getUint16(end + 10, true)
  let at = view.getUint32(end + 16, true)
  const out: [string, Uint8Array][] = []
  for (let i = 0; i < count; i++) {
    if (view.getUint32(at, true) !== CENTRAL_HEADER) throw new Error('not a zip: bad central directory')
    if (view.getUint16(at + 10, true) !== 0) throw new Error('not a stored zip: an entry is compressed')
    const size = view.getUint32(at + 20, true)
    const nameLength = view.getUint16(at + 28, true)
    const skip = view.getUint16(at + 30, true) + view.getUint16(at + 32, true)
    const local = view.getUint32(at + 42, true)
    const name = new TextDecoder().decode(zip.subarray(at + 46, at + 46 + nameLength))
    const data = local + 30 + view.getUint16(local + 26, true) + view.getUint16(local + 28, true)
    out.push([name, zip.slice(data, data + size)])
    at += 46 + nameLength + skip
  }
  return out
}

/** The `format_version` a `.hew` file's manifest declares. */
export function formatVersionOf(hew: Uint8Array): number {
  const manifest = readStoredZip(hew).find(([name]) => name === 'manifest.json')
  if (manifest === undefined) throw new Error('no manifest.json')
  return (JSON.parse(new TextDecoder().decode(manifest[1])) as { format_version: number }).format_version
}

/** `hew` with its manifest's `format_version` set to 99. */
export function raiseFormatVersion(hew: Uint8Array): Uint8Array {
  const next = 99
  return storedZip(
    readStoredZip(hew).map(([name, data]) => {
      if (name !== 'manifest.json') return [name, data] as const
      const text = new TextDecoder().decode(data)
      const raised = text.replace(/("format_version"\s*:\s*)\d+/, `$1${next}`)
      return [name, new TextEncoder().encode(raised)] as const
    }),
  )
}
