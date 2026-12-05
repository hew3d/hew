/* oxlint-disable lingui/no-unlocalized-strings -- protocol words; English only until the feature graduates. */
/**
 * The Units setting as the plugin host reads it, in the editor and in Shop:
 * what a realm is told, and when to tell it again.
 */

import { i18n } from '@lingui/core'
import { intlLocale } from '../i18n/format'
import { getLengthUnit, getPrecision, subscribe } from '../settings/units'
import type { HostEnv } from './hostCore'

export function hostUnits(): Required<Pick<HostEnv, 'units' | 'onUnitsChange'>> {
  return {
    units() {
      const format = getLengthUnit()
      return { format, precision: getPrecision(format), locale: intlLocale() }
    },
    /** Calls `listener` when the length format or precision changes, here or
     *  in another window (the setting hears both the browser's storage event
     *  and the desktop's `settings-changed`), and when the language does (it
     *  changes how numbers are written). */
    onUnitsChange(listener) {
      const stopUnits = subscribe(() => listener())
      const stopLocale = i18n.on('change', () => listener())
      return () => {
        stopUnits()
        stopLocale()
      }
    },
  }
}
