/**
 * Font stacks for text that is drawn outside the DOM — canvas labels, the
 * print page, exported SVG — where `--font-family-ui` is not available.
 *
 * Left-to-right locales get the caller's stack unchanged. A right-to-left
 * locale gets one shared set of Arabic faces ahead of the generic fallback,
 * in the same order as `--font-family-ui` (theme/tokens.css).
 */

import { isRtl } from './directionCore'

// oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS font stack
const ARABIC_FACES = "'IBM Plex Sans Arabic', Cairo, 'Noto Sans Arabic', 'Noto Naskh Arabic'"

/** `base` (a CSS font stack ending in `sans-serif`), with the Arabic faces
 * inserted before that final generic when the interface is right-to-left. */
export function fontStackFor(base: string): string {
  if (!isRtl()) return base
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS font stack
  const tail = ', sans-serif'
  return base.endsWith(tail) ? `${base.slice(0, -tail.length)}, ${ARABIC_FACES}${tail}` : `${base}, ${ARABIC_FACES}`
}
