/**
 * `hew.units`, the same in the background and in a window's page: the
 * person's units as the host last pushed them, and length, area and volume
 * text in them. Formatting and parsing are the app's own (`app/src/units/`,
 * part of Hew, not of this SDK's published files).
 */

import { formatUnits, parseUnits, type FormatUnitsOptions } from '../../../app/src/units/unitsApi'
import type { RealmState, UnitsState } from './realmState'

export interface HewUnits {
  /** `meters` as text; square or cubic meters with `kind`. */
  format(meters: number, options?: FormatUnitsOptions): string
  /** The length `text` says, in meters, or null. */
  parse(text: string): number | null
  state(): UnitsState
  onChange(fn: () => void): () => void
}

export function createUnits(realm: RealmState): HewUnits {
  return {
    format: (meters, options) => formatUnits(meters, realm.units(), options ?? {}),
    parse: (text) => parseUnits(String(text), realm.units()),
    state: () => realm.units(),
    onChange: (fn) => realm.onUnitsChange(fn),
  }
}
