/**
 * The desktop save panel with the format choice in it (the shell's
 * `pick_save_target`, `shells/tauri/src-tauri/src/save_panel.rs`): macOS's
 * "Format:" popup, Windows' "Save as type" list, GTK's file-type filter,
 * with the chosen format's options beside it — the convention every
 * desktop app follows, SketchUp's own Save As and Export included.
 *
 * The browser has no such panel (Chrome's picker never says which type
 * was picked, and Safari/Firefox only download), so there the in-app
 * Save As format step and Export dialog stay. Both read their formats and
 * options from here, so the two offer exactly the same things.
 */

import { behaviorEnabled } from '../preview'
import { t } from '@lingui/core/macro'
import { isTauri } from './fileHost'
import {
  SAVE_FORMAT_CHOICES,
  SKP_VERSION_FORMATS,
  extensionFor,
  normalizeDocFormat,
  type DocFormat,
  skpVersionFrom,
  skpVersionLabel,
  versionFor,
  type SkpVersionFormat,
} from './docFormat'
import { VIEW_LABEL, type PrintViewKind } from '../print/printJob'
import { scaleDisplay, scaleHint, scalePresetsFor, type PrintScale } from '../print/scale'
import type { LengthFormat } from '../settings/units'

export interface PanelChoice {
  value: string
  label: string
}

/** One option control the panel shows for a format. */
export type PanelOption =
  | { kind: 'select'; id: string; label: string; choices: PanelChoice[]; value: string }
  | { kind: 'check'; id: string; label: string; value: boolean }

/** One entry of the panel's format list. */
export interface PanelFormat {
  id: string
  label: string
  /** Without the dot. */
  extension: string
  options?: PanelOption[]
}

/** What the user confirmed in the panel. */
export interface PanelResult {
  path: string
  format: string
  options: Record<string, string | boolean>
}

/** Whether this host shows the native panel (every desktop build). */
export function hasNativeSavePanel(): boolean {
  return isTauri
}

/**
 * `path` with a doubled trailing `ext` (no dot) reduced to one, any case: a
 * native panel that appends its allowed type to a typed `Model.hew` answers
 * `Model.hew.hew`. A path with a single (or no) `ext` is returned as is.
 */
export function collapseDoubledExtension(path: string, ext: string): string {
  const dotted = `.${ext}`.toLowerCase()
  return path.toLowerCase().endsWith(dotted + dotted) ? path.slice(0, path.length - dotted.length) : path
}

/** Show the native panel; `null` when the user canceled. */
export async function pickSaveTarget(
  title: string,
  defaultName: string,
  formats: PanelFormat[],
  initial: string,
): Promise<PanelResult | null> {
  const { invoke } = await import('@tauri-apps/api/core')
  const result = await invoke<PanelResult | null>('pick_save_target', { title, defaultName, formats, initial })
  if (result === null) return null
  // The shell has already settled the extension (save_panel::with_extension).
  return result
}

// ------------------------------------------------------------------ Save As

/** The panel entry id of the one SketchUp format (its version is an option). */
const SKP_PANEL_ID = 'skp'

/** The version list of the SketchUp entry, preselected to `version`. */
function versionOption(version: SkpVersionFormat): PanelOption {
  return {
    kind: 'select',
    id: 'version',
    label: t`Version`,
    choices: SKP_VERSION_FORMATS.map((f) => {
      const year = skpVersionLabel(f)
      return { value: f, label: t`SketchUp ${year}` }
    }),
    value: version,
  }
}

/** The panel's entry id for a document format: every SketchUp version shares one. */
export function panelIdFor(format: DocFormat): string {
  return format === 'hew' ? 'hew' : SKP_PANEL_ID
}

/**
 * Save As's formats: Hew and the one SketchUp entry, whose Version list is
 * preselected to the document's own version (2027 for anything else).
 */
export function savePanelFormats(current?: DocFormat): PanelFormat[] {
  return SAVE_FORMAT_CHOICES.map(
    (c): PanelFormat => ({
      id: c.format,
      label: c.label,
      extension: extensionFor(c.format).slice(1),
      options: c.format === 'skp' ? [versionOption(versionFor(current))] : [],
    }),
  )
}

// ------------------------------------------------------------------- Export

/** `skp` is the one SketchUp format; its version is a separate choice. */
export type ExportFormat = 'glb' | 'stl' | '3mf' | 'usdz' | 'svg' | 'skp'

/** Whether an export format writes a `.skp`. */
export function isSkpExportFormat(format: ExportFormat): format is 'skp' {
  return format === 'skp'
}

/** SVG line-drawing options (docs/design/printing.md §7b). */
export interface SvgExportOptions {
  view: PrintViewKind
  scale: PrintScale
  hiddenDashed: boolean
  includeDimensions: boolean
}

/** Export's formats: the panel's labels (the in-app dialog adds a hint). */
export const EXPORT_FORMATS: {
  format: ExportFormat
  label: string
  extension: string
  hint: string
}[] = [
  {
    format: 'glb',
    get label() {
      return t`glTF binary (.glb)`
    },
    extension: 'glb',
    get hint() {
      return t`Y-up, meters`
    },
  },
  {
    format: 'stl',
    get label() {
      return t`STL binary (.stl)`
    },
    extension: 'stl',
    get hint() {
      return t`Z-up, millimeters, for 3D printing`
    },
  },
  {
    format: '3mf',
    get label() {
      return t`3MF (.3mf)`
    },
    extension: '3mf',
    get hint() {
      return t`Z-up, millimeters, keeps part names and colors`
    },
  },
  {
    format: 'usdz',
    get label() {
      return t`USDZ (.usdz)`
    },
    extension: 'usdz',
    get hint() {
      return t`Y-up, meters, for AR Quick Look and USD pipelines`
    },
  },
  {
    format: 'svg',
    get label() {
      return t`SVG line drawing (.svg)`
    },
    extension: 'svg',
    get hint() {
      return t`hidden lines removed, true size at a drawing scale`
    },
  },
  {
    format: 'skp',
    get label() {
      return t`SketchUp (.skp)`
    },
    extension: 'skp',
    hint: '',
  },
]

/** STL curve-resolution choices: segments per full turn (0 = stored facets). */
export const STL_RESOLUTIONS: { value: number; label: string }[] = [

  {
    value: 0,
    get label() {
      return t`As modeled (stored facets)`
    },
  },
  {
    value: 24,
    get label() {
      return t`Draft (24 segments per turn)`
    },
  },
  {
    value: 48,
    get label() {
      return t`Standard (48 segments per turn)`
    },
  },
  {
    value: 96,
    get label() {
      return t`Fine (96 segments per turn)`
    },
  },
  {
    value: 192,
    get label() {
      return t`Ultra (192 segments per turn)`
    },
  },
]

/** The STL resolution an export starts on. */
export const DEFAULT_STL_SEGMENTS = 48

/** The SVG scale an export starts on: 1:1 (laser/CNC read true size). */
export function defaultSvgScaleIndex(presets: PrintScale[]): number {
  return Math.max(0, presets.findIndex((p) => Math.abs(p.paperMeters / p.modelMeters - 1) < 1e-9))
}

/** A scale preset's label, with its metric hint when it has one. */
export function svgScaleLabel(p: PrintScale, unit: LengthFormat): string {
  const hint = scaleHint(p, unit)
  return hint === null ? scaleDisplay(p) : `${p.label}  (${hint})`
}

/** Export's formats for the native panel, each with its options. */
export function exportPanelFormats(
  unit: LengthFormat,
  skpVersion: SkpVersionFormat = versionFor(undefined),
  hasSmoothed = false,
): PanelFormat[] {
  const presets = scalePresetsFor(unit)
  const options: Partial<Record<ExportFormat, PanelOption[]>> = {
    skp: [versionOption(skpVersion)],
    stl: [
      {
        kind: 'select',
        id: 'segments',
        label: t`Curve resolution`,
        choices: STL_RESOLUTIONS.map((r) => ({ value: String(r.value), label: r.label })),
        value: String(DEFAULT_STL_SEGMENTS),
      },
    ],
    svg: [
      {
        kind: 'select',
        id: 'view',
        label: t`View`,
        choices: (Object.keys(VIEW_LABEL) as PrintViewKind[]).map((v) => ({ value: v, label: VIEW_LABEL[v] })),
        value: 'current',
      },
      {
        kind: 'select',
        id: 'scale',
        label: t`Scale`,
        choices: presets.map((p, i) => ({ value: String(i), label: svgScaleLabel(p, unit) })),
        value: String(defaultSvgScaleIndex(presets)),
      },
      { kind: 'check', id: 'hidden', label: t`Hidden lines dashed`, value: false },
      { kind: 'check', id: 'dimensions', label: t`Dimensions & text`, value: true },
    ],
  }
  return EXPORT_FORMATS.map((f) => ({
    id: f.format as string,
    label: f.label,
    extension: f.extension,
    options: [...(options[f.format] ?? []), ...(hasSmoothed && CAGE_FORMATS.has(f.format) ? [cagesOption()] : [])],
  }))
}

/** Formats that can carry a Smooth object's cage instead of its smooth
 *  surface. Empty without the Smooth preview (`export-cages` on the Preview
 *  wall): neither the Export dialog nor the native panel offers the check,
 *  and an answer that carries it is ignored. */
export const CAGE_FORMATS: ReadonlySet<ExportFormat> = new Set<ExportFormat>(
  behaviorEnabled('export-cages') ? ['glb', 'stl', '3mf', 'usdz'] : [],
)

/** The "Export cages instead" check, offered when the model has a Smooth object. */
export function cagesOption(): PanelOption {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- option id, an identifier
  return { kind: 'check', id: 'cages', label: t`Export cages instead`, value: false }
}

/** What an export does, read back from the panel's answer. */
export interface ExportChoice {
  format: ExportFormat
  /** `skp` only: the SketchUp version to write; never by content. */
  skpVersion?: SkpVersionFormat
  stlSegmentsPerTurn: number
  svg?: SvgExportOptions
  /** Smooth objects export their editable cage, not the smooth surface. */
  cages?: boolean
}

/** Turn the panel's answer into an export; `null` for an unknown format. */
export function exportChoiceFrom(result: PanelResult, unit: LengthFormat): ExportChoice | null {
  const o = result.options
  const format = EXPORT_FORMATS.find((f) => f.format === result.format)?.format
  if (format === undefined) return null
  const segments = Number(o.segments ?? DEFAULT_STL_SEGMENTS)
  const choice: ExportChoice = {
    format,
    stlSegmentsPerTurn: Number.isFinite(segments) ? segments : DEFAULT_STL_SEGMENTS,
  }
  if (format === 'skp') choice.skpVersion = skpVersionFrom(o.version)
  if (o.cages === true && CAGE_FORMATS.has(format)) choice.cages = true
  if (format === 'svg') {
    const presets = scalePresetsFor(unit)
    const view = (typeof o.view === 'string' && o.view in VIEW_LABEL ? o.view : 'current') as PrintViewKind
    const at = Number(o.scale)
    const scale = presets[Number.isInteger(at) && at >= 0 && at < presets.length ? at : defaultSvgScaleIndex(presets)]
    choice.svg = {
      view,
      scale: scale as PrintScale,
      hiddenDashed: o.hidden === true,
      includeDimensions: o.dimensions !== false,
    }
  }
  return choice
}

/** Save As's format from the panel's answer: a SketchUp answer is always a
 * version (2027 when the answer carries none), never by content; anything
 * else is `.hew`. */
export function saveFormatFrom(result: PanelResult): DocFormat {
  const format = normalizeDocFormat(result.format)
  return format === 'skp' ? skpVersionFrom(result.options.version) : format
}
