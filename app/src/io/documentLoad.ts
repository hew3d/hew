/**
 * documentLoad — the minimal, UI-free slice of App.tsx's `.hew`-bytes →
 * scene-apply path that a second shell (Shop Mode, `shop/ShopApp.tsx`) also
 * needs: parsing loaded bytes into a live `Scene`, recognizing a kernel
 * panic, reconstructing the session-only hidden-node/hidden-tag sets a
 * freshly loaded document's registries carry (an imported `.skp`'s hidden
 * layers, or a re-opened `.hew` with nodes previously eye-toggled), and
 * (`unionHiddenLeafIds`) walking those sets out to the concrete leaf
 * object/instance ids a renderer actually hides — the same union
 * App.tsx's `pushUnionHidden` computes, factored out so Shop Mode's
 * boot-time seed reproduces it exactly rather than approximating it.
 *
 * Deliberately NOT the whole of App.tsx's `applyLoadedBytes`: that function
 * also resets app-shell-only state (the welcome screen, `docSession`'s
 * dirty/currentRef bookkeeping, the autosave-suppression ref, the recovery
 * snapshot) that has no Shop Mode equivalent — Shop Mode never dirties a
 * document (docs/dev/DEVELOPMENT.md's kernel-mutation rules don't apply to a
 * shell that issues none) and tracks no save state at all. Pulling only
 * this much out — rather than the whole function — keeps App.tsx's own
 * behavior untouched (it still owns every one of those app-shell resets;
 * this module just supplies the piece both shells share) instead of forcing
 * a shared shape neither shell fully wants.
 */

import type { Scene } from '../wasm/loader'

export { seedHiddenKeysFromRegistry, seedHiddenTagPathsFromRegistry, unionHiddenLeafIds } from './hiddenNodes'

/** Strings that signal the Scene borrow-lock after a Rust panic (mirrors
 *  the check `loader.ts`'s global reproducer-dump hook uses). */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- substrings matched against raw wasm panic text
const PANIC_SIGNATURES = ['recursive use of an object', 'unreachable']

/** True when `message` (an error's `.message`, lower-cased by the caller or
 *  not — this lower-cases itself) reads like the Scene borrow-lock left
 *  behind by a Rust panic, rather than an ordinary typed refusal. */
export function isPanicError(message: string): boolean {
  const lower = message.toLowerCase()
  return PANIC_SIGNATURES.some((sig) => lower.includes(sig))
}

/** Outcome of `loadHewBytes`. */
export type LoadHewBytesResult =
  | { ok: true }
  | {
      ok: false
      /** The raw error/exception `scene.load` threw — pass to
       *  `friendlyErrorText`/`kernelErrorMessage` (kernelErrors.ts) to
       *  render it; kept raw rather than pre-formatted so callers stay free
       *  to format it however their chrome does. */
      error: unknown
      /** True when `error` looks like a kernel panic (`isPanicError`) —
       *  callers that surface a "kernel panicked" banner should latch it
       *  from this rather than re-deriving it. */
      panicked: boolean
    }

/**
 * Parse `bytes` as a `.hew` document into `scene`, in place — the one
 * fallible step at the center of every "open a file" flow (File ▸ Open,
 * File ▸ New's blank bytes, crash recovery, a QR/LAN handoff open, …).
 * Never throws; a parse failure comes back as `{ ok: false, error,
 * panicked }` instead, so a caller can toast it and leave the previous
 * document (and its own state) untouched, exactly like App.tsx's
 * `applyLoadedBytes` already did inline.
 */
export function loadHewBytes(scene: Scene, bytes: Uint8Array): LoadHewBytesResult {
  try {
    scene.load(bytes)
    return { ok: true }
  } catch (error) {
    const raw = error instanceof Error ? error.message : String(error)
    return { ok: false, error, panicked: isPanicError(raw) }
  }
}

/** True when the document holds no entities at all (a pristine "Untitled").
 *  Used by File ▸ New (blank documents are reused instead of spawning a
 *  second empty window) and by the open-time Zoom Extents (nothing to
 *  frame) — both App.tsx and Shop Mode's document-open path need the
 *  latter. */
export function isSceneEmpty(scene: Scene): boolean {
  return (
    scene.object_ids().length === 0 &&
    scene.group_ids().length === 0 &&
    scene.instance_ids().length === 0 &&
    scene.sketch_ids().length === 0
  )
}
