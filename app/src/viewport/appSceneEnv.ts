/**
 * The app's `SceneRendererEnv`: the saved theme and length settings and the
 * system's reduced-motion preference. Each is a function the renderer calls
 * when it needs the value, so a setting changed while the renderer lives
 * takes effect on its next rebuild or frame, which the Viewport's settings
 * subscribers trigger.
 *
 * Kept out of `SceneRenderer.ts` so that nothing the embeddable viewer
 * imports reaches the app's settings.
 */

import { prefersReducedMotion } from '../platform'
import { getResolvedTheme } from '../settings/theme'
import { formatLength } from '../settings/units'
import type { SceneRendererEnv } from './SceneRenderer'

export function appSceneEnv(): SceneRendererEnv {
  return {
    theme: getResolvedTheme,
    formatLength,
    reducedMotion: prefersReducedMotion,
    imprintOverlay: true,
  }
}
