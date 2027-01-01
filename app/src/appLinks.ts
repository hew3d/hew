/* oxlint-disable lingui/no-unlocalized-strings -- web addresses, not text. */
/** The web addresses the app opens, and how it opens them. */

import { isTauri } from './io/fileHost'

/** Help ▸ Hew Help target — the online user guide's index. */
export const USER_GUIDE_URL = 'https://hew3d.com/learn/'
/** Every release's notes: the address the shell holds as `CHANGELOG_URL`. */
export const RELEASE_NOTES_URL = 'https://github.com/hew3d/hew/releases'
export const WEBSITE_URL = 'https://hew3d.com'

/** Opens `url` in the person's browser. A Tauri webview swallows a
 *  blank-target navigation, so the desktop goes through the opener plugin. */
export function openExternal(url: string): void {
  if (isTauri) {
    void import('@tauri-apps/plugin-opener')
      .then(({ openUrl }) => openUrl(url))
      .catch(() => {
        /* best effort — nothing useful to do if the OS can't open the URL */
      })
  } else {
    window.open(url, '_blank', 'noopener')
  }
}
