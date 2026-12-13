/* oxlint-disable lingui/no-unlocalized-strings -- a storage key; plugin copy is English only until the feature graduates. */
/**
 * Which blocks from the plugin list the person has been told of
 * (INDEX-PLAN I47), kept across restarts as `<id>@<version>` keys.
 */

const KEY = 'hew.plugin.blocked-announced'

/** What this page knows when `localStorage` cannot be used. */
let kept: string[] = []

function read(): string[] {
  try {
    const text = localStorage.getItem(KEY)
    if (text === null) return []
    const value: unknown = JSON.parse(text)
    return Array.isArray(value) ? value.filter((k): k is string => typeof k === 'string') : []
  } catch {
    return kept
  }
}

function write(keys: string[]): void {
  kept = keys
  try {
    if (keys.length === 0) localStorage.removeItem(KEY)
    else localStorage.setItem(KEY, JSON.stringify(keys))
  } catch {
    /* kept for this page only */
  }
}

/** One installed plugin as just listed, and whether its record carries a
 *  block. */
export interface BlockRow {
  id: string
  version: string
  blocked: boolean
}

export const blockKey = (row: BlockRow): string => `${row.id}@${row.version}`

/** Whether `rows` hold a block not yet announced, or lack one that was. */
export function blocksChanged(rows: readonly BlockRow[]): boolean {
  const known = read()
  const blocked = new Set(rows.filter((r) => r.blocked).map(blockKey))
  return known.some((k) => !blocked.has(k)) || [...blocked].some((k) => !known.includes(k))
}

/**
 * Takes the installed plugins as just listed and gives back those whose block
 * has not been announced. A record without a block, or one no longer
 * installed, loses its key. A block gains its key only through `blockShown`.
 */
export function newBlocks<T extends BlockRow>(rows: readonly T[]): T[] {
  const before = read()
  const blocked = rows.filter((r) => r.blocked)
  const current = new Set(blocked.map(blockKey))
  const keys = before.filter((k) => current.has(k))
  if (keys.length !== before.length) write(keys)
  return blocked.filter((r) => !keys.includes(blockKey(r)))
}

/** The person has been told of the block with this key. */
export function blockShown(key: string): void {
  const keys = read()
  if (!keys.includes(key)) write([...keys, key])
}
