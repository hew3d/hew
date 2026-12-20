/**
 * The data the viewer shows about what is selected and about a file that did
 * not load (docs/design/model-viewer.md D25, D27). Pure: no DOM, no i18n.
 */

import { needsHewFrom } from '../lock/sinceLabel'
import { buildTreeIndexMap, nodeKey, nodeKindToNumber, nodeRefFromJs, resolveLabelWith, type EntityKind, type NodeRef } from '../panels/nodeModel'
import type { ViewerSelection } from './context'
import type { ViewerSessionScene } from './kernel'

export interface PartCard {
  name: string
  /** Length, width and thickness in meters, largest first; null when the
   *  part has no size to show. */
  size: [number, number, number] | null
}

export type ViewerErrorKind = 'fetch' | 'not-hew' | 'newer' | 'damaged' | 'too-large' | 'webgl' | 'skp-unsupported'

/** What a file's first four bytes say it is (design D17). */
export type FileFormat = 'hew' | 'skp' | 'unknown'

/** `50 4B 03 04` is a `.hew` (a zip), `FF FE FF 0E` a SketchUp file; the name
 *  is not trusted. Reads the view, not the buffer under it. */
export function sniffFormat(bytes: Uint8Array): FileFormat {
  if (bytes.length < 4) return 'unknown'
  const [a, b, c, d] = bytes
  if (a === 0x50 && b === 0x4b && c === 0x03 && d === 0x04) return 'hew'
  if (a === 0xff && b === 0xfe && c === 0xff && d === 0x0e) return 'skp'
  return 'unknown'
}

type FallbackName = (kind: EntityKind, index: number | null) => string

/** The code of a kernel error: the text before the first colon of its
 *  message, `"CODE: message"`. */
function errorCode(thrown: unknown): string {
  const text = thrown instanceof Error ? thrown.message : String(thrown)
  return text.split(':', 1)[0]
}

/** What kind of failure `Scene.load` reported. */
export function loadErrorKind(thrown: unknown): 'not-hew' | 'newer' | 'damaged' | 'too-large' {
  switch (errorCode(thrown)) {
    case 'NotAContainer':
    case 'MalformedManifest':
      return 'not-hew'
    case 'UnsupportedVersion':
      return 'newer'
    case 'TooManyPlacements':
    case 'NestingTooDeep':
      return 'too-large'
    default:
      return 'damaged'
  }
}

/** The release a newer file asks for ("1.6.0"), when its load error names one. */
export function loadErrorNeedsHew(thrown: unknown): string | null {
  return needsHewFrom(thrown instanceof Error ? thrown.message : String(thrown))
}

/** The three extents of a part frame, largest first. The kernel reports them
 *  along the part's own axes, unsorted. Null when it has no frame to give. */
function sizeFrom(read: () => string): [number, number, number] | null {
  let json: string
  try {
    json = read()
  } catch (thrown) {
    const code = errorCode(thrown)
    // TooManyOccurrences: an instance expands past the placement limit, so
    // there is no frame to measure; the card keeps the name alone.
    if (code === 'NotPlaced' || code === 'NoPartFrame' || code === 'TooManyOccurrences') return null
    throw thrown
  }
  const [a, b, c] = (JSON.parse(json) as { extents: number[] }).extents.slice().sort((x, y) => y - x)
  return [a, b, c]
}

function nodeName(scene: ViewerSessionScene, node: NodeRef, fallbackName: FallbackName): string {
  const kind = node.kind as EntityKind
  let name: string | undefined
  let definitionName: string | undefined
  if (node.kind === 'group') {
    name = scene.group_name(node.id)
  } else if (node.kind === 'instance') {
    name = scene.instance_name(node.id)
    const definition = scene.instance_def(node.id)
    if (definition !== undefined) definitionName = scene.component_name(definition)
  } else {
    name = scene.object_name(node.id)
  }
  // The position is looked up only when a positional name is needed.
  return resolveLabelWith(name, definitionName, kind, null, () => {
    const positions = buildTreeIndexMap(scene.top_level_nodes().map(nodeRefFromJs), (group) =>
      scene.group_members(group).map(nodeRefFromJs),
    )
    return fallbackName(kind, positions.get(nodeKey(node)) ?? null)
  })
}

/** The card for what is selected, or null with no selection. */
export function partCard(
  scene: ViewerSessionScene,
  selection: ViewerSelection | null,
  fallbackName: FallbackName,
): PartCard | null {
  if (selection === null) return null
  if (selection.kind === 'member') {
    const { instance, object } = selection
    return {
      // A member has no position among siblings to number it by.
      name: resolveLabelWith(scene.object_name(object), undefined, 'object', null, fallbackName),
      size: sizeFrom(() => scene.member_part_frame_json(instance, object)),
    }
  }
  const { node } = selection
  return {
    name: nodeName(scene, node, fallbackName),
    size: sizeFrom(() => scene.part_frame_json(nodeKindToNumber(node.kind), node.id)),
  }
}
