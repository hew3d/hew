/**
 * Data from a newer Hew — the app's read of `Scene.newer_data_json()` and the
 * copy it speaks with (future-proof-files D24, D25).
 *
 * A file saved by a newer Hew may carry features this build does not know.
 * The kernel keeps them and writes them back; this module turns its report
 * into the bar shown after open, the one-time warning when an edit would drop
 * some, and the leftover-data dialog. Pure over the report, so it is tested
 * without a kernel.
 */

import { plural, t } from '@lingui/core/macro'
import { higherSince } from '../lock/lockModel'
import { sinceLabel } from '../lock/sinceLabel'

/** How the kernel treats a feature's data when this build edits its owner. */
export type CarryRule = 'keep' | 'tied' | 'readonly'

export interface NewerFeature {
  /** Null for data no feature declaration claims. */
  name: string | null
  since: string | null
  rule: CarryRule
  approx: boolean
  owners: number
}

export interface Leftover {
  feature: string
  labelKey: string
  /** Decimal sid of the owner, or null when the document owns it. */
  ownerSid: string | null
}

export interface NewerData {
  features: NewerFeature[]
  leftovers: Leftover[]
  /** Owners whose `tied` data a save now would not write. */
  touched: number
  /** Distinct owners holding `readonly` data of a feature this build does not know. */
  readonlyOwners: number
}

export const NO_NEWER_DATA: NewerData = { features: [], leftovers: [], touched: 0, readonlyOwners: 0 }

/** Parses `newer_data_json`; anything malformed reads as "nothing carried". */
export function parseNewerData(json: string | undefined | null): NewerData {
  if (json === undefined || json === null) return NO_NEWER_DATA
  let raw: unknown
  try {
    raw = JSON.parse(json)
  } catch {
    return NO_NEWER_DATA
  }
  if (raw === null || typeof raw !== 'object') return NO_NEWER_DATA
  const obj = raw as { features?: unknown; leftovers?: unknown; touched?: unknown; readonlyOwners?: unknown }
  const features: NewerFeature[] = []
  if (Array.isArray(obj.features)) {
    for (const f of obj.features) {
      if (f === null || typeof f !== 'object') continue
      const r = f as Record<string, unknown>
      const rule = r.rule === 'keep' || r.rule === 'tied' || r.rule === 'readonly' ? r.rule : 'keep'
      features.push({
        name: typeof r.name === 'string' ? r.name : null,
        since: typeof r.since === 'string' ? r.since : null,
        rule,
        approx: r.approx === true,
        owners: typeof r.owners === 'number' ? r.owners : 0,
      })
    }
  }
  const leftovers: Leftover[] = []
  if (Array.isArray(obj.leftovers)) {
    for (const l of obj.leftovers) {
      if (l === null || typeof l !== 'object') continue
      const r = l as Record<string, unknown>
      if (typeof r.feature !== 'string') continue
      leftovers.push({
        feature: r.feature,
        labelKey: typeof r.labelKey === 'string' ? r.labelKey : '',
        ownerSid: typeof r.ownerSid === 'string' ? r.ownerSid : null,
      })
    }
  }
  return {
    features,
    leftovers,
    touched: typeof obj.touched === 'number' ? obj.touched : 0,
    readonlyOwners: typeof obj.readonlyOwners === 'number' ? obj.readonlyOwners : 0,
  }
}

/** What the bar after open says, from the report taken at load. */
export interface NewerBar {
  /** Highest release among the carried features, when any names one. */
  since: string | null
  /** Owners that need a newer Hew to edit (`readonly` data). */
  readonlyOwners: number
  /** The release those owners need. */
  readonlySince: string | null
  /** Some carried feature is shown approximately. */
  approx: boolean
}

/** The bar for a report, or null when the file carries nothing. */
export function newerBarFor(report: NewerData): NewerBar | null {
  if (report.features.length === 0) return null
  let since: string | null = null
  let readonlySince: string | null = null
  for (const f of report.features) {
    since = higherSince(since, f.since)
    if (f.rule === 'readonly') {
      readonlySince = higherSince(readonlySince, f.since)
    }
  }
  return { since, readonlyOwners: report.readonlyOwners, readonlySince, approx: report.features.some((f) => f.approx) }
}

/** "This file has features from a newer Hew (1.6). What this version doesn't
 *  understand is kept as it is when you save." */
export function newerBarText(bar: NewerBar): string {
  const label = sinceLabel(bar.since)
  return label === null
    ? t`This file has features from a newer Hew. What this version doesn’t understand is kept as it is when you save.`
    : t`This file has features from a newer Hew (${label}). What this version doesn’t understand is kept as it is when you save.`
}

/** "3 items need Hew 1.6 to edit", or null when nothing is read-only. */
export function newerBarReadonlyText(bar: NewerBar): string | null {
  if (bar.readonlyOwners === 0) return null
  const count = bar.readonlyOwners
  const label = sinceLabel(bar.readonlySince)
  if (label === null) {
    return plural(count, { one: '# item needs a newer Hew to edit', other: '# items need a newer Hew to edit' })
  }
  return plural(count, { one: `# item needs Hew ${label} to edit`, other: `# items need Hew ${label} to edit` })
}

/** The warning when an edit first drops data this build cannot update. Names
 *  the newest release among the features an edit loses (`tied`). */
export function newerWarningText(report: NewerData): string {
  let since: string | null = null
  for (const f of report.features) if (f.rule === 'tied') since = higherSince(since, f.since)
  if (since === null) for (const f of report.features) since = higherSince(since, f.since)
  const label = sinceLabel(since)
  return label === null
    ? t`This item has features from a newer Hew that this version can’t update. Saving removes them from the items you changed. Undo keeps them.`
    : t`This item has features from Hew ${label} that this version can’t update. Saving removes them from the items you changed. Undo keeps them.`
}

/** The leftover dialog's lines: one per feature, with how many items. */
export interface LeftoverLine {
  feature: string
  count: number
}

export function leftoverLines(leftovers: readonly Leftover[]): LeftoverLine[] {
  const counts = new Map<string, number>()
  for (const l of leftovers) counts.set(l.feature, (counts.get(l.feature) ?? 0) + 1)
  return [...counts.entries()].map(([feature, count]) => ({ feature, count }))
}

/** "{n} items in this file no longer match the model:" */
export function leftoverBodyText(count: number): string {
  return plural(count, {
    one: '# item in this file no longer matches the model:',
    other: '# items in this file no longer match the model:',
  })
}

/** One line of the dialog: "{feature label} ({n})". The kernel's label key
 *  names the feature for the catalog; this build knows no labels yet, so the
 *  feature's own name stands. */
export function leftoverLineText(line: LeftoverLine): string {
  const name = line.feature
  const count = line.count
  return plural(count, { one: `${name}: # item`, other: `${name}: # items` })
}

/** The scene's report. A kernel without the call, or one that throws, has
 *  nothing carried. */
export function readNewerData(scene: { newer_data_json?: () => string }): NewerData {
  try {
    return typeof scene.newer_data_json === 'function' ? parseNewerData(scene.newer_data_json()) : NO_NEWER_DATA
  } catch {
    return NO_NEWER_DATA
  }
}
