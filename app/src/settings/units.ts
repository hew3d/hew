/**
 * Length-unit setting — module-level singleton.
 *
 * The kernel's base length unit is always f64 METERS (see docs/dev/DEVELOPMENT.md). This
 * module owns ONLY a display-layer preference: which **format** the UI
 * formats lengths in. It never touches kernel state.
 *
 * Two-level system × format model:
 *   - Metric system  → formats: Meters ('m'), Centimeters ('cm'), Millimeters ('mm').
 *   - Imperial system → formats: Architectural ('arch', `5' 3-1/8"`),
 *     Fractional inches ('frac_in', `60-1/8"`), Decimal inches ('dec_in', `60.125"`).
 * `LengthFormat` is the source of truth; `LENGTH_SYSTEM_OF` derives the
 * system grouping for the UI, so there is exactly one place that knows the
 * mapping.
 *
 * Persistence + cross-window sync:
 *   - The current format is persisted to localStorage under
 *     `hew.settings.lengthUnit` (name kept for back-compat; see migration
 *     below — it now stores a `LengthFormat`, not the old `LengthUnit`).
 *   - Under Tauri, each window (main + the separate Settings window) is a
 *     distinct webview with its OWN localStorage-backed `window` object, so
 *     the native 'storage' event does NOT fire across them (that event only
 *     fires in OTHER same-origin documents/tabs sharing one storage area —
 *     which is the case for the web build's tabs, but not for separate Tauri
 *     webview windows). To keep both in sync there we ALSO broadcast a Tauri
 *     global event ('settings-changed') on every change, and every window
 *     subscribes to both channels on load.
 *
 * Precision (`Precision`, below) is a second display-only preference: how many
 * digits a readout shows. One value per display FORMAT (m, cm, mm and dec_in
 * count decimals; frac_in and arch pick a fraction of an inch, or a whole
 * inch or foot), defaulting to the rounding the readouts always had. A
 * choice that rounds a value prefixes `~`; Exact never rounds. Persisted
 * under `hew.settings.precision` and synced across windows like the format.
 *
 * Back-compat: old persisted values were `'m'|'cm'|'mm'|'ft'|'in'`. On load
 * we migrate m→m, cm→cm, mm→mm, in→dec_in, ft→arch, then persist forward in
 * the new vocabulary.
 */

import { msg, plural, t } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { isTauri } from '../io/fileHost'
import { intlLocale } from '../i18n/format'
import { SOURCE_LOCALE } from '../i18n/locales'
import {
  DECIMAL_PRECISIONS,
  DEFAULT_PRECISION,
  FRACTION_PRECISIONS,
  LENGTH_SYSTEM_OF,
  METERS_PER_INCH,
  METERS_PER_UNIT,
  PRECISION_OPTIONS,
  UNIT_SUFFIX,
  formatLengthWith,
  isValidPrecision,
  type LengthFormat,
  type LengthSystem,
  type Precision,
} from '../units/lengthFormat'
import { parseBareNumberWith, parseLengthWith, stripApproxPrefix } from '../units/lengthParse'
import { formatAreaWith, formatVolumeWith } from '../units/measureFormat'

export { DEFAULT_PRECISION, LENGTH_SYSTEM_OF, PRECISION_OPTIONS } from '../units/lengthFormat'
export type { LengthFormat, LengthSystem, Precision } from '../units/lengthFormat'

/** Old (pre-) persisted vocabulary, kept only for the migration. */
type LegacyLengthUnit = 'm' | 'cm' | 'mm' | 'ft' | 'in'

export interface LengthFormatOption {
  value: LengthFormat
  label: MessageDescriptor
}

/** Length formats offered, grouped by system. */
export const LENGTH_FORMAT_OPTIONS: LengthFormatOption[] = [
  { value: 'm', label: msg`Meters` },
  { value: 'cm', label: msg`Centimeters` },
  { value: 'mm', label: msg`Millimeters` },
  { value: 'arch', label: msg`Architectural (5' 3-1/8")` },
  { value: 'frac_in', label: msg`Fractional inches (60-1/8")` },
  { value: 'dec_in', label: msg`Decimal inches (60.125")` },
]

/** Bare display name per format — no parenthetical example, unlike
 * `LENGTH_FORMAT_OPTIONS`'s `label` (which carries one for the desktop
 * dropdown, the one place with no live preview column to make the example
 * redundant). Shop Mode's unit picker and its Settings "Units" row
 * (design_handoff_shop_mode/README.md §7/§6) show just the name — the
 * picker already renders a live preview next to it. */
export const LENGTH_FORMAT_NAME: Record<LengthFormat, MessageDescriptor> = {
  m: msg`Meters`,
  cm: msg`Centimeters`,
  mm: msg`Millimeters`,
  arch: msg`Architectural`,
  frac_in: msg`Fractional inches`,
  dec_in: msg`Decimal inches`,
}

/** Short mono label for a compact chip (Shop Mode's cutlist header unit
 * chip, design §1 "Sheet header") — the format's own short NAME shown on its
 * own, distinct from `getLengthUnitSuffix` (the per-VALUE suffix appended
 * after a number). */
export const LENGTH_FORMAT_SHORT_LABEL: Record<LengthFormat, string> = {
  m: 'm',
  cm: 'cm',
  mm: 'mm',
  arch: 'ft-in',
  frac_in: 'in',
  dec_in: 'in.d',
}

/** Formats available within each system, in display order. */
export const LENGTH_FORMATS_BY_SYSTEM: Record<LengthSystem, LengthFormat[]> = {
  metric: ['m', 'cm', 'mm'],
  imperial: ['arch', 'frac_in', 'dec_in'],
}

/** The default format selected when switching TO a system. */
export const DEFAULT_FORMAT_FOR_SYSTEM: Record<LengthSystem, LengthFormat> = {
  metric: 'm',
  imperial: 'arch',
}

const STORAGE_KEY = 'hew.settings.lengthUnit'
const DEFAULT_FORMAT: LengthFormat = 'm'

function isLengthFormat(v: unknown): v is LengthFormat {
  return v === 'm' || v === 'cm' || v === 'mm' || v === 'arch' || v === 'frac_in' || v === 'dec_in'
}

function isLegacyLengthUnit(v: unknown): v is LegacyLengthUnit {
  return v === 'm' || v === 'cm' || v === 'mm' || v === 'ft' || v === 'in'
}

/** Migrate a legacy persisted value (`ft`/`in`) to the new vocabulary. New
 * values pass through unchanged. */
function migrateLegacy(v: LegacyLengthUnit): LengthFormat {
  if (v === 'ft') return 'arch'
  if (v === 'in') return 'dec_in'
  return v
}

function loadInitial(): LengthFormat {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (isLengthFormat(raw)) return raw
    if (isLegacyLengthUnit(raw)) {
      const migrated = migrateLegacy(raw)
      // Persist forward in the new vocabulary so subsequent loads (and the
      // other window, via storage/broadcast) see the migrated value.
      try {
        localStorage.setItem(STORAGE_KEY, migrated)
      } catch {
        /* ignore quota / privacy-mode errors */
      }
      return migrated
    }
  } catch {
    /* ignore — privacy mode / unavailable storage */
  }
  return DEFAULT_FORMAT
}

let currentFormat: LengthFormat = loadInitial()
const subscribers = new Set<(format: LengthFormat) => void>()

function notify(): void {
  for (const cb of subscribers) cb(currentFormat)
}

/** Read the current length format. */
export function getLengthUnit(): LengthFormat {
  return currentFormat
}

/**
 * True if a format was ever persisted to this device (current or legacy
 * vocabulary) — i.e. `currentFormat` reflects an explicit past choice
 * rather than `DEFAULT_FORMAT`. Read-only: does NOT migrate/write, unlike
 * `loadInitial()` (that already ran once at module load). Exists for
 * one-time-seed callers — Shop Mode's locale-based unit default
 * (`shop/localeUnits.ts`) needs to tell "nothing chosen yet" apart from "the
 * user (or a previous seed) explicitly chose Meters" before writing a
 * locale-implied default, without this module's own default ever changing.
 */
export function hasPersistedLengthUnit(): boolean {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    return isLengthFormat(raw) || isLegacyLengthUnit(raw)
  } catch {
    return false
  }
}

/** Read the system (Metric/Imperial) the current format belongs to. */
export function getLengthSystem(): LengthSystem {
  return LENGTH_SYSTEM_OF[currentFormat]
}

/**
 * Set the current length format. Persists to localStorage, notifies local
 * subscribers, and broadcasts to other windows (Tauri global event; the
 * 'storage' event covers same-origin web tabs automatically).
 */
export function setLengthUnit(format: LengthFormat): void {
  currentFormat = format
  try {
    localStorage.setItem(STORAGE_KEY, format)
  } catch {
    /* ignore quota / privacy-mode errors */
  }
  notify()
  broadcastTauri({ lengthUnit: format })
}

/** Subscribe to format changes (local + cross-window). Returns an unsubscribe fn. */
export function subscribe(cb: (format: LengthFormat) => void): () => void {
  subscribers.add(cb)
  return () => subscribers.delete(cb)
}

// ---------------------------------------------------------------------------
// Precision (display-only; per format)
// ---------------------------------------------------------------------------

const PRECISION_STORAGE_KEY = 'hew.settings.precision'

type PrecisionMap = Record<LengthFormat, Precision>

const ALL_FORMATS: LengthFormat[] = ['m', 'cm', 'mm', 'arch', 'frac_in', 'dec_in']

function defaultPrecisionMap(): PrecisionMap {
  return { ...DEFAULT_PRECISION }
}

/** Turn a stored or received value into a complete map. Understands the
 * per-format shape and the older `{ metric, imperial }` one (a metric number
 * applies to m/cm/mm, an imperial denominator to frac_in/arch, `'exact'` to
 * every format the old value covered; dec_in keeps its default). Anything
 * invalid falls back to that format's default. */
function sanitizePrecisionMap(raw: unknown): PrecisionMap {
  const out = defaultPrecisionMap()
  if (typeof raw !== 'object' || raw === null) return out
  const r = raw as Record<string, unknown>
  const legacy = 'metric' in r || 'imperial' in r
  if (legacy) {
    const metric = r.metric
    if (metric === 'exact' || (typeof metric === 'number' && DECIMAL_PRECISIONS.includes(metric))) {
      out.m = out.cm = out.mm = metric
    }
    const imperial = r.imperial
    if (imperial === 'exact' || (typeof imperial === 'number' && FRACTION_PRECISIONS.includes(imperial))) {
      out.frac_in = out.arch = imperial
    }
    return out
  }
  for (const f of ALL_FORMATS) {
    if (isValidPrecision(f, r[f])) out[f] = r[f] as Precision
  }
  return out
}

function loadPrecision(): PrecisionMap {
  try {
    const raw = localStorage.getItem(PRECISION_STORAGE_KEY)
    if (raw !== null) return sanitizePrecisionMap(JSON.parse(raw))
  } catch {
    /* ignore — privacy mode / unavailable storage / bad JSON */
  }
  return defaultPrecisionMap()
}

let currentPrecision: PrecisionMap = loadPrecision()

/** The precision for `format` (default: the current format). */
export function getPrecision(format: LengthFormat = getLengthUnit()): Precision {
  return currentPrecision[format]
}

/** Set the precision for `format` (default: the current format). Persists,
 * notifies subscribers, and broadcasts to other windows. Ignores a value
 * that is not offered for that format. */
export function setPrecision(precision: Precision, format: LengthFormat = getLengthUnit()): void {
  if (!isValidPrecision(format, precision)) return
  currentPrecision = { ...currentPrecision, [format]: precision }
  try {
    localStorage.setItem(PRECISION_STORAGE_KEY, JSON.stringify(currentPrecision))
  } catch {
    /* ignore quota / privacy-mode errors */
  }
  notify()
  broadcastTauri({ precision: currentPrecision })
}

/** Label for a precision choice in the Units pane. */
export function precisionLabel(format: LengthFormat, p: Precision): string {
  if (p === 'exact') return t`Exact`
  if (p === 'foot') return t`Nearest 1'`
  if (LENGTH_SYSTEM_OF[format] === 'metric' || format === 'dec_in') {
    if (p === 0) {
      switch (format) {
        case 'm':
          return t`Whole meters`
        case 'cm':
          return t`Whole centimeters`
        case 'mm':
          return t`Whole millimeters`
        case 'dec_in':
          return t`Whole inches`
        default:
          return t`Whole units`
      }
    }
    return plural(p, { one: '# decimal', other: '# decimals' })
  }
  return p === 1 ? t`Nearest 1"` : t`Nearest 1/${p}"`
}

/**
 * How much closer than the meter-scale default the EMPTY-scene camera should
 * start for a display format. A small-scale format (cm, mm, inches) implies
 * a small model, so a blank document frames proportionally closer — the
 * default meter framing renders a 4×10 cm part near-invisibly tiny. Meters
 * and architectural feet keep the default. Only empty-scene framing reads
 * this (Viewport mount + the welcome screen's unit choice); it never moves
 * the camera over an existing model.
 */
const HOME_FRAMING_SCALE: Record<LengthFormat, number> = {
  m: 1,
  arch: 1,
  cm: 0.1,
  mm: 0.02,
  frac_in: 0.1,
  dec_in: 0.1,
}

/** The empty-scene framing scale for `format` (default: the current format). */
export function homeFramingScale(format: LengthFormat = getLengthUnit()): number {
  return HOME_FRAMING_SCALE[format]
}

// ---------------------------------------------------------------------------
// Display
// ---------------------------------------------------------------------------

/** `precision` when it is offered for `format`, else the saved choice. */
function precisionOr(format: LengthFormat, precision: Precision | undefined): Precision {
  return precision !== undefined && isValidPrecision(format, precision) ? precision : getPrecision(format)
}

/**
 * Convert meters to `format` and render as text (units/lengthFormat.ts), in
 * the active locale. `precision` defaults to the saved choice for the format.
 */
export function formatLengthIn(
  meters: number,
  format: LengthFormat,
  precision?: Precision,
): string {
  return formatLengthWith(meters, format, precisionOr(format, precision), intlLocale())
}

// ---------------------------------------------------------------------------
// Area and volume (display only; the kernel is in meters)
// ---------------------------------------------------------------------------

/** An area (square meters) as text in the display system and the active
 * locale (units/measureFormat.ts). */
export function formatAreaIn(m2: number, format: LengthFormat, precision?: Precision): string {
  return formatAreaWith(m2, format, precisionOr(format, precision), intlLocale())
}

/** A volume (cubic meters), the same way. */
export function formatVolumeIn(m3: number, format: LengthFormat, precision?: Precision): string {
  return formatVolumeWith(m3, format, precisionOr(format, precision), intlLocale())
}

/** Format meters using the CURRENT singleton format. */
export function formatLength(meters: number): string {
  return formatLengthIn(meters, currentFormat)
}

/**
 * A size limit, formatted so it never reads larger than the limit: floored
 * rather than rounded, with decimals added (up to six) until the shown
 * value is within 1% of the limit. "Radius limited to 2.99 mm", never
 * "3 mm" for a limit of 2.9999 mm that refused 3 mm.
 */
export function formatLengthLimitIn(meters: number, format: LengthFormat): string {
  if (!(meters > 0) || !Number.isFinite(meters)) return formatLengthIn(meters, format)
  const floorTo = (x: number, step: number) => Math.floor(x / step + 1e-9) * step
  if (format === 'frac_in' || format === 'arch') {
    // Fractions show sixteenths: floor to one.
    const inches = meters / METERS_PER_INCH
    return formatLengthIn(floorTo(inches, 1 / 16) * METERS_PER_INCH, format)
  }
  const perUnit = format === 'dec_in' ? METERS_PER_INCH : METERS_PER_UNIT[format]
  const value = meters / perUnit
  const base = format === 'm' || format === 'dec_in' ? 3 : format === 'cm' ? 2 : 1
  let decimals = base
  while (decimals < 6 && floorTo(value, 10 ** -decimals) < 0.99 * value) decimals += 1
  const shown = floorTo(value, 10 ** -decimals).toFixed(decimals)
  const trimmed = shown.includes('.') ? shown.replace(/0+$/, '').replace(/\.$/, '') : shown
  return format === 'dec_in' ? `${trimmed}"` : `${trimmed} ${UNIT_SUFFIX[format]}`
}

/** [`formatLengthLimitIn`] in the current format. */
export function formatLengthLimit(meters: number): string {
  return formatLengthLimitIn(meters, currentFormat)
}

// ---------------------------------------------------------------------------
// Parse
// ---------------------------------------------------------------------------

/**
 * Convert a value expressed in `unit` (default: the current singleton
 * format) to meters. Only meaningful for metric formats and the bare-number
 * case — imperial composite grammar goes through `parseLengthToMeters`.
 * Inverse of dividing by `METERS_PER_UNIT` in `formatLengthIn`.
 */
export function metersFromUnit(value: number, unit: LengthFormat = getLengthUnit()): number {
  if (unit === 'm' || unit === 'cm' || unit === 'mm') return value * METERS_PER_UNIT[unit]
  // Bare number in an imperial format is interpreted as inches.
  return value * METERS_PER_INCH
}

/** The short suffix for `format` (default: the current singleton format),
 * e.g. 'cm', '"'. Empty string for 'arch' (composite, no single suffix). */
export function getLengthUnitSuffix(format: LengthFormat = getLengthUnit()): string {
  return UNIT_SUFFIX[format]
}

/** `typedReadout` for a box that takes ONE value: an entry holding a
 *  dimensions separator will not commit there, so it gets no unit suffix. */
export function typedLengthReadout(buf: string, format: LengthFormat = getLengthUnit()): string {
  if (/[xX]/.test(buf)) return buf
  const suffix = getLengthUnitSuffix(format)
  return suffix !== '' && parseBareNumberWith(buf.trim(), SOURCE_LOCALE) !== null ? `${buf} ${suffix}` : buf
}

/**
 * VCB display readout for a typed buffer.
 *
 * The display format's suffix is appended only while the buffer's current
 * component (after the last `,`/`x`/`X` dims separator, if any) actually
 * PARSES as a bare number in display units — a plain decimal or a fraction
 * ("3 1/2"). The instant the component carries an explicit unit token
 * (`'`, `"`, or a unit letter) or is incomplete ("3 1/", "24-", a lone
 * "-"), no suffix is shown: "10cm" must never read "10cm m", and a buffer
 * that would NOT commit on Enter must never be dressed up to look like it
 * would. In a dims buffer the rule re-applies per component after the
 * separator.
 */
export function typedReadout(buf: string, format: LengthFormat = getLengthUnit()): string {
  const suffix = getLengthUnitSuffix(format)
  if (suffix === '' || buf === '') return buf
  // No box takes two separators: such an entry will not commit.
  if (/[,xX][^,xX]*[,xX]/.test(buf)) return buf
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- dims separator characters typed by the user
  const lastSep = Math.max(buf.lastIndexOf(','), buf.lastIndexOf('x'), buf.lastIndexOf('X'))
  const component = buf.slice(lastSep + 1).trim()
  if (parseBareNumberWith(component, SOURCE_LOCALE) === null) return buf
  return `${buf} ${suffix}`
}

/** `typedReadout` for a box that takes a width and a depth: once a separator
 *  is typed the entry reads as the live size does, `4.3 m × 5.3 m`, each part
 *  with its unit, so the next digits show after the `×`. An entry that does
 *  not split in two (two separators, or nothing before the first) shows as
 *  typed. This is display only: whether the entry commits is the parser's
 *  call. */
export function typedPairReadout(buf: string, format: LengthFormat = getLengthUnit()): string {
  const parts = buf.split(/[,xX]/)
  if (parts.length !== 2 || parts[0].trim() === '') return typedReadout(buf, format)
  return `${typedReadout(parts[0].trim(), format)} × ${typedReadout(parts[1].trim(), format)}`
}

/**
 * Parse a typed length string to meters: `parseLengthWith`
 * (units/lengthParse.ts, which documents the grammar), reading a bare number
 * in `format` (default: the current format). `.` and `,` are both decimal
 * marks here; in a box that takes a pair the comma separates it instead
 * (`parseDimensionsToMeters` splits before reading).
 */
export function parseLengthToMeters(
  input: string,
  format: LengthFormat = getLengthUnit(),
): number | null {
  return parseLengthWith(input, format, SOURCE_LOCALE)
}

/**
 * Parse a typed dimensions string (Rectangle VCB) into `[width, depth]` in
 * METERS. Each component goes through `parseLengthToMeters`, so components
 * may carry explicit units and mix them freely — "1cm,100mm", "5',23\"" —
 * regardless of the current display format.
 *
 * The component separator is a comma or `x`/`X` (whitespace can't be the
 * primary separator because it is part of the length grammar itself:
 * "5' 3\"", "1 cm" — `editDimsBuffer` follows the same rule and never
 * treats a typed space as the separator). A single component is a square.
 * As a fallback, two whitespace-separated components ("3 4", "1cm 2cm") are
 * accepted when the whole string doesn't parse as one length — preserving
 * the legacy space-separated form.
 *
 * Returns null if the string is empty/malformed or any component is not a
 * finite length > 0.
 */
export function parseDimensionsToMeters(
  input: string,
  format: LengthFormat = getLengthUnit(),
): [number, number] | null {
  const trimmed = stripApproxPrefix(input)
  if (trimmed === '') return null

  const componentPair = (a: string, b: string): [number, number] | null => {
    if (a === '' || b === '') return null
    const w = parseLengthToMeters(a, format)
    const d = parseLengthToMeters(b, format)
    if (w === null || d === null || !isFinite(w) || !isFinite(d) || w <= 0 || d <= 0) return null
    return [w, d]
  }

  // Explicit separator first — unambiguous. Deliberately NOT filtering empty
  // segments — a leading/trailing/doubled separator ("3,", ",4", "3,,4")
  // must produce an empty part so it's rejected, rather than silently
  // treated as a single value.
  const parts = trimmed.split(/\s*[,xX]\s*/)
  if (parts.length > 2) return null
  if (parts.length === 2) return componentPair(parts[0], parts[1])

  // Single component: a square ("3", "1cm", "5' 3\"").
  const single = parseLengthToMeters(trimmed, format)
  if (single !== null) {
    if (!isFinite(single) || single <= 0) return null
    return [single, single]
  }

  // Legacy space-separated pair ("3 4"), including self-delimited unit
  // components ("1cm 2cm").
  const wsParts = trimmed.split(/\s+/)
  if (wsParts.length === 2) return componentPair(wsParts[0], wsParts[1])
  return null
}

// ---------------------------------------------------------------------------
// Cross-window sync
// ---------------------------------------------------------------------------

let tauriEmit: ((event: string, payload?: unknown) => Promise<void>) | null = null

function broadcastTauri(payload: { lengthUnit?: LengthFormat; precision?: PrecisionMap }): void {
  if (!isTauri) return
  if (tauriEmit !== null) {
    tauriEmit('settings-changed', payload).catch(() => { /* ignore */ })
    return
  }
  import('@tauri-apps/api/event').then(({ emit }) => {
    tauriEmit = emit
    return emit('settings-changed', payload)
  }).catch(() => { /* ignore */ })
}

function applyExternalFormat(next: unknown): void {
  if (!isLengthFormat(next) || next === currentFormat) return
  currentFormat = next
  notify()
}

function applyExternalPrecision(next: unknown): void {
  if (typeof next !== 'object' || next === null) return
  const clean = sanitizePrecisionMap(next)
  if (ALL_FORMATS.every((f) => clean[f] === currentPrecision[f])) return
  currentPrecision = clean
  notify()
}

// Refresh the singleton + notify subscribers when the OTHER window changes
// the format. Two channels:
//   - Tauri global event 'settings-changed' (separate webview windows).
//   - Browser 'storage' event (same-origin web tabs).
if (typeof window !== 'undefined') {
  window.addEventListener('storage', (ev) => {
    if (ev.key === PRECISION_STORAGE_KEY) {
      try {
        applyExternalPrecision(ev.newValue === null ? null : JSON.parse(ev.newValue))
      } catch {
        /* ignore bad JSON */
      }
      return
    }
    if (ev.key !== STORAGE_KEY) return
    if (isLengthFormat(ev.newValue)) {
      applyExternalFormat(ev.newValue)
    } else if (isLegacyLengthUnit(ev.newValue)) {
      applyExternalFormat(migrateLegacy(ev.newValue))
    }
  })

  if (isTauri) {
    import('@tauri-apps/api/event').then(({ listen }) => {
      return listen<{ lengthUnit?: unknown; precision?: unknown }>('settings-changed', (event) => {
        applyExternalFormat(event.payload?.lengthUnit)
        applyExternalPrecision(event.payload?.precision)
      })
    }).catch(() => { /* ignore */ })
  }
}
