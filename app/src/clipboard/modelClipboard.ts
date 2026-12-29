/**
 * modelClipboard — in-memory clipboard for Copy/Cut/Paste/Paste In Place of
 * structural selections (docs/design/v1.1-cycle.md Lane D) and drawing
 * (v1.5 decisions D3: the copied drawing rides as the item's world
 * sketches, and a paste draws it at the destination — drawingClipboard.ts).
 *
 * Content is `Scene::extract_clipboard` bytes of the copied selection —
 * `wrap_as_component: false`, deliberately NOT Save to Library's wrap, so a
 * pasted plain box stays a plain box rather than becoming an instance of a
 * freshly-minted one-off component. `insert_item` (the paste side) is the
 * same lossless graft Library placement uses, provenance-stamped with a
 * `sourceId`/`contentHash` derived from the bytes themselves so repeated
 * pastes of the SAME copy reuse whatever definitions the first paste
 * created rather than minting duplicates. Paste independent is the
 * exception: it passes no provenance, so each one gets its own shape.
 *
 * Component instances stay LINKED within a document: Copy passes the
 * window's nonce as `extract_item`'s `origin`, which stamps each carried
 * definition with the definition it was copied from; Paste passes the same
 * nonce to `insert_item`, and the kernel places the ORIGINAL definition
 * when the stamp matches (SketchUp's copy/paste — editing the paste edits
 * the original, Make Unique breaks the link). The scene folds its document
 * epoch into the origin, so bytes copied before File ▸ Open/New in this
 * window, or in another window, paste as an ordinary copy: a new
 * definition the first time, reused by provenance on repeat pastes.
 *
 * Held at module scope (survives tool switches/re-renders within one tab).
 * Under Tauri, also mirrored into the Rust app-state clipboard
 * (`clipboard_set`/`clipboard_get`, raw IPC bodies like the file saves, shared across every open document
 * window, behind a small header that carries where the copy was taken) so a
 * copy in one window pastes in another — `refreshFromShell`
 * pulls the shared state in whenever this window regains focus, treating
 * the shell as the cross-window source of truth at that moment while
 * leaving the richer same-window copy (`count`/`kinds`) alone when it's
 * still the freshest thing around (bytes-equal check). On the web build
 * there is no cross-tab channel — the clipboard is per-tab only, a stated
 * limitation, not a gap to close.
 */

import { isTauri } from '../io/fileHost'
import { sha256Hex } from '../library/itemFiles'

export interface ClipboardContent {
  bytes: Uint8Array
  /** How many items were copied (structural nodes plus drawn shapes) —
   *  informational (the "Copied N" toast); `-1` when reconstructed from the
   *  shared shell state with no local record of the original selection
   *  (cross-window paste). */
  count: number
  /** Node kinds present in the copy (e.g. `['object']`, `['object','group']`,
   *  with `'drawing'` when drawn shapes were copied) — informational only,
   *  same caveat as `count`. */
  kinds: string[]
  /** How many drawn shapes (and whole sketches) the copy holds; `-1` when
   *  unknown (cross-window paste), same caveat as `count`. */
  drawingCount: number
  /** Best-effort origin tag for the copy — informational; unused by
   *  `insert_item` itself, which works from `bytes` alone. */
  sourceDocId: string
  /** sha256 hex of `bytes` — half of the `insert_item` provenance pair. */
  contentHash: string
  /** `insert_item`'s `source_id`: derived from `contentHash` (clipboard
   *  content has no other stable identity), so identical clipboard bytes
   *  always dedupe to the same definitions across repeated pastes. */
  sourceId: string
  /**
   * The item→world affine (row-major 3×4, 12 numbers — the same shape
   * `insert_item`'s own `affine` parameter takes) Paste In Place must pass
   * to `insert_item` for the pasted copy to overlap the original exactly,
   * or `null` when unknown (the source selection resolved to no visible
   * content). It travels to other windows with the bytes (`toShellBytes`).
   * Read from `Scene.extract_item_placement` at Copy time
   * (App.tsx's `doCopy`), since Paste In Place has no access to the
   * ORIGINAL selection by the time it runs — the kernel computes this,
   * never re-derived here, because it depends on internal `extract_item`
   * behavior a JS-side approximation could silently drift from:
   * `Document::extract_item` re-origins an item's content to its VISIBLE
   * bottom-center whenever the drawing axes are identity (the
   * overwhelmingly common case — see that function's "Re-origin" doc
   * comment), in which case this is a pure translation by that point; when
   * the axes are moved, `extract_item` does NOT re-origin (the deliberately
   * placed frame IS the chosen insertion point) and this is instead the
   * axes frame's own forward transform — a bare identity affine would
   * reproduce the original position in NEITHER case.
   */
  placementAffine: number[] | null
  /**
   * Where the copy came from, so a paste back into the same document can
   * make a linked copy: the document, the window nonce `extract_item` was
   * given, and the copied nodes. `null` when unknown (a copy reconstructed
   * from the shared shell state, or one with nothing linkable). A paste
   * links only while the document, the nonce, and every node still match;
   * otherwise it is an independent copy.
   */
  linkSource: LinkSource | null
}

export interface LinkSource {
  /** `Scene.ensure_document_id()` at copy time. */
  documentId: string
  /** The window nonce already passed as `extract_item`'s origin. */
  nonce: string
  /** The app's document generation at copy time (bumped on every File ▸
   *  New / Open / Revert), so a copy never links across a reload of the
   *  same document. */
  generation: number
  nodes: LinkNode[]
  /** The placements that stand for `nodes` after a linked paste wrapped a
   *  loose source. Kept beside `nodes`, not instead of them: undoing that
   *  paste unwraps the source, and then `nodes` are the live ones again. */
  repointed?: LinkNode[]
}

export interface LinkNode {
  kind: 'object' | 'group' | 'instance'
  id: bigint
  /** Where the node stood at Copy (row-major 3×4): an instance's pose, or a
   *  translation to the bottom center of an Object or Group. A linked paste
   *  places from here, whatever has moved since. */
  at?: number[]
  /** For an Object or Group: the middle of each of its edges at Copy (for a
   *  component in a group, the corners of its box), in the world. A paste finds from these how the node was turned or scaled. */
  marks?: number[]
  /** For the same nodes: the unit directions of their edges and faces at
   *  Copy, `x, y, z` each, along which a later stretch keeps the link. */
  axes?: number[]
  /** For the same nodes: the way their faces look on the whole, which tells
   *  the front of a flat one from its back. */
  facing?: [number, number, number]
  /** For the same nodes: parts of them known by handle, which tell which of
   *  the `marks` is which once the node has moved or been edited. */
  parts?: LinkPart[]
}

/** An edge or a face of an Object, or a point fixed to a component's
 *  placement, and where it stood at Copy. */
export interface LinkPart {
  kind: 'edge' | 'face' | 'instance'
  /** The Object, or the placement. */
  owner: bigint
  /** The edge's or face's handle. */
  id?: bigint
  /** The point in the component's own coordinates. */
  local?: [number, number, number]
  /** The way what is inside the component looked on the whole at Copy, in the
   *  same coordinates. */
  front?: [number, number, number]
  /** In the world: an edge's middle, the middle of a face's area, or the
   *  placement's point. */
  at: [number, number, number]
}

let current: ClipboardContent | null = null

/**
 * What the shell holds: the item bytes, preceded by the copy's
 * `placementAffine` when it has one, so Paste In Place in another window
 * lands where the copy was taken. The item is a zip (`PK…`), so the mark
 * cannot be the start of one. The shell itself only stores the bytes.
 */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a byte mark, never shown
const PLACED_MARK = Uint8Array.from('HEWCLIP1', (c) => c.charCodeAt(0))
const PLACED_HEADER = PLACED_MARK.length + 12 * 8

function toShellBytes(bytes: Uint8Array, placementAffine: number[] | null): Uint8Array {
  if (placementAffine === null || placementAffine.length !== 12) return bytes
  const out = new Uint8Array(PLACED_HEADER + bytes.length)
  out.set(PLACED_MARK)
  const view = new DataView(out.buffer)
  placementAffine.forEach((v, i) => view.setFloat64(PLACED_MARK.length + i * 8, v, true))
  out.set(bytes, PLACED_HEADER)
  return out
}

function fromShellBytes(raw: ArrayBuffer): { bytes: Uint8Array; placementAffine: number[] | null } {
  const all = new Uint8Array(raw)
  if (all.length < PLACED_HEADER || !PLACED_MARK.every((b, i) => all[i] === b)) {
    return { bytes: all, placementAffine: null }
  }
  const view = new DataView(raw)
  return {
    bytes: all.slice(PLACED_HEADER),
    placementAffine: Array.from({ length: 12 }, (_, i) => view.getFloat64(PLACED_MARK.length + i * 8, true)),
  }
}

function sameAffine(a: number[] | null, b: number[] | null): boolean {
  if (a === null || b === null) return a === b
  return a.length === b.length && a.every((v, i) => v === b[i])
}

function bytesEqual(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false
  }
  return true
}

/** Build the provenance pair from raw bytes — shared by `setClipboardBytes`
 *  and the shell-refresh reconstruction path below. */
async function withProvenance(
  bytes: Uint8Array,
  count: number,
  kinds: string[],
  sourceDocId: string,
  placementAffine: number[] | null,
  linkSource: LinkSource | null,
  drawingCount: number,
): Promise<ClipboardContent> {
  const contentHash = await sha256Hex(bytes)
  return {
    bytes,
    count,
    kinds,
    sourceDocId,
    contentHash,
    sourceId: `clipboard:${contentHash}`,
    placementAffine,
    linkSource,
    drawingCount,
  }
}

/** Copy: build clipboard content from freshly-extracted bytes and a known
 *  selection (count/kinds/placementAffine are meaningful), storing it
 *  locally and — under Tauri — pushing it to the shared shell state. */
export async function setClipboardBytes(
  bytes: Uint8Array,
  count: number,
  kinds: string[],
  sourceDocId: string,
  placementAffine: number[] | null,
  linkSource: LinkSource | null = null,
  drawingCount = 0,
): Promise<ClipboardContent> {
  const content = await withProvenance(bytes, count, kinds, sourceDocId, placementAffine, linkSource, drawingCount)
  current = content
  await pushToShell(toShellBytes(bytes, placementAffine))
  return content
}

/** Synchronous read of whatever this window currently holds (may be stale
 *  relative to another window's more recent copy until the next
 *  `refreshFromShell` — see the module doc). */
export function getClipboard(): ClipboardContent | null {
  return current
}

/** After a linked paste wrapped a loose source as a set, the copied node is
 *  also reachable as that set's placement. Recorded on the clipboard the
 *  paste was armed from (which may no longer be the current one). */
export function repointLinkSource(content: ClipboardContent, nodes: LinkSource['nodes']): void {
  if (content.linkSource === null) return
  content.linkSource = { ...content.linkSource, repointed: nodes }
}

export function hasClipboardContent(): boolean {
  return current !== null
}

/** Clear (nothing to push to the shell — an empty clipboard is simply never
 *  written there; Cut doesn't clear on delete, it only ever sets). */
export function clearClipboard(): void {
  current = null
}

async function pushToShell(bytes: Uint8Array): Promise<void> {
  if (!isTauri) return
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    await invoke('clipboard_set', bytes as never)
  } catch {
    /* shell without the command (older build) — the local copy still works */
  }
}

/**
 * Pull the shared shell clipboard and make it authoritative for this
 * window — called on window focus (App.tsx) so switching into a window
 * after copying somewhere else sees the fresh content. A no-op on the web
 * build (no shell to ask). When the shell's bytes match what's already
 * held locally, the local (richer) copy is left untouched rather than
 * replaced with a `count: -1` reconstruction.
 */
export async function refreshClipboardFromShell(): Promise<void> {
  if (!isTauri) return
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    // A raw IPC response resolves to an ArrayBuffer; empty means nothing copied.
    const raw = await invoke<ArrayBuffer | null>('clipboard_get')
    if (raw === null || raw === undefined || raw.byteLength === 0) {
      current = null
      return
    }
    const { bytes, placementAffine } = fromShellBytes(raw)
    // The same shape copied from somewhere else has the same bytes, so the
    // place counts too.
    if (current !== null && bytesEqual(current.bytes, bytes) && sameAffine(current.placementAffine, placementAffine)) return
    current = await withProvenance(bytes, -1, [], '', placementAffine, null, -1)
  } catch {
    /* shell without the command — leave whatever's local alone */
  }
}
