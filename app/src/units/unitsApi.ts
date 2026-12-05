/**
 * What `hew.units.format` and `hew.units.parse` do in a plugin's realm, over
 * the units the host pushed there. Pure — no saved setting, no i18n state.
 * Part of Hew: it is bundled into the boot script and is not one of the
 * plugin SDK's published files.
 */

import {
  formatLengthWith,
  isValidPrecision,
  type LengthFormat,
  type Precision,
} from './lengthFormat'
import { parseLengthWith } from './lengthParse'
import { formatAreaWith, formatVolumeWith } from './measureFormat'

/** The person's display format, its precision and the `Intl` locale. */
export interface UnitsState {
  format: LengthFormat
  precision: Precision
  locale: string
}

export interface FormatUnitsOptions {
  /** What the value is: meters (the default), square or cubic meters. */
  kind?: 'length' | 'area' | 'volume'
  /** Instead of the state's; ignored when the format does not offer it. */
  precision?: Precision
  /** For exports: a point for the decimal separator and no `~`. */
  plain?: boolean
}

/** The locale of a plain readout. */
const NEUTRAL_LOCALE = 'en'

const FORMATTERS = { length: formatLengthWith, area: formatAreaWith, volume: formatVolumeWith }

export function formatUnits(value: number, state: UnitsState, options: FormatUnitsOptions = {}): string {
  const { kind, precision, plain } = options
  const format = kind === 'area' || kind === 'volume' ? FORMATTERS[kind] : FORMATTERS.length
  const asked = precision !== undefined && isValidPrecision(state.format, precision) ? precision : state.precision
  const text = format(value, state.format, asked, plain === true ? NEUTRAL_LOCALE : state.locale)
  // The mark of a rounded readout leads the whole text.
  return plain === true && text.startsWith('~') ? text.slice(1) : text
}

/** The length `text` says, in meters, or null; a bare number is in the
 * state's format. */
export function parseUnits(text: string, state: UnitsState): number | null {
  const meters = parseLengthWith(text, state.format, state.locale)
  return meters !== null && Number.isFinite(meters) ? meters : null
}
