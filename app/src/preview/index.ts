/**
 * The Preview wall's app-side entry (docs/design/preview-channel.md section
 * 3). Every filter at a single source (tool registry, registrations, menus,
 * palette, keymap, dock, dispatch, panels) asks these functions; nothing else
 * reads the registry or the build flag.
 *
 * The wall is fixed when the app loads: `previewBuild` is a build-time
 * literal, and the per-feature switches are read once (see `./switches.ts`).
 * The one exception is the `plugins` feature, whose switch is read each time
 * it is asked, so a window that is already open follows it. A component that
 * draws from it subscribes with `usePluginsSwitch`.
 */

import { previewBuild } from './build'
import { PREVIEW_FEATURES } from './registry'
import { switchesNow } from './switches'
import { createWall } from './wall'

export { previewBuild }
export type { PreviewFeature } from './registry'

const atLoad = switchesNow()

/** One switch list as the wall reads it: `plugins` as stored now, every other
 *  feature as this window loaded. */
const switchList = (list: 'off' | 'on') => ({
  has: (id: string): boolean => (id === 'plugins' ? switchesNow() : atLoad)[list].has(id),
})

const wall = createWall(previewBuild, PREVIEW_FEATURES, { off: switchList('off'), on: switchList('on') })

/** The features in the registry (the Settings list); empty in production. */
export const previewFeatures = wall.features
export const featureEnabled = wall.featureEnabled
export const toolAllowed = wall.toolAllowed
export const actionAllowed = wall.actionAllowed
export const chipAllowed = wall.chipAllowed
export const behaviorEnabled = wall.behaviorEnabled
export const isPreviewTool = wall.isPreviewTool
export const isPreviewAction = wall.isPreviewAction
export const rootAllowed = wall.rootAllowed
export const paneAllowed = wall.paneAllowed
export const loaderEnabled = wall.loaderEnabled

/** Ids of the features that are on in this window now: what Report Bug stamps. */
export function enabledFeatureIds(): string[] {
  return wall.features().filter((f) => wall.featureEnabled(f.id)).map((f) => f.id)
}
