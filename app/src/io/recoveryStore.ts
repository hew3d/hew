/**
 * RecoveryStore — abstracts the platform's autosave/crash-recovery storage.
 *
 * Mirrors the FileHost seam (see ./fileHost.ts): WebRecoveryStore is statically
 * imported (always needed for the web build), while under Tauri the
 * TauriRecoveryStore is imported dynamically so its Tauri-only imports never
 * enter the web bundle.
 *
 * Reuses the existing `scene.save(): Uint8Array` wasm-api method — autosave
 * writes the same bytes a normal Save would, just to a recovery slot instead
 * of the user's chosen file.
 */

import type { DocSessionState } from './documentSession'
import type { DocFormat } from './fileHost'
import { normalizeDocFormat } from './docFormat'

/** Metadata describing one autosaved recovery snapshot. */
export interface RecoveryMeta {
  version: 1
  /** Epoch ms when the snapshot was written. */
  savedAt: number
  /** Display name (currentRef.name | importedName | 'Untitled'). */
  name: string
  /** Original document absolute path (Tauri) or null (web / unsaved document). */
  path: string | null
  /** The format the document was bound to (`.hew`, or a SketchUp file: `skp` or a
   * version name, whose source is stored beside the snapshot). Records written before this
   * field existed read back as `'hew'` — see `normalizeRecoveryMeta`. */
  format: DocFormat
}

/** Bring a parsed (possibly older) RecoveryMeta record up to the current
 * shape: a missing or unrecognized `format` becomes `'hew'`. */
export function normalizeRecoveryMeta(raw: Omit<RecoveryMeta, 'format'> & { format?: unknown }): RecoveryMeta {
  return { ...raw, format: normalizeDocFormat(raw.format) }
}

/** A recovery snapshot read back from storage. */
export interface RecoverySnapshot {
  bytes: Uint8Array
  meta: RecoveryMeta
  /** The `.skp` source stored beside the snapshot (see `writeSource`), or
   * null when none was stored. */
  source: Uint8Array | null
  /** Desktop: the snapshot named an original file Hew may not write to, so
   * `meta.path` is null and Save will ask for a location. */
  pathWithheld?: boolean
}

/**
 * One recoverable snapshot as enumerated at startup — metadata only, no
 * geometry bytes. `slot` identifies the snapshot for `claim` (the writing
 * window's label on desktop; a fixed slot name on web, which has one).
 */
export interface RecoveryListing {
  slot: string
  meta: RecoveryMeta
}

export interface RecoveryWriteOptions {
  /** Remove this window's stored source once the snapshot is stored, and
   * only then: if the write fails, the older copy keeps its source. */
  dropSource?: boolean
}

export interface RecoveryStore {
  /** Persist a snapshot, overwriting any previous one from this window and
   * never one this window neither wrote nor adopted.
   * Rejects when the snapshot was not stored: the caller warns and retries. */
  write(bytes: Uint8Array, meta: RecoveryMeta, options?: RecoveryWriteOptions): Promise<void>
  /**
   * Persist (or, with null, remove) the `.skp` source of this window's
   * document beside its snapshot. Sources can be 100+ MB, so the caller
   * writes one only when it changes (after an open or a save), never on
   * every autosave tick. `clear` and `discardAll` remove it with the
   * snapshot. Rejects when the change was not stored.
   */
  writeSource(source: Uint8Array | null): Promise<void>
  /** Enumerate every recoverable snapshot, newest first. May first remove
   * stored debris that no snapshot can come to use. */
  list(): Promise<RecoveryListing[]>
  /**
   * Read the snapshot in `slot`, or null if it vanished. Reading changes
   * nothing: the stored copy stays where it is until `adopt`.
   */
  claim(slot: string): Promise<RecoverySnapshot | null>
  /**
   * Re-home the snapshot in `slot` to this window's own slot, so it is not
   * offered again and this window's next autosave overwrites what it adopted
   * (never a sibling's snapshot). Call only once the claimed snapshot has
   * loaded: a copy that would not load must stay stored.
   */
  adopt(slot: string): Promise<void>
  /**
   * Discard the snapshot this window wrote or adopted (no-op if none). Called
   * after a successful save; scoped so one window's save never destroys
   * another window's snapshot, or one still waiting to be recovered.
   */
  clear(): Promise<void>
  /** Discard every snapshot that was offered — the startup dialog's explicit
   * "Discard All". */
  discardAll(): Promise<void>
}

// WebRecoveryStore is statically imported — it's always needed for the web build.
import { WebRecoveryStore } from './webRecoveryStore'

/**
 * True when running inside the Tauri desktop shell.
 * Re-derived here (rather than imported from fileHost.ts) to keep this module
 * self-contained — both checks read the same `window.__TAURI_INTERNALS__` flag.
 */
const isTauri: boolean =
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

/**
 * Return the appropriate RecoveryStore for the current platform.
 *
 * Under Tauri, TauriRecoveryStore is imported dynamically (lazy) so its
 * Tauri-only imports never appear in the web bundle.  makeRecoveryStore() is
 * called once (in a useRef) so we return a synchronous shim that defers to
 * TauriRecoveryStore once loaded.
 */
export function makeRecoveryStore(): RecoveryStore {
  if (isTauri) {
    const storePromise = import('./tauriRecoveryStore').then(
      (m) => new m.TauriRecoveryStore(),
    )
    return {
      write: (bytes, meta, options) => storePromise.then((s) => s.write(bytes, meta, options)),
      writeSource: (source) => storePromise.then((s) => s.writeSource(source)),
      list: () => storePromise.then((s) => s.list()),
      claim: (slot) => storePromise.then((s) => s.claim(slot)),
      adopt: (slot) => storePromise.then((s) => s.adopt(slot)),
      clear: () => storePromise.then((s) => s.clear()),
      discardAll: () => storePromise.then((s) => s.discardAll()),
    }
  }
  return new WebRecoveryStore()
}

/**
 * Format `savedAt` (epoch ms) as a short relative-time string, relative to
 * `now` (epoch ms).  Falls back to a date string beyond ~24h.
 *
 * Re-exported from `relativeTime.ts`, which also backs
 * documentSession.ts's "Edited/Saved <relative time>" indicator — kept as a
 * named alias here so this module's existing call sites (RecoveryDialog.tsx)
 * don't need to change.
 */
export { formatRelativeTime as formatRecoveryTime } from './relativeTime'

/**
 * True when the user should be prompted to recover the listed snapshots.
 *
 * Only prompts when there IS at least one snapshot, AND nothing else was
 * loaded at startup (no currentRef, no imported name, not dirty) — so a
 * cold-start file-association open, a freshly-restored document, a file
 * that opened only in part (clean and bound to no file, but named), or any
 * other startup path that already populated the session suppresses the
 * prompt.
 */
export function shouldPromptRecovery(
  session: DocSessionState,
  listings: RecoveryListing[],
): boolean {
  return listings.length > 0 && session.currentRef === null
    && session.importedName === undefined && !session.dirty
}
