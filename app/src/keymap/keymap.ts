/**
 * The keymap: which chords run which commands, after the person's own
 * changes (Settings ▸ Controls) are laid over the defaults (`defaults.ts`).
 *
 * Only the overrides are persisted — `{ [commandId]: chord[] }`, where an
 * empty list means "deliberately unbound" — so a later release that changes
 * or adds a default reaches everyone who never touched that command.
 * Persistence and cross-window sync (the Settings window is its own webview
 * on the desktop) reuse the View settings' `makeSetting`: localStorage under
 * `hew.settings.keybindings`, plus the `settings-changed` Tauri event.
 *
 * Every consumer reads through here: the keydown dispatcher (`dispatch.ts`),
 * the tool rail, both menu bars and the command palette, so what is shown is
 * always what works.
 */

import { actionOffered } from '../curveActions'
import { isTauri } from '../io/fileHost'
import { isMac } from '../platform'
import { makeSetting } from '../settings/view'
import { chordFromEvent, chordToString, formatChordString, hasCommandModifier, normalizeChord, parseChord } from './chord'
import { defaultBindings, type Bindings, type KeymapPlatform } from './defaults'
import { MAC_SYSTEM_CHORDS, PINNED_NATIVE_CHORDS } from './nativeMenu'

export type Overrides = Readonly<Record<string, readonly string[]>>

/** Commands whose keys are fixed: Escape, Enter, Tab and the arrows drive
 *  the tools' own gestures (cancel, commit, axis lock) and the measurement
 *  box; a command bound to one would steal it from every tool. */
export function isReservedChord(chord: string): boolean {
  const key = chord.slice(chord.lastIndexOf('+', chord.length - 2) + 1)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifiers
  if (key === 'Escape' || key === 'Enter' || key === 'Tab') return true
  if (key.startsWith('Arrow')) {
    // Ctrl/Alt/Cmd + arrow is free; bare and Shift+arrow are the axis locks.
    const parsed = parseChord(chord, true)
    return parsed === null || !hasCommandModifier(parsed)
  }
  return false
}

/**
 * The command whose fixed native accelerator carries `chord`, when it is
 * pinned: on the macOS desktop only (`nativeMenu.ts` PINNED_NATIVE_CHORDS).
 */
export function pinnedOwner(chord: string, env: KeymapPlatform = platform): string | undefined {
  if (!env.isMac || !env.isDesktop) return undefined
  return Object.keys(PINNED_NATIVE_CHORDS).find((id) => PINNED_NATIVE_CHORDS[id] === chord)
}

/** True when `chord` is the fixed native chord of `id` itself, which must
 *  stay on it (macOS desktop). */
export function isPinnedTo(id: string, chord: string, env: KeymapPlatform = platform): boolean {
  return pinnedOwner(chord, env) === id
}

/** True for a macOS system chord (Cmd+Q, Cmd+H, Cmd+M) on a Mac, desktop or
 *  browser: the system owns it. */
export function isMacSystemChord(chord: string, env: KeymapPlatform = platform): boolean {
  return env.isMac && MAC_SYSTEM_CHORDS.has(chord)
}

export interface Keymap {
  /** Effective bindings per command, in display order. */
  readonly bindings: Bindings
  /** Chord → command. */
  readonly byChord: ReadonlyMap<string, string>
}

/**
 * Lays `overrides` over `defaults`. Chords are normalized; malformed or
 * reserved ones are dropped. A chord claimed by an override wins over the
 * same chord in another command's defaults, and between two overrides the
 * later one in `overrides` wins (`setChords` writes the command it just
 * edited last). So taking a chord stores only the taker's override: the
 * previous owner loses the chord here, at build time, and gets it back when
 * the taker's override goes away.
 */
export function buildKeymap(defaults: Bindings, overrides: Overrides, isMacPlatform: boolean): Keymap {
  const clean = (chords: readonly string[]): string[] => {
    const out: string[] = []
    for (const c of chords) {
      const n = normalizeChord(c, isMacPlatform)
      if (n !== null && !isReservedChord(n) && !out.includes(n)) out.push(n)
    }
    return out
  }
  const bindings: Record<string, string[]> = {}
  for (const [id, chords] of Object.entries(defaults)) {
    if (!Object.prototype.hasOwnProperty.call(overrides, id)) bindings[id] = clean(chords)
  }
  const overridden: Record<string, string[]> = {}
  // A saved binding for a command this build withholds (the Preview wall) is
  // ignored: it neither runs the command nor shows up in Settings ▸ Controls.
  // The stored value stays, for a build that offers the command.
  for (const [id, chords] of Object.entries(overrides)) if (actionOffered(id)) overridden[id] = clean(chords)

  const byChord = new Map<string, string>()
  for (const [id, chords] of Object.entries(overridden).reverse()) {
    for (const c of chords) if (!byChord.has(c)) byChord.set(c, id)
  }
  for (const [id, chords] of Object.entries(bindings)) {
    const kept = chords.filter((c) => !byChord.has(c))
    bindings[id] = kept
    for (const c of kept) byChord.set(c, id)
  }
  for (const [id, chords] of Object.entries(overridden)) {
    bindings[id] = chords.filter((c) => byChord.get(c) === id)
  }
  return { bindings, byChord }
}

/** Two binding lists are the same set of chords in the same order. */
function sameChords(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((c, i) => c === b[i])
}

function parseOverrides(raw: unknown): Overrides | undefined {
  let value: unknown = raw
  if (typeof raw === 'string') {
    try {
      value = JSON.parse(raw)
    } catch {
      return undefined
    }
  }
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return undefined
  const out: Record<string, string[]> = {}
  for (const [id, chords] of Object.entries(value as Record<string, unknown>)) {
    if (Array.isArray(chords) && chords.every((c) => typeof c === 'string')) out[id] = chords as string[]
  }
  return out
}

const platform: KeymapPlatform = { isMac, isDesktop: isTauri }
const DEFAULTS: Bindings = defaultBindings(platform)

const overridesSetting = makeSetting<Overrides>(
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- storage key
  'hew.settings.keybindings',
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- broadcast payload key
  'keybindings',
  {},
  parseOverrides,
  (value) => JSON.stringify(value),
)

let cachedFor: Overrides | null = null
let cached: Keymap = buildKeymap(DEFAULTS, {}, isMac)

/** The effective keymap right now. */
export function currentKeymap(): Keymap {
  const overrides = overridesSetting.get()
  if (overrides !== cachedFor) {
    cached = buildKeymap(DEFAULTS, overrides, isMac)
    cachedFor = overrides
  }
  return cached
}

/** Every command's default chords on this platform. */
export function defaultKeymapBindings(): Bindings {
  return currentDefaults().bindings
}

/** The default chords for a command on this platform. */
export function defaultChordsFor(id: string): readonly string[] {
  return currentDefaults().bindings[id] ?? []
}

let defaultsKeymap: Keymap | null = null
function currentDefaults(): Keymap {
  defaultsKeymap ??= buildKeymap(DEFAULTS, {}, isMac)
  return defaultsKeymap
}

/** The chords a command answers to now. */
export function chordsFor(id: string): readonly string[] {
  return currentKeymap().bindings[id] ?? []
}

/** Whether a keydown is a chord `id` answers to now. For a focused control
 *  that runs a command on itself instead of leaving it to the dispatcher. */
export function isCommandChord(ev: Parameters<typeof chordFromEvent>[0], id: string): boolean {
  const chord = chordFromEvent(ev, isMac)
  return chord !== null && chordsFor(id).includes(chordToString(chord))
}

/** The command a chord runs, if any. */
export function commandForChord(chord: string): string | undefined {
  return currentKeymap().byChord.get(chord)
}

/** The shortcut to show next to a command (its first binding), formatted
 *  for this platform; '' when it has none. */
export function shortcutLabel(id: string): string {
  const first = chordsFor(id)[0]
  return first === undefined ? '' : formatChordString(first, isMac)
}

/** Like `shortcutLabel`, but prefers a key with no Ctrl/Alt/Cmd — what the
 *  tool rail shows (⇧L for the Library, while the menus show ⇧⌘L). */
export function railShortcutLabel(id: string): string {
  const chords = chordsFor(id)
  const bare = chords.find((c) => {
    const parsed = parseChord(c, isMac)
    return parsed !== null && !hasCommandModifier(parsed)
  }) ?? chords[0]
  return bare === undefined ? '' : formatChordString(bare, isMac)
}

/** True when the person changed this command's keys. */
export function isCustomized(id: string): boolean {
  return !sameChords(chordsFor(id), defaultChordsFor(id))
}

/** Every command id that has a default or a custom binding. */
export function boundCommandIds(): string[] {
  return Object.keys(currentKeymap().bindings)
}

/** Replaces a command's chords. A chord bound to another command moves to
 *  this one (the editor asks first): only this command's override is
 *  stored, and `buildKeymap` takes the chord from its previous owner, so
 *  resetting this command gives the chord back. Matching the defaults again
 *  clears the override. */
export function setChords(id: string, chords: readonly string[]): void {
  const normalized = chords.map((c) => normalizeChord(c, isMac)).filter((c): c is string => c !== null)
  const current = overridesSetting.get()
  const taken = (c: string): boolean => {
    const owner = commandForChord(c)
    return owner !== undefined && owner !== id
  }
  // The editor passes the effective chords, which omit any chord another
  // command took from this one. Keep those in the stored list, so the chord
  // comes back here when the taker lets go.
  const base = Object.prototype.hasOwnProperty.call(current, id) ? current[id] : defaultChordsFor(id)
  const lost = base.filter((c) => taken(c) && !normalized.includes(c))
  const stored = [...normalized, ...lost]
  // A steal goes last, so it wins the chord against the older overrides;
  // any other edit goes first and loses every tie.
  const steals = normalized.some(taken)
  const rest = Object.entries(current).filter(([key]) => key !== id)
  const next: Record<string, readonly string[]> = Object.fromEntries(
    steals ? [...rest, [id, stored]] : [[id, stored], ...rest],
  )
  if (sameChords(stored, defaultChordsFor(id))) {
    // Back on the defaults the override is dropped below, and defaults lose
    // to every override: take these chords out of the others' overrides.
    for (const key of Object.keys(next)) {
      if (key !== id) next[key] = next[key].filter((c) => !stored.includes(c))
    }
  }
  // An override identical to the defaults is no override: dropping it keeps
  // the stored map minimal. Kept when another override still names one of
  // its chords, since dropping it would hand that chord to the other.
  for (const key of Object.keys(next)) {
    const mine = next[key]
    if (!sameChords(mine, defaultChordsFor(key))) continue
    const contested = Object.keys(next).some((other) => other !== key && next[other].some((c) => mine.includes(c)))
    if (!contested) delete next[key]
  }
  overridesSetting.set(next)
}

/** Restores one command's default chords (and takes them back from any
 *  command that took them). */
export function resetChords(id: string): void {
  setChords(id, defaultChordsFor(id))
}

/** Restores every default. */
export function resetAllChords(): void {
  overridesSetting.set({})
}

/** Notified on every keymap change, from this window or another one. */
export function subscribeKeymap(cb: () => void): () => void {
  return overridesSetting.subscribe(() => cb())
}

let recording = false
let listening = false

/** Settings ▸ Controls is recording a new chord: the next keystroke,
 *  Escape included, belongs to it (the Windows settings page leaves its own
 *  Escape-to-close alone meanwhile). */
export function isRecordingChord(): boolean {
  return recording
}

/** The next keystroke is the new chord. False while a recording is only
 *  waiting for its conflict or refusal to be answered. */
export function isAwaitingChord(): boolean {
  return listening
}

export function setRecordingChord(on: boolean, awaitingKey = on): void {
  recording = on
  listening = awaitingKey
}

/** Escape hatch for tests: the raw persisted overrides. */
export function overrides(): Overrides {
  return overridesSetting.get()
}
