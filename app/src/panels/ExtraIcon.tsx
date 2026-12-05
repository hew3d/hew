/**
 * The icon of an extra item (`extraItems.ts`): its own `data:` URL drawn as
 * an `<img>`, or a generic glyph when it has none. The URL runs nothing: it
 * is only ever an image's source.
 */

import { InlineIcon } from './InlineIcon'
import extensionSvg from '@material-symbols/svg-400/outlined/extension.svg?raw'

export function ExtraIcon({ icon, size = 16 }: { icon: string | null; size?: number }) {
  if (icon !== null) {
    return <img src={icon} alt="" aria-hidden="true" style={{ width: `${size}px`, height: `${size}px`, flexShrink: 0 }} />
  }
  return <InlineIcon svg={extensionSvg} size={size} />
}
