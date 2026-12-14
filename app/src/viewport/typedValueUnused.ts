/**
 * The message under the host's typed-value buffer (lost-actions D44): one
 * sentence per tool, written out so each is a catalog entry a translator can
 * read whole. Names are the ones `i18n/nativeMenu.ts` spells.
 */

import { t } from '@lingui/core/macro'
import { getDeformMode } from '../tools/deformMode'
import { getFilletSettings } from '../tools/filletSettings'

/** Why `tool`, with nothing in progress, has no use for a typed value. */
export function typedValueUnusedMessage(tool: string): string {
  switch (tool) {
    case 'Select': return t`Select has no value to type right now.`
    case 'Line': return t`Line has no value to type right now.`
    case 'Rectangle': return t`Rectangle has no value to type right now.`
    case 'Circle': return t`Circle has no value to type right now.`
    case 'Polygon': return t`Polygon has no value to type right now.`
    case 'Arc': return t`Arc has no value to type right now.`
    case 'Push/Pull': return t`Push/Pull has no value to type right now.`
    case 'Follow Me': return t`Follow Me has no value to type right now.`
    case 'Offset': return t`Offset has no value to type right now.`
    case 'Fillet':
      return getFilletSettings().profile.kind === 'chamfer'
        ? t`Chamfer has no value to type right now.`
        : t`Fillet has no value to type right now.`
    case 'Loft': return t`Loft has no value to type right now.`
    case 'Move': return t`Move has no value to type right now.`
    case 'Rotate': return t`Rotate has no value to type right now.`
    case 'Scale': return t`Scale has no value to type right now.`
    case 'Flip': return t`Flip has no value to type right now.`
    case 'Eraser': return t`Eraser has no value to type right now.`
    case 'Revolve': return t`Revolve has no value to type right now.`
    case 'Deform':
      switch (getDeformMode()) {
        case 'bend': return t`Bend has no value to type right now.`
        case 'taper': return t`Taper has no value to type right now.`
        case 'bend-to-path': return t`Bend to Path has no value to type right now.`
        default: return t`Twist has no value to type right now.`
      }
    case 'Array along Path': return t`Array along Path has no value to type right now.`
    case 'Shell': return t`Shell has no value to type right now.`
    case 'Project': return t`Project has no value to type right now.`
    case 'Tape Measure': return t`Tape Measure has no value to type right now.`
    case 'Dimension': return t`Dimension has no value to type right now.`
    case 'Paint': return t`Paint has no value to type right now.`
    case 'Section Plane': return t`Section Plane has no value to type right now.`
    case 'Protractor': return t`Protractor has no value to type right now.`
    case 'Slice': return t`Slice has no value to type right now.`
    case 'Edit Vertex': return t`Edit Vertex has no value to type right now.`
    case 'Drawing Axes': return t`Drawing Axes has no value to type right now.`
    case 'Text': return t`Text has no value to type right now.`
    case 'Position Texture': return t`Position Texture has no value to type right now.`
    default: return t`This tool has no value to type right now.`
  }
}
