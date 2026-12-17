/**
 * docFormat — pure helpers for the document formats a file can be bound to
 * (`DocFormat`, fileHost.ts): file extensions, names, and the labels the
 * Save As format dialog shows. UI-free and wasm-free so it unit-tests
 * without a DOM.
 */

import { t } from '@lingui/core/macro'

/**
 * Every SketchUp version a `.skp` is written in, newest first: the wire names
 * (`skp2023` is SketchUp 2023, `skp8` SketchUp 8; the number is always the
 * public one). The one table every picker, label and check reads; it must
 * agree in order and content with `crates/api`'s `SKP_VERSIONS` and
 * `live_router.rs`'s copy.
 */
export const SKP_VERSION_FORMATS = [
  'skp2027',
  'skp2026',
  'skp2025',
  'skp2024',
  'skp2023',
  'skp2022',
  'skp2021',
  'skp2020',
  'skp2019',
  'skp2018',
  'skp2017',
  'skp2016',
  'skp2015',
  'skp2014',
  'skp2013',
  'skp8',
  'skp7',
  'skp6',
  'skp5',
  'skp4',
  'skp3',
] as const

/** One SketchUp version of `SKP_VERSION_FORMATS`. */
export type SkpVersionFormat = (typeof SKP_VERSION_FORMATS)[number]

/**
 * The on-disk format a document is bound to. `hew` is the native format;
 * `skp` is a SketchUp file with no fixed version (written by content: 2026,
 * or 2027 when the model needs it); a version name is that SketchUp
 * version's own file. A persisted ref that predates this field is `hew`.
 */
export type DocFormat = 'hew' | 'skp' | SkpVersionFormat

/** The version a new document's SketchUp choice starts on. */
export const NEWEST_SKP_VERSION: SkpVersionFormat = 'skp2027'

/** Every extension Hew opens or imports; stripped from a name before a new
 * one is appended (`Model.skp` suggests `Model`, never `Model.skp.hew`). */
const KNOWN_EXTENSION = /\.(hew|skp|dae|stl|glb|gltf)$/i

/** `Model.skp` -> `Model`. Only one trailing known extension is removed. */
export function stripKnownExtension(name: string): string {
  return name.replace(KNOWN_EXTENSION, '')
}

/** True for any SketchUp document format (the generic `skp` or a version). */
export function isSkpFormat(format: DocFormat): boolean {
  return format !== 'hew'
}

/** File extension (with the dot) a format is written with. */
export function extensionFor(format: DocFormat): '.hew' | '.skp' {
  return format === 'hew' ? '.hew' : '.skp'
}

/** `name` with its known extension replaced by the format's. */
export function nameForFormat(name: string, format: DocFormat): string {
  return stripKnownExtension(name) + extensionFor(format)
}

/** The `Scene.save_skp` / `export_skp` target for a SketchUp format. */
export type SkpTarget = 'skp' | SkpVersionFormat

/** Whether `value` names one of the SketchUp versions (`skp2023`, `skp8`). */
export function isSkpVersionFormat(value: unknown): value is SkpVersionFormat {
  return (SKP_VERSION_FORMATS as readonly unknown[]).includes(value)
}

/** Whether `format` is one of the container years, SketchUp 2021 to 2027
 * (the versions whose file `compat` leaves as the year it names). */
export function isSkpContainerYear(format: DocFormat): boolean {
  return isSkpVersionFormat(format) && Number(skpVersionLabel(format)) >= 2021
}

/** The version a version name stands for: `2023` for `skp2023`, `8` for `skp8`. */
export function skpVersionLabel(format: SkpVersionFormat): string {
  return format.slice('skp'.length)
}

/** The version a picker preselects: the document's own when it has one;
 * `skp` (by content), `hew` and no format give the newest. */
export function versionFor(current: DocFormat | undefined): SkpVersionFormat {
  return current !== undefined && isSkpVersionFormat(current) ? current : NEWEST_SKP_VERSION
}

/** The version a picker answer names; the newest for anything unknown, never
 * by content. */
export function skpVersionFrom(value: unknown): SkpVersionFormat {
  return isSkpVersionFormat(value) ? value : NEWEST_SKP_VERSION
}

/** The writer's target for a SketchUp format (identity); a `hew` document is
 * never written as SketchUp without a version, so it gets the newest. */
export function skpTarget(format: DocFormat): SkpTarget {
  return format === 'hew' ? NEWEST_SKP_VERSION : format
}

/** Normalize a persisted or externally supplied format value; anything
 * unrecognized (including a missing field from an older record) is `hew`. */
export function normalizeDocFormat(value: unknown): DocFormat {
  return value === 'hew' || value === 'skp' || isSkpVersionFormat(value) ? value : 'hew'
}

/**
 * `skp` plus `compat` is `skp2026`, the file the deprecated flag always
 * wrote; every other format is returned unchanged. The caller has already
 * refused `hew` and the stream versions with `compat` (mirrors
 * `api::apply_compat`).
 */
export function applyCompat(resolved: DocFormat, compat: boolean): DocFormat {
  return resolved === 'skp' && compat ? 'skp2026' : resolved
}

/**
 * The format a save to `path` writes: the API's `format` when it names one
 * (`"hew"`, `"skp"` for by content, or a version: `"skp2023"`, `"skp8"`),
 * else the path's extension: a `.skp` keeps the document's own SketchUp
 * format (by content for a document that did not come from a `.skp`),
 * anything else is `.hew`. `null` when a named format contradicts the
 * extension: one format's bytes never go under the other's. The caller
 * applies {@link applyCompat}.
 */
export function saveFormatForPath(path: string, apiFormat: unknown, current: DocFormat | undefined): DocFormat | null {
  const skpPath = /\.skp$/i.test(path)
  if (apiFormat === undefined || apiFormat === null) {
    if (!skpPath) return 'hew'
    return current !== undefined && isSkpFormat(current) ? current : 'skp'
  }
  const named: DocFormat | null =
    apiFormat === 'hew' || apiFormat === 'skp' ? apiFormat : isSkpVersionFormat(apiFormat) ? apiFormat : null
  if (named === null || isSkpFormat(named) !== skpPath) return null
  return named
}

/** Picker filter description for a format. */
export function formatDescription(format: DocFormat): string {
  if (format === 'skp') return t`SketchUp model`
  if (isSkpVersionFormat(format)) {
    const release = skpVersionLabel(format)
    return t`SketchUp ${release} model`
  }
  return t`Hew model`
}

export interface SaveFormatChoice {
  /** `skp` is the one SketchUp entry; its version is a second choice. */
  format: 'hew' | 'skp'
  label: string
  hint: string
}

/** The options of the Save As format dialog, in display order. */
export const SAVE_FORMAT_CHOICES: readonly SaveFormatChoice[] = [
  // `label` and `hint` are getters so the text resolves in the active locale
  // at read time, not at module load.
  {
    format: 'hew',
    get label() {
      return t`Hew document (.hew)`
    },
    get hint() {
      return t`Keeps everything Hew stores.`
    },
  },
  {
    format: 'skp',
    get label() {
      return t`SketchUp (.skp)`
    },
    get hint() {
      return t`Opens in the SketchUp version you pick and later.`
    },
  },
]
