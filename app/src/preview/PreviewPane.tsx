/**
 * The Preview features and the Loft tool's own switch (see `loftOutlines.ts`)
 * as Settings shows them, in preview builds only. A feature's switch applies
 * the next time Hew starts, the Loft one to the next loft. Exempt from
 * localization: the registry's names and state lines are English only.
 */

import { featureEnabled, previewFeatures } from '.'
import { previewSwitches, switchReadsOn, withSwitch, type StoredSwitches } from './switches'
import { PREVIEW_SETTINGS } from './copy'
import { loftUseUpSetting } from './loftOutlines'
import { useViewSetting } from '../settings/useViewSetting'

const NONE: StoredSwitches = { off: [], on: [] }
const NO_SWITCHES = { get: () => NONE, subscribe: () => () => undefined }
const NO_LOFT_SWITCH = { get: () => false, subscribe: () => () => undefined }

/** The preview features and the Loft switch as they stand. */
export function usePreviewSwitches() {
  const store = previewSwitches ?? NO_SWITCHES
  const stored = useViewSetting<StoredSwitches>(store.get, store.subscribe)
  const loft = loftUseUpSetting ?? NO_LOFT_SWITCH
  const loftUseUp = useViewSetting<boolean>(loft.get, loft.subscribe)
  const features = previewFeatures().map((f) => {
    const defaultOn = f.defaultOn !== false
    const on = switchReadsOn(stored, f.id, defaultOn)
    return {
      id: f.id,
      name: f.name,
      state: f.state,
      on,
      // What this window goes by, against what is stored now.
      pending: on !== featureEnabled(f.id),
      set: (next: boolean): void => {
        previewSwitches?.set(withSwitch(previewSwitches.get(), f.id, next, defaultOn))
      },
    }
  })
  return { features, loftUseUp, setLoftUseUp: (next: boolean): void => loftUseUpSetting?.set(next) }
}
