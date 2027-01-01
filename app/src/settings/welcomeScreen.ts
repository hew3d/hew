/**
 * Welcome-screen visibility — module-level singleton.
 *
 * One persisted flag: whether the welcome screen appears on a bare launch
 * (no file-association open, no recovery prompt, primary window). Settings
 * and the welcome screen's own checkbox both change it, so persistence and
 * cross-window sync come from the shared factory in `view.ts`: localStorage
 * under `hew.settings.showWelcome`, the Tauri 'settings-changed' event under
 * the payload key `showWelcome`, and the browser 'storage' event for web
 * tabs.
 */

import { makeSetting, parseBool } from './view'

const showWelcome = makeSetting<boolean>(
  'hew.settings.showWelcome', 'showWelcome', true, parseBool, String,
)
/** Whether the welcome screen should show on a bare launch (default true). */
export const getShowWelcome = showWelcome.get
/** Persist the "show on startup" choice. */
export const setShowWelcome: (show: boolean) => void = showWelcome.set
export const subscribeShowWelcome = showWelcome.subscribe
