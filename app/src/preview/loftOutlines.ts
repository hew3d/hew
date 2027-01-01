/**
 * The Loft tool's "use up outlines" switch (Settings > Advanced): whether a
 * loft removes the drawn shapes it was made from. On unless switched off,
 * and read at each commit, so it applies to the next loft with no restart.
 * Temporary, so that both behaviors can be tried; it is not a registry
 * feature. A production build never creates the setting.
 */

import { makeSetting, type ViewSetting } from '../settings/view'
import { previewBuild } from './build'

/* oxlint-disable lingui/no-unlocalized-strings -- storage and payload keys */
export const loftUseUpSetting: ViewSetting<boolean> | null = previewBuild
  ? makeSetting<boolean>(
      'hew.settings.loft-use-up-outlines',
      'loftUseUpOutlines',
      true,
      // Storage holds the string; the cross-window broadcast sends the value.
      (raw) => (raw === true || raw === 'true' ? true : raw === false || raw === 'false' ? false : undefined),
      String,
    )
  : null
/* oxlint-enable lingui/no-unlocalized-strings */

export function loftUsesUpOutlines(): boolean {
  return loftUseUpSetting?.get() ?? false
}
