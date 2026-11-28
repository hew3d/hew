/**
 * Which length format a visitor's region implies. Pure: the first-boot seed
 * (shop/localeUnits.ts) and the embeddable viewer's default units both read
 * this rule.
 */

import type { LengthFormat } from './lengthFormat'

/** ISO 3166-1 alpha-2 regions that use imperial/US customary units for
 *  everyday measurement — the design's explicit "US/LR/MM" list (United
 *  States, Liberia, Myanmar; every other country is metric-first). */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- ISO region codes
const IMPERIAL_REGIONS = new Set(['US', 'LR', 'MM'])

/**
 * Extract the region subtag from a BCP-47 locale string ("en-US" -> "US"),
 * or `null` if none is present/parseable. `Intl.Locale` (widely supported
 * in the browsers Shop Mode targets) does the real parsing; a manual
 * fallback covers environments where the constructor throws (malformed
 * input) or isn't available at all, so a locale string missing a region
 * ("en") or carrying no locale at all never seeds imperial by accident —
 * only an explicit, well-formed US/LR/MM region does.
 */
export function regionFromLocale(locale: string | undefined | null): string | null {
  if (locale === undefined || locale === null || locale === '') return null
  if (typeof Intl !== 'undefined' && typeof Intl.Locale === 'function') {
    try {
      // Deliberately NOT `.maximize()`: that fills in a CLDR "likely
      // subtag" region for a bare language tag (`new
      // Intl.Locale('en').maximize().region` is 'US', not undefined) — a
      // guess this function must never make. Only an EXPLICIT region
      // subtag in the input locale string should ever resolve here.
      const region = new Intl.Locale(locale).region
      return region ?? null
    } catch {
      // Fall through to the manual parse below.
    }
  }
  // Manual BCP-47 fallback: the first 2-letter, all-caps subtag after the
  // primary language ("en-US" -> "US"). Region subtags are the only ones
  // that are exactly 2 letters and conventionally uppercase (script
  // subtags are 4 letters — "Hans" — and variant/extension subtags are
  // never bare 2-letter uppercase), so this is unambiguous without a full
  // BCP-47 grammar.
  const subtags = locale.split('-')
  for (const tag of subtags.slice(1)) {
    if (/^[A-Z]{2}$/.test(tag)) return tag
  }
  return null
}

/** Regions whose everyday building and making unit is the millimeter —
 *  Japanese architecture and woodworking work in mm (docs/LOCALIZATION.md
 *  "Numbers, units, and dates"). Other metric regions keep Meters. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- ISO region code
const MILLIMETER_REGIONS = new Set(['JP'])

/** The length format `locale`'s region uses every day: Architectural for
 *  US/LR/MM, Millimeters for JP, `null` for every other locale (and for one
 *  naming no region). */
export function lengthFormatForLocale(locale: string | undefined | null): LengthFormat | null {
  const region = regionFromLocale(locale)
  if (region === null) return null
  if (IMPERIAL_REGIONS.has(region)) return 'arch'
  if (MILLIMETER_REGIONS.has(region)) return 'mm'
  return null
}
