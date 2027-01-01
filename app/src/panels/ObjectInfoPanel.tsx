/**
 * ObjectInfoPanel — a closeable pane showing info for the currently selected node.
 *
 * Displays the selected node's:
 *   - Name (editable — commits on Enter/blur → scene.set_node_name; empty
 *     clears the kernel name and the field falls back to showing the same
 *     default label the Outliner shows, via resolveLabel — never "(unnamed)")
 *   - Type (read-only: "Object", "Group", "Component", or "Sketch")
 *   - Geometry (only for Objects; calls scene.object_solid): "Solid", or for
 *     a non-solid object its Model Health state ("Flat panel", "Open: 3
 *     openings", "Open edges branch", ...) with a Show link into the Model
 *     Health panel
 *   - Bounding Box (world axis-aligned bounding-box extents, X × Y × Z, in the
 *     active length format — objectBounds.worldBoundsForSelection computes
 *     it client-side from the render meshes the app already holds; shown for
 *     Object/Group/Component/multi-selection, hidden when the selection has
 *     no mesh, e.g. only Sketches)
 *   - Tags (removable chips + a "+" affordance that reveals the add field);
 *     clicking a chip's name selects that tag in the Tags pane
 *   - Materials (every distinct material on the selection, a swatch and a name
 *     each; clicking one selects it in the Materials pane)
 *
 * A component instance gets the component treatment instead of the plain
 * Name field:
 *   - Definition Name (editable → scene.set_component_name) — the shared
 *     label; renaming it renames every instance of the component.
 *   - Instance Name (editable → scene.set_node_name) — this placement's own
 *     override; the Outliner then shows "Instance Name (Definition Name)".
 *   - Type reads "Component (N instances)", and the count is a button that
 *     selects every instance of the definition — in the viewport and the
 *     Outliner at once (both render from the same selection state).
 *
 * Empty states are quiet: nothing selected renders nothing at all; a
 * multi-selection shows only the count ("3 selected").
 *
 * StrictMode notes:
 *   - No impure setState updaters (all updaters are either functional or derive
 *     from explicit current state, not captured stale closures).
 *   - The useMemo for node info re-derives from scene + docRev on every doc change.
 *   - useEffect for name input sync derives only from the stable nameFromScene value
 *     computed inside the memo; the effect is idempotent (setting the same string
 *     twice is a no-op for the controlled input). StrictMode double-invocation is
 *     safe: the only mutation is `setLocalName(...)`.
 *   - No async listeners or cleanup races introduced here.
 */

import { useMemo, useState, useEffect, useRef, useCallback } from 'react'
import { i18n } from '@lingui/core'
import { listSeparator } from '../i18n/listSeparator'
import { msg, plural, t as tCore } from '@lingui/core/macro'
import { Trans, useLingui } from '@lingui/react/macro'
import { useBusyReason } from './busyReason'
import { isDocumentHeld, pulseBusy } from '../api/busyState'
import type { Scene as WasmScene } from '../wasm/loader'
import { tagPathKey } from './tagModel'
import { nodeTagPaths } from './tagPaths'
import { TagCombobox } from './TagCombobox'
import { entityLabel, resolveLabel, sharedLinkedLabel, linkedSetKind, makeLabelFor, nodeKindToNumber, nodeKey, nodeRefFromJs, buildTreeIndexMap, isDraftKind, type NodeRef } from './treeModel'
import { pathAbove } from './selectionPath'
import {
  runsOfCurve,
  draftKindLabel,
  singleCurveName,
  draftRef,
  keyToId,
  planeOfCtx,
  readPlaneUnits,
  resolveDraft,
  type PlaneUnitsScene,
} from '../tools/planeUnits'
import { runDraft } from '../tools/draftCommit'
import {
  canCloseRow,
  classifyRow,
  openReason,
  readHealthReport,
  rowPlacements,
  type HealthRow,
} from '../health/healthReport'
import { ACTION, MEND, TOOLTIP, geometryLine } from '../health/healthCopy'
import { hasMendWork, hasWarpedHoles, mendCandidate, readMendCensus } from '../health/mend'
import { batchLabel, failureLine, runBatch, thickenOp } from '../health/healthBatch'
import { ThickenDialog } from './ThickenDialog'
import { worldBoundsForSelection, boundsExtents, type Bounds } from './objectBounds'
import { formatLength, formatLengthIn, formatAreaIn, formatVolumeIn } from '../settings/units'
import { useLengthDisplay, type LengthDisplay } from '../settings/useLengthDisplay'
import { measureSelection, type SelectionMeasure } from './measureInfo'
import { selectionMaterials } from './selectionMaterials'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { frozenCause, frozenReason, higherSince, isLockableKind, isLockRefusalCode, isLocked, isNewerOnly, isNewerRefusalCode, newerInfoLine, newerSinceFor, nodeNewer, sharedShapeCause } from '../lock/lockModel'
import { setNodesLocked } from '../lock/lockActions'
import { leaveBehind } from '../lock/lockGate'
import { MIN_SEGMENTS_PER_TURN } from '../tools/arcMath'
import { isComposingKey } from '../input/keyboard'
import { SmoothSection } from './SmoothSection'
import { selectionCountLine } from './selectionCounts'
import { linkedCountLabel } from '../linkedCopyCopy'
import { topLevelCopies } from '../linkedCopies'

/**
 * The fewest facets a circle may have. Mirrors the kernel's
 * `MIN_CIRCLE_SEGMENTS` — the density floor below which a chord ring is
 * deliberately not stamped as a circle at all — via the draw tools' own copy
 * of it in `arcMath`, so this file introduces no third source of truth. The
 * kernel refuses anything below it (`SegmentsBelowFloor`); the panel says so
 * before the round trip.
 */
const MIN_CIRCLE_SEGMENTS = MIN_SEGMENTS_PER_TURN
/** The default for an id-list prop left unset: one shared empty list. */
const NO_IDS: readonly bigint[] = []

interface Props {
  scene: WasmScene
  /** Bumped on any document change to trigger re-query. */
  docRev: number
  /** The currently selected nodes (ordered; index 0 = primary). */
  selectedIds: NodeRef[]
  /**
   * Called after a rename — the docRev/dirty/selection bookkeeping every
   * mutation needs, plus the open session's breadcrumb label; nothing drawn
   * changes, so no re-tessellation.
   */
  onNameChanged: () => void
  /** A pending Rename command: focus the name field and select its text. */
  renameRequest?: number | null
  /** The request above has been acted on. */
  onRenameFocused?: () => void
  /**
   * Called after a mutation that changes drawn geometry (Segments rebuilds
   * a circle's chords): the bookkeeping above plus a re-tessellation, or
   * the viewport keeps drawing the old shape until something else repaints.
   */
  onGeometryChanged: () => void
  /**
   * Called after a tag is added or removed: the bookkeeping above plus a
   * re-push of tag visibility, since the node may have just gained or lost
   * a hidden tag.
   */
  onTagsChanged: () => void
  /**
   * Replace the selection with `nodes` — the "(N instances)" click, and the
   * re-point a re-facet needs once it has replaced the selected curve's
   * edges. Routed to the same selection state the viewport and Outliner
   * render from.
   */
  onSelectMany: (nodes: NodeRef[]) => void
  /**
   * A tag chip's name was clicked: select that tag in the Tags pane (App
   * reveals the pane, expands the tag's parents, scrolls the row into view).
   * Not called for the chip's ×.
   */
  onSelectTag?: (path: string[]) => void
  /**
   * A Materials-row entry was clicked: select that material in the Materials
   * pane (App reveals the pane and scrolls the swatch into view).
   */
  onSelectMaterial?: (id: bigint) => void
  /**
   * Surface a refusal. Segments is the panel's first control the kernel can
   * refuse, and a refusal has to be visible — never a field that silently
   * springs back. Same signature every tool's toast uses.
   */
  onToast?: (message: string, code?: string) => void
  /**
   * The Geometry row's "Show" link for a non-solid object: open Model Health
   * filtered to this object. The link renders only when this is supplied.
   */
  onShowHealth?: (objectId: bigint) => void
  /**
   * The selected dimensions and leader texts. Annotations are not nodes, so
   * they never appear in `selectedIds`; a lone one gets a read-only entry,
   * and alongside anything else it is counted.
   */
  selectedAnnotations?: readonly bigint[]
  /**
   * The selected construction guides (lines or points). Guides are not
   * nodes, so they never appear in `selectedIds`; a lone one gets a
   * read-only entry, and alongside anything else it is counted.
   */
  selectedGuides?: readonly bigint[]
  /**
   * The open session frames (outermost first, with the labels captured when
   * they opened) and the innermost frame's live direct members. An open frame
   * erases its members' parent links, so the "in A › B › C" line needs them to
   * name the frames above a selection (docs/design/selection-path.md).
   */
  sessionStack?: readonly { node: NodeRef; label: string }[]
  sessionMembers?: readonly NodeRef[] | null
  /**
   * Called after the Locked checkbox (or a locked tag refusal) changed the
   * document: the bookkeeping every mutation needs, plus a re-color of the
   * selection, which draws red while locked.
   */
  onLockChanged?: () => void
}

/** The guide accessor the panel reads. */
interface GuideScene {
  guide_kind(id: bigint): string | undefined
  guide_tags(id: bigint): string[]
}

/**
 * The annotation accessors the panel reads. `annotation_tags` is optional
 * because older generated typings predate it.
 */
interface AnnotationScene {
  annotation_kind(id: bigint): string | undefined
  annotation_text(id: bigint): string | undefined
  annotation_tags?(id: bigint): string[]
}

/** "Group" as the kind of thing selected. The plain "Group" message is the
 *  command, which other languages word as a verb. */
const GROUP_KIND_LABEL = msg({ context: 'kind of thing', comment: 'Object Info type label for a selected group; the plain "Group" is the command', message: 'Group' })

/** Human-readable type label for each node kind. */
function kindLabel(kind: NodeRef['kind']): string {
  if (kind === 'object') return tCore`Object`
  if (kind === 'group') return i18n._(GROUP_KIND_LABEL)
  if (kind === 'sketch') return tCore`Sketch`
  if (isDraftKind(kind)) return draftKindLabel(kind)
  return tCore`Component`
}

const PANEL_STYLE: React.CSSProperties = {
  display: 'flex',
  flexDirection: 'column',
  gap: '10px',
}

const LINK_BUTTON_STYLE: React.CSSProperties = {
  background: 'none',
  border: 'none',
  padding: 0,
  font: 'inherit',
  fontFamily: 'var(--font-family-ui)',
  color: 'var(--accent-base, #7aa7e0)',
  cursor: 'pointer',
}

const HEALTH_ACTION_STYLE: React.CSSProperties = {
  background: 'none',
  border: '1px solid var(--border-strong)',
  borderRadius: '3px',
  color: 'var(--text-primary)',
  cursor: 'pointer',
  fontFamily: 'inherit',
  fontSize: '11px',
  fontWeight: 'normal',
  padding: '0 6px',
  whiteSpace: 'nowrap',
}

const LABEL_STYLE: React.CSSProperties = {
  fontSize: '10px',
  color: 'var(--text-faint, #888)',
  textTransform: 'uppercase',
  letterSpacing: '0.05em',
  marginBottom: '2px',
}

const VALUE_STYLE: React.CSSProperties = {
  fontSize: '12px',
  color: 'var(--text-secondary, #ccc)',
  fontFamily: 'var(--font-family-ui)',
}

const INPUT_STYLE: React.CSSProperties = {
  width: '100%',
  boxSizing: 'border-box',
  background: 'var(--surface-input, #1e1e1e)',
  border: '1px solid var(--border-strong, #444)',
  borderRadius: '3px',
  color: 'var(--text-primary, #eee)',
  fontFamily: 'var(--font-family-ui)',
  fontSize: '12px',
  padding: '3px 6px',
  outline: 'none',
}

const ADD_TAG_BUTTON_STYLE: React.CSSProperties = {
  background: 'none',
  border: '1px solid var(--border-strong, #444)',
  color: 'var(--text-muted, #999)',
  cursor: 'pointer',
  borderRadius: '3px',
  width: '16px',
  height: '16px',
  fontSize: '11px',
  lineHeight: 1,
  padding: 0,
  display: 'inline-flex',
  alignItems: 'center',
  justifyContent: 'center',
  flexShrink: 0,
}

export function ObjectInfoPanel({ scene, docRev, selectedIds, onNameChanged, onGeometryChanged, onTagsChanged, onSelectMany, onSelectTag, onSelectMaterial, onToast, onShowHealth, selectedAnnotations = NO_IDS, selectedGuides = NO_IDS, sessionStack, sessionMembers = null, onLockChanged, renameRequest = null, onRenameFocused }: Props) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const busy = busyReason !== undefined
  // Re-render the length readouts when the format OR the Precision changes.
  const lengthDisplay = useLengthDisplay()
  const selectedCount = selectedIds.length
  // Guides and annotations held beside the nodes. Any of them makes a
  // selection of more than one entry the multi view, counted per kind, whose
  // sections act on the nodes only.
  const others = selectedGuides.length + selectedAnnotations.length
  const selectedAnnotation = selectedIds.length === 0 && selectedGuides.length === 0 && selectedAnnotations.length === 1 ? selectedAnnotations[0] : null
  const selectedGuide = selectedIds.length === 0 && selectedAnnotations.length === 0 && selectedGuides.length === 1 ? selectedGuides[0] : null
  const countLine = useMemo(
    () => (others === 0 ? null : selectionCountLine([
      ...selectedIds,
      ...selectedGuides.map((id) => ({ kind: 'guide' as const, id })),
      ...selectedAnnotations.map((id) => ({ kind: 'annotation' as const, id })),
    ])),
    [others, selectedIds, selectedGuides, selectedAnnotations],
  )
  // --------------------------------------------------------------------------
  // Derive the node info from the scene whenever docRev or selectedIds changes.
  // --------------------------------------------------------------------------
  const nodeInfo = useMemo(() => {
    if (selectedIds.length !== 1 || others > 0) return null
    const node = selectedIds[0]
    const kind = node.kind
    const id = node.id

    // A drawn thing — a shape, curve, line, or region on a plane, whichever
    // store each of its edges lives in (planeUnits.ts) — has no kernel
    // NodeId, name, tags, or solid state: one word — the Outliner's "Circle",
    // "Arc", or "Polygon" for a single drawn curve, else the kind's "Shape",
    // "Line", or "Region" — with a subtitle for where it is drawn ("on Box 3",
    // "on the ground", "drawing"). A stale ref (erased, re-keyed by an edit)
    // shows just the kind label — the same "minimal entry" the whole-sketch
    // branch below shows for its own stale cases.
    if (isDraftKind(kind)) {
      const r = resolveDraft(scene as unknown as PlaneUnitsScene, node)
      let store: string | null = null
      let points: number | null = null
      let curveKey: string | null = null
      let length: number | null = null
      if (r !== null) {
        const objects: bigint[] = []
        let anyFree = false
        for (const e of r.edges) {
          if (e.store.kind === 'free') anyFree = true
          else if (!objects.includes(e.store.object)) objects.push(e.store.object)
        }
        if (objects.length > 0) {
          const treeIndex = buildTreeIndexMap(
            scene.top_level_nodes().map(nodeRefFromJs),
            (groupId) => scene.group_members(groupId).map(nodeRefFromJs),
          )
          const onNames = objects.map((o) => {
            const idx = treeIndex.get(nodeKey({ kind: 'object', id: o })) ?? 0
            return resolveLabel(scene.object_name(o), undefined, 'object', idx)
          }).join(listSeparator())
          store = t({ comment: 'Where a drawn shape sits, shown under its type; the placeholder is a comma-separated list of object names', message: `on ${onNames}` })
        } else if (anyFree) {
          // The ground is the z = 0 plane, whichever way its normal points.
          const pl = node.ctx !== undefined ? planeOfCtx(node.ctx) : null
          const onGround = pl !== null && Math.abs(Math.abs(pl.normal[2]) - 1) < 1e-9 && Math.abs(pl.point[2]) < 1e-9 && pl.instance === null
          store = onGround ? t`on the ground` : t({ comment: 'Where a drawn shape sits when it floats free of any object, shown under its type', message: 'drawing' })
        }
        const ends = new Set<string>()
        const q = (v: number) => (Math.round(v * 1e6) / 1e6).toString()
        for (const e of r.edges) {
          ends.add(`${q(e.a[0])},${q(e.a[1])},${q(e.a[2])}`)
          ends.add(`${q(e.b[0])},${q(e.b[1])},${q(e.b[2])}`)
        }
        points = ends.size
        // Length: one drawn line, or a curve (run or whole) as the sum of
        // its edges. Shapes and regions show none.
        if ((kind === 'draft-edge' || kind === 'draft-curve') && r.edges.length > 0) {
          length = r.edges.reduce((n, e) => n + Math.hypot(e.b[0] - e.a[0], e.b[1] - e.a[1], e.b[2] - e.a[2]), 0)
        }
        // Segments: only a drawn CIRCLE has facets to re-count — the
        // selection is exactly that circle's own run(s), or a shape made of
        // nothing else.
        const runKeys = new Set<string>()
        let covered = r.edges.length > 0
        for (const e of r.edges) {
          const run = r.pu.runOfEdge.get(e.key)
          if (run === undefined || run.kind !== 'circle' || run.radius === null) covered = false
          else runKeys.add(run.curveKey)
        }
        if (covered && runKeys.size === 1) curveKey = [...runKeys][0]
      }
      let segments: number | null = null
      if (r !== null && curveKey !== null) {
        segments = runsOfCurve(r.pu, curveKey).reduce((n, run) => n + run.edges.length, 0)
      }
      const curveWord = r !== null && (kind === 'draft-curve' || kind === 'draft-island')
        ? singleCurveName(r.pu, r.edges)
        : null
      const label = curveWord ?? kindLabel(kind)
      return {
        drawnLabel: curveWord,
        ctx: node.ctx as string | undefined,
        curveKey,
        segments,
        node,
        kind,
        id,
        kindNum: null as number | null,
        nameFromScene: undefined as string | undefined,
        defaultLabel: store === null ? label : `${label} ${store}`, // both halves are already translated
        store,
        tags: [] as string[][],
        solid: null as boolean | null,
        health: null as HealthRow | null,
        defId: null as bigint | null,
        defName: undefined as string | undefined,
        instanceIds: [] as bigint[],
        linkedKind: null as 'object' | 'group' | null,
        linkedCount: 0,
        healthId: null as bigint | null,
        smoothIds: [] as bigint[],
        points,
        length,
      }
    }

    // A whole sketch is a thin selectable with no kernel NodeId, name, tags,
    // or solid state — show a minimal read-only entry and never call the
    // object/group/instance APIs (`nodeKindToNumber` yields the -1 sentinel,
    // which no node_id-keyed wasm call accepts). Its "name" is the same
    // positional label the tree/canvas show ("Sketch 2"), derived from
    // `all_sketch_ids()` order (every live sketch, shown or not, so a
    // hidden group does not renumber the rest) since sketches can't be
    // renamed yet.
    if (kind !== 'object' && kind !== 'group' && kind !== 'instance') {
      const sketchId = id
      const islands = Array.from(scene.sketch_island_ids(sketchId))
      const listed = scene.all_sketch_ids !== undefined ? scene.all_sketch_ids() : scene.sketch_ids()
      const flat = Array.from(listed).flatMap((sid) =>
        Array.from(scene.sketch_island_ids(sid)).map((island) => ({ sid, island })),
      )
      const idx = flat.findIndex((f) => f.sid === sketchId && f.island === islands[0])
      const sketchLabel = entityLabel('sketch', idx >= 0 ? idx : null)
      return {
        drawnLabel: null as string | null,
        ctx: undefined as string | undefined,
        curveKey: null as string | null,
        segments: null as number | null,
        node,
        kind,
        id,
        kindNum: null as number | null,
        nameFromScene: undefined as string | undefined,
        defaultLabel: sketchLabel,
        store: null as string | null,
        tags: [] as string[][],
        solid: null as boolean | null,
        health: null as HealthRow | null,
        defId: null as bigint | null,
        defName: undefined as string | undefined,
        instanceIds: [] as bigint[],
        linkedKind: null as 'object' | 'group' | null,
        linkedCount: 0,
        healthId: null as bigint | null,
        smoothIds: [] as bigint[],
        points: null as number | null,
      }
    }

    const kindNum = nodeKindToNumber(kind)

    let nameFromScene: string | undefined
    let defName: string | undefined
    let defId: bigint | null = null
    let instanceIds: bigint[] = []
    // A placement of a linked set (what copies make) reads as the plain Object
    // (or Group) it is, with a "(N linked)" count beside the type when more
    // than one placement shares the shape. Edits made here go to the shape.
    let linked = false
    let linkedKind: 'object' | 'group' | null = null
    let linkedCount = 0
    // The Objects a linked Object's shape is made of (empty for a Group).
    let shapeObjects: bigint[] = []
    if (kind === 'object') {
      nameFromScene = scene.object_name(id)
    } else if (kind === 'group') {
      nameFromScene = scene.group_name(id)
    } else {
      nameFromScene = scene.instance_name(id)
      linked = scene.is_linked(id)
      const def = scene.instance_def(id)
      if (def !== undefined) {
        defId = def
        defName = scene.component_name(def)
        // Every visible sibling placing the same definition, this one included
        // — the "(N instances)" count and the click-to-select set.
        instanceIds = Array.from(scene.instances_of(def))
        if (linked) {
          // A set of one stays on the plain Object/Group layout, no count.
          // The count is every copy that shares the shape; the click selects
          // the ones standing at the top level (a copy nested in a component
          // cannot be selected from here).
          linkedKind = linkedSetKind(scene, def)
          linkedCount = instanceIds.length > 1 ? instanceIds.length : 0
          instanceIds = topLevelCopies(scene, def)
          if (linkedKind === 'object') shapeObjects = Array.from(scene.component_member_objects(def))
        }
      }
    }

    // The label the Outliner would show for this node when it carries no
    // kernel name — the panel falls back to exactly this, never "(unnamed)".
    // The positional index is the node's position within its parent container
    // (buildTreeIndexMap), NOT its position in the flat per-kind id list —
    // the Outliner numbers per container, and the two disagree once an
    // unnamed node sits inside a group.
    const treeIndex = buildTreeIndexMap(
      scene.top_level_nodes().map(nodeRefFromJs),
      (groupId) => scene.group_members(groupId).map(nodeRefFromJs),
    )
    const idx = treeIndex.get(nodeKey(node)) ?? 0
    // A linked copy with no name of its own shows the shared name, else what a plain
    // Object (or Group) with no name is called.
    const defaultLabel = linked
      ? (sharedLinkedLabel(scene, defId ?? undefined) ?? entityLabel(linkedKind ?? 'object', idx))
      : resolveLabel(undefined, defName, kind, idx)

    const tags = nodeTagPaths(scene, kindNum, id)

    // Solid / verdict only for objects: a non-solid object reads its Model
    // Health verdict (the kernel diagnosis, also for a definition member).
    // A linked Object reads its shared shape (one Object, or the first one
    // that is not solid when the set joined several).
    let solid: boolean | null = null
    let health: HealthRow | null = null
    let healthId: bigint | null = null
    const solidIds = kind === 'object' ? [id] : shapeObjects
    if (solidIds.length > 0) {
      solid = solidIds.every((o) => scene.object_solid(o))
      if (!solid) {
        healthId = solidIds.find((o) => !scene.object_solid(o)) ?? null
        if (healthId !== null) health = readHealthReport(scene, docRev, [healthId]).rows[0] ?? null
      }
    }

    return {
      // Curve-only fields: an Object/Group/Instance never has a Segments row.
      drawnLabel: null as string | null,
      ctx: undefined as string | undefined,
      curveKey: null as string | null,
      store: null as string | null,
      segments: null as number | null,
      node,
      kind,
      kindNum,
      id,
      nameFromScene,
      defaultLabel,
      tags,
      solid,
      health,
      defId,
      defName,
      instanceIds,
      linked,
      linkedKind,
      linkedCount,
      healthId,
      smoothIds: kind === 'object' ? [id] : shapeObjects,
      points: null as number | null,
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, docRev, selectedIds, others, t])
  const instanceCount = nodeInfo?.instanceIds.length ?? 0

  // Whether Mend has something to do for the selected open object: the
  // Geometry line then says where to find it (the census is cached per
  // history generation).
  const mendHint = useMemo(() => {
    const row = nodeInfo?.health ?? null
    if (nodeInfo === null || nodeInfo.healthId === null || row === null || nodeInfo.solid === true) return false
    if (!(mendCandidate(row, false) || hasWarpedHoles(row))) return false
    const census = readMendCensus(scene, nodeInfo.healthId, undefined, docRev)
    return census !== null && hasMendWork(census)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, docRev, nodeInfo])

  // --------------------------------------------------------------------------
  // Selection path: where the selected object/group/instance sits, outermost
  // first, for the faint "in A › B › C" line under Type. Same walk and labels
  // as the viewport strip (selectionPath.ts, treeModel.makeLabelFor).
  // --------------------------------------------------------------------------
  const pathSegments = useMemo(() => {
    const node = nodeInfo?.node
    if (node === undefined || (node.kind !== 'object' && node.kind !== 'group' && node.kind !== 'instance')) {
      return []
    }
    const frames = sessionStack ?? []
    const treeIndex = buildTreeIndexMap(
      scene.top_level_nodes().map(nodeRefFromJs),
      (groupId) => scene.group_members(groupId).map(nodeRefFromJs),
    )
    const labelFor = makeLabelFor(scene, treeIndex, new Map(frames.map((f) => [nodeKey(f.node), f.label])))
    const parentOf = (n: NodeRef): NodeRef | undefined => {
      const kindNum = nodeKindToNumber(n.kind)
      if (kindNum < 0) return undefined
      const p = scene.node_parent(kindNum, n.id)
      return p === undefined ? undefined : { kind: 'group', id: p }
    }
    const frameKeys = new Set(frames.map((f) => nodeKey(f.node)))
    return pathAbove(node, { sessionStack: frames, parentOf, sessionMembers }).map((n) => ({
      node: n,
      label: labelFor(n),
      // An open frame is where you are editing, not something to jump to.
      selectable: !frameKeys.has(nodeKey(n)),
    }))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, docRev, nodeInfo?.node, sessionStack, sessionMembers])

  // --------------------------------------------------------------------------
  // World bounding-box (Bounding Box row). Computed for ANY selection — single
  // node OR multi-selection — unlike nodeInfo above, which is single-node
  // only; this is why it's a separate memo rather than a field on nodeInfo.
  // Client-side (objectBounds.worldBoundsForSelection): unions the world AABB
  // of every leaf mesh reachable from the selection. Null for an empty
  // selection or one with no mesh (e.g. only Sketches) — the Bounding Box row
  // just doesn't render in that case.
  // --------------------------------------------------------------------------
  const bounds = useMemo(
    () => worldBoundsForSelection(scene, selectedIds),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [scene, docRev, selectedIds],
  )

  // Volume / Surface area / Size rows for a single or multi selection
  // (measureInfo.ts: kernel `measure_json` per root, memoized by history
  // generation). Null for a selection with no geometry.
  const measure = useMemo(
    () => measureSelection(scene, selectedIds),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [scene, docRev, selectedIds],
  )

  // --------------------------------------------------------------------------
  // Local controlled state for the name input.
  // Sync with the kernel-derived name whenever nodeInfo changes (new selection
  // or doc mutation). This effect is idempotent — calling setLocalName with the
  // same value twice is harmless, so StrictMode double-invoke is safe.
  //
  // The reset is keyed on the selected node's IDENTITY as well as the value:
  // resetting only when the value changes would carry uncommitted typed text
  // across a selection change between two nodes whose kernel names happen to
  // be equal (e.g. both unnamed), and the next blur would silently commit
  // node A's typed name to node B.
  // --------------------------------------------------------------------------
  const syncKey = nodeInfo !== null ? nodeKey(nodeInfo.node) : null
  const [localName, setLocalName] = useState(nodeInfo?.nameFromScene ?? '')
  const prevNameSyncRef = useRef<{ key: string | null; name: string | undefined }>({
    key: null,
    name: undefined,
  })
  useEffect(() => {
    const next = nodeInfo?.nameFromScene
    const prev = prevNameSyncRef.current
    if (syncKey !== prev.key || next !== prev.name) {
      prevNameSyncRef.current = { key: syncKey, name: next }
      setLocalName(next ?? '')
    }
  }, [nodeInfo?.nameFromScene, syncKey])

  // --------------------------------------------------------------------------
  // Rename: the first writable name field, Definition Name before Instance
  // Name. Also runs on mount, for a panel the command itself brought into view.
  // --------------------------------------------------------------------------
  const nameInputRef = useRef<HTMLInputElement>(null)
  const defNameInputRef = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (renameRequest === null) return
    const input = [defNameInputRef.current, nameInputRef.current].find((el) => el !== null && !el.readOnly)
    input?.focus()
    input?.select()
    onRenameFocused?.()
  }, [renameRequest, onRenameFocused])

  // Escape abandons a name edit by blurring the field, and blur commits: this
  // tells the two apart.
  const nameCancelledRef = useRef(false)

  // --------------------------------------------------------------------------
  // Name commit: called on Enter or blur.
  // --------------------------------------------------------------------------
  // The kernel's own lock refusal from any edit made here shows the standard
  // toast (with Unlock / Make Unique) instead of failing silently. True when
  // it was one; anything else is the caller's to handle.
  const toastLockRefusal = useCallback((err: unknown): boolean => {
    const code = parseKernelErrorCode(err)
    if (!isLockRefusalCode(code) && !isNewerRefusalCode(code)) return false
    const raw = err instanceof Error ? err.message : String(err)
    onToast?.(kernelErrorMessage(code ?? 'Unknown', raw), code ?? undefined)
    return true
  }, [onToast])

  const commitName = useCallback(() => {
    if (nameCancelledRef.current) {
      nameCancelledRef.current = false
      return
    }
    if (busy) {
      // A commit blocked by busy leaves no stale typed text behind.
      setLocalName(nodeInfo?.nameFromScene ?? '')
      return
    }
    if (nodeInfo === null || nodeInfo.kindNum === null) return
    // A locked (or frozen) thing cannot be renamed: the field is read-only.
    if (frozenCause(scene, nodeInfo.node) !== null) return
    const trimmed = localName.trim()
    // Pass undefined to clear; pass the string to set. Clearing makes the
    // field fall back to the placeholder default label (Outliner parity).
    try {
      scene.set_node_name(nodeInfo.kindNum, nodeInfo.id, trimmed === '' ? undefined : trimmed)
    } catch (err) {
      if (!toastLockRefusal(err)) throw err
      return
    }
    onNameChanged()
  }, [nodeInfo, localName, scene, onNameChanged, toastLockRefusal, busy])

  // --------------------------------------------------------------------------
  // Definition Name (instances only) — local controlled state + commit,
  // mirroring the name field's identity-keyed reset, but keyed on the
  // DEFINITION's identity, not the instance's: this field edits the shared
  // definition, so cycling between two instances of the same definition
  // keeps an in-progress edit alive (it commits to that one definition
  // either way), while moving to an instance of a different — possibly
  // same-valued — definition resets it, so typed text never leaks onto
  // another component.
  // --------------------------------------------------------------------------
  const [localDefName, setLocalDefName] = useState(nodeInfo?.defName ?? '')
  const defSyncKey = nodeInfo !== null && nodeInfo.defId !== null ? String(nodeInfo.defId) : null
  const prevDefSyncRef = useRef<{ key: string | null; name: string | undefined }>({
    key: null,
    name: undefined,
  })
  useEffect(() => {
    const next = nodeInfo?.defName
    const prev = prevDefSyncRef.current
    if (defSyncKey !== prev.key || next !== prev.name) {
      prevDefSyncRef.current = { key: defSyncKey, name: next }
      setLocalDefName(next ?? '')
    }
  }, [nodeInfo?.defName, defSyncKey])

  const commitDefName = useCallback(() => {
    if (nameCancelledRef.current) {
      nameCancelledRef.current = false
      return
    }
    if (busy) {
      setLocalDefName(nodeInfo?.defName ?? '')
      return
    }
    if (nodeInfo === null || nodeInfo.defId === null) return
    if (frozenCause(scene, nodeInfo.node) !== null) return
    if (nodeInfo.kind === 'instance' && sharedShapeCause(scene, nodeInfo.id) !== null) {
      // The shape is also used inside a locked group: the field is read-only
      // (an in-progress edit snaps back), and the toast says why.
      setLocalDefName(nodeInfo.defName ?? '')
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- the typed kernel error code, not copy
      onToast?.(kernelErrorMessage('LockedNodeViaSharedShape', ''), 'LockedNodeViaSharedShape')
      return
    }
    const trimmed = localDefName.trim()
    try {
      scene.set_component_name(nodeInfo.defId, trimmed === '' ? undefined : trimmed)
    } catch (err) {
      if (!toastLockRefusal(err)) throw err
      setLocalDefName(nodeInfo.defName ?? '')
      return
    }
    onNameChanged()
  }, [nodeInfo, localDefName, scene, onNameChanged, onToast, toastLockRefusal, busy])

  /** Enter commits through blur; Escape restores the shown name and leaves
   *  the field, and goes no further (the viewport's ladder would end
   *  isolation or leave the context). */
  const handleNameKey = (e: React.KeyboardEvent<HTMLInputElement>, restore: () => void) => {
    if (isComposingKey(e)) return
    if (e.key === 'Enter') {
      e.currentTarget.blur()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      nameCancelledRef.current = true
      restore()
      e.currentTarget.blur()
    }
  }

  // --------------------------------------------------------------------------
  // "(N instances)" click: select every instance of the definition. The
  // viewport and the Outliner both render from this one selection state.
  // --------------------------------------------------------------------------
  const selectAllInstances = useCallback(() => {
    if (nodeInfo === null || nodeInfo.instanceIds.length === 0) return
    onSelectMany(nodeInfo.instanceIds.map((id) => ({ kind: 'instance' as const, id })))
  }, [nodeInfo, onSelectMany])

  // --------------------------------------------------------------------------
  // Segments (drawn circles only) — SketchUp's Entity Info "Segments".
  //
  // Editing it RE-FACETS the existing circle: its exact centre and radius are
  // kept and its chords are rebuilt at the new density, as ONE draft on the
  // circle's plane — so a circle drawn on a face, over the void, or half and
  // half re-facets the same way (`draft_refacet_curve`). It is not a setting
  // for the next circle drawn.
  //
  // The commit has to get the selection right: the circle's curve key hashes
  // only its centre and radius, so a selected curve keeps its key through the
  // rebuild, but a selected SHAPE's key is its smallest edge key and is
  // replaced with the facets — so the selection is re-pointed at the rebuilt
  // circle before the panel re-renders, or it would go blank on a stale key.
  // --------------------------------------------------------------------------
  const [localSegments, setLocalSegments] = useState('')
  // Keyed on plane context + curve key: the same circle reached any other
  // way is the same circle, and a different circle never shares the key, so
  // uncommitted text cannot carry from one circle to another.
  const segSyncKey =
    nodeInfo !== null && nodeInfo.curveKey !== null
      ? `${nodeInfo.ctx}:${nodeInfo.curveKey}`
      : null
  const prevSegSyncRef = useRef<{ key: string | null; value: number | null }>({
    key: null,
    value: null,
  })
  useEffect(() => {
    const next = nodeInfo?.segments ?? null
    const prev = prevSegSyncRef.current
    if (segSyncKey !== prev.key || next !== prev.value) {
      prevSegSyncRef.current = { key: segSyncKey, value: next }
      setLocalSegments(next === null ? '' : String(next))
    }
  }, [nodeInfo?.segments, segSyncKey])

  // Escape blurs the field, and blur commits: this tells the two apart.
  const segmentsCancelledRef = useRef(false)

  const commitSegments = useCallback(() => {
    if (segmentsCancelledRef.current) {
      segmentsCancelledRef.current = false
      return
    }
    if (busy) {
      // Busy began mid-edit: drop the typed number rather than leave it
      // looking like a pending change.
      if (nodeInfo?.segments != null) setLocalSegments(String(nodeInfo.segments))
      return
    }
    if (
      nodeInfo === null ||
      nodeInfo.curveKey === null ||
      nodeInfo.ctx === undefined ||
      nodeInfo.segments === null
    ) {
      return
    }
    const ctx = nodeInfo.ctx
    const curveKey = nodeInfo.curveKey
    // Capped at what the kernel call can carry, so a huge count gets the
    // too-large answer rather than wrapping around to a small one.
    const parsed = Math.min(Number.parseInt(localSegments.trim(), 10), 0xffff_ffff)
    if (!Number.isFinite(parsed)) {
      setLocalSegments(String(nodeInfo.segments))
      return
    }
    if (parsed === nodeInfo.segments) return // nothing to do
    if (parsed < MIN_CIRCLE_SEGMENTS) {
      // Refused HERE rather than clamped silently: substituting 24 for what
      // was typed would build a different circle than the one asked for. The
      // kernel refuses this too (`SegmentsBelowFloor`) — this is the same
      // refusal, said before the round trip.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- 'SegmentsBelowFloor' is the typed kernel error code, not copy
      onToast?.(kernelErrorMessage('SegmentsBelowFloor', ''), 'SegmentsBelowFloor')
      setLocalSegments(String(nodeInfo.segments))
      return
    }

    try {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- undo history label; history labels move to structured kinds in a later phase
      runDraft(scene, { kind: 'ctx', ctx }, 'Segments', (d) => {
        scene.draft_refacet_curve(d, keyToId(curveKey), parsed)
      })
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const raw = err instanceof Error ? err.message : String(err)
      onToast?.(kernelErrorMessage(code ?? 'Unknown', raw), code ?? undefined)
      setLocalSegments(String(nodeInfo.segments))
      return
    }

    // Re-point the selection at the rebuilt circle. The facets (and so the
    // run, edge, and shape keys) were replaced; the circle's own curve key
    // (centre and radius) survives, and names the whole circle.
    const pu = readPlaneUnits(scene as unknown as PlaneUnitsScene, ctx)
    let repointTo: NodeRef | null = null
    if (pu !== null) {
      if (nodeInfo.kind === 'draft-curve') {
        repointTo = draftRef('draft-curve', ctx, curveKey)
      } else {
        const unit = pu.units.find((u) => u.curves.some((c) => c.curveKey === curveKey))
        if (unit !== undefined) {
          repointTo = nodeInfo.kind === 'draft-island'
            ? draftRef('draft-island', ctx, unit.key)
            : draftRef('draft-curve', ctx, curveKey)
        }
      }
    }
    if (repointTo !== null) onSelectMany([repointTo])
    onGeometryChanged()
  }, [nodeInfo, localSegments, scene, onGeometryChanged, onSelectMany, onToast, busy])

  // Model Health repairs for an open object (a definition member repairs the
  // shared definition). A refusal toasts the kernel's copy; success goes
  // through the same refresh as any panel edit.
  const runHealthRepair = useCallback(
    (call: () => unknown) => {
      try {
        call()
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const raw = err instanceof Error ? err.message : String(err)
        onToast?.(kernelErrorMessage(code ?? 'Unknown', raw), code ?? undefined)
        return
      }
      onGeometryChanged()
    },
    [onToast, onGeometryChanged],
  )

  // Thicken… on a flat surface: one `hew.solid.thicken` through the API's
  // transaction path (the same one the panel's batches use), refusals toasted.
  const [thickenOpen, setThickenOpen] = useState(false)
  const runThicken = useCallback(
    (row: HealthRow, distance: number, centered: boolean) => {
      // Busy: the dialog stays up and shows the reason (it is not closed silently).
      if (busy) return
      // A pending open or import holds the document without the plugin store.
      if (isDocumentHeld()) {
        pulseBusy()
        return
      }
      setThickenOpen(false)
      try {
        const result = runBatch(scene, (n) => batchLabel('thicken', n), [thickenOp(row, distance, centered)])
        if (result.failed.length > 0) {
          onToast?.(failureLine('thicken', result.failed[0].explanation))
          return
        }
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const raw = err instanceof Error ? err.message : String(err)
        onToast?.(code !== null ? kernelErrorMessage(code, raw) : raw, code ?? undefined)
        return
      }
      onGeometryChanged()
    },
    [scene, onToast, onGeometryChanged, busy],
  )

  // --------------------------------------------------------------------------
  // Tag add state — hidden behind a "+" affordance (HIG-style disclosure).
  // The field is a TagCombobox: a list of the document's tags under a text
  // input. Its text is held here.
  // --------------------------------------------------------------------------
  const [addingTag, setAddingTag] = useState(false)
  const [tagInput, setTagInput] = useState('')

  // Close the add-tag field whenever the selection changes (single node or
  // the whole multi-selection).
  const selectedKeyForReset = nodeInfo !== null ? nodeKey(nodeInfo.node) : selectedIds.map(nodeKey).join('|')
  const prevSelectedKeyRef = useRef<string | null>(selectedKeyForReset)
  useEffect(() => {
    if (prevSelectedKeyRef.current !== selectedKeyForReset) {
      prevSelectedKeyRef.current = selectedKeyForReset
      setAddingTag(false)
      setTagInput('')
      setThickenOpen(false)
    }
  }, [selectedKeyForReset])

  // ---- Multi-selection tags ------------------------------------------
  // Every taggable node in the selection (objects/groups/instances; sketch
  // entities carry no tags), as the parallel kind/id lists the kernel's
  // `*_many` calls take, plus the tags carried by EVERY one of them — the
  // intersection. A tag only some of the selection carries is not shown:
  // this section answers "what is true of the whole selection", so + adds
  // a tag to all (and it appears at once) and × removes it from all
  // (playtest round 2: a union-with-counts view read as noise).
  const multi = useMemo(() => {
    if (selectedIds.length === 0 || (selectedIds.length < 2 && others === 0)) return null
    const kinds: number[] = []
    const ids: bigint[] = []
    let common: Map<string, string[]> | null = null
    for (const node of selectedIds) {
      const kindNum = nodeKindToNumber(node.kind)
      if (kindNum < 0) continue
      kinds.push(kindNum)
      ids.push(node.id)
      const own = new Map<string, string[]>()
      for (const path of nodeTagPaths(scene, kindNum, node.id)) own.set(tagPathKey(path), path)
      if (common === null) {
        common = own
      } else {
        for (const key of [...common.keys()]) {
          if (!own.has(key)) common.delete(key)
        }
      }
    }
    if (kinds.length === 0) return null
    const tags = [...(common ?? new Map<string, string[]>()).values()].sort((a, b) => a.join('/').localeCompare(b.join('/')))
    return { kinds, ids, tags }
    // docRev: tags change on every mutation without changing identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedIds, others, scene, docRev])

  // ---- Materials row ---------------------------------------------------
  // The union of every material on the selection (see selectionMaterials).
  const materialIds = useMemo(() => {
    const nodes = selectedIds.filter((n) => n.kind === 'object' || n.kind === 'group' || n.kind === 'instance')
    return nodes.length === 0 ? [] : selectionMaterials(scene, nodes)
    // docRev: paint changes on every mutation without changing identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedIds, scene, docRev])

  // ---- Lock (OW-1) -----------------------------------------------------
  // What the Locked checkbox shows and the fields obey. A node is FROZEN
  // when it is locked or sits inside something locked; the kernel refuses to
  // change a frozen node, so its name and tags show read-only.
  const lockState = useMemo(() => {
    const nodes = selectedIds.filter((n) => isLockableKind(n.kind))
    if (nodes.length === 0 || nodes.length !== selectedIds.length) return null
    // The box acts on the person's lock only: a node that is read-only just
    // because a newer Hew wrote it has no lock to set, so it is left out of
    // the count, the checked state and the action (section 5 controls table).
    const actionable = nodes.filter((n) => !isNewerOnly(scene, n))
    const lockedCount = actionable.filter((n) => isLocked(scene, n)).length
    const frozenCount = nodes.filter((n) => frozenCause(scene, n) !== null).length
    // Frozen by data from a newer Hew and not locked by the person: the box
    // cannot help these. The newest release among them names what to install.
    const newerOnlyCount = nodes.filter((n) => isNewerOnly(scene, n)).length
    const newerNodes = nodes.filter((n) => frozenReason(scene, n) === 'newer')
    const newerSince = newerNodes.reduce<string | null>((acc, n) => higherSince(acc, newerSinceFor(scene, n)), null)
    const approx = nodes.some((n) => nodeNewer(scene, n)?.approx === true)
    return { nodes, actionable, lockedCount, frozenCount, newerOnlyCount, newerCount: newerNodes.length, newerSince, approx }
    // docRev: a lock changes without the selection changing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedIds, scene, docRev])
  const frozenSingle = nodeInfo !== null && lockState !== null && lockState.frozenCount > 0
  // The Definition Name edits the shared shape: also read-only when a copy of
  // it sits inside a locked group (the indirect case), though this copy is free.
  const defNameLocked = useMemo(
    () => frozenSingle || (nodeInfo !== null && nodeInfo.kind === 'instance' && sharedShapeCause(scene, nodeInfo.id) !== null),
    // docRev: a lock elsewhere changes without the selection changing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [frozenSingle, nodeInfo, scene, docRev],
  )
  const lockedBox = useRef<HTMLInputElement | null>(null)
  const lockIndeterminate = lockState !== null && lockState.lockedCount > 0 && lockState.lockedCount < lockState.actionable.length
  useEffect(() => {
    if (lockedBox.current !== null) lockedBox.current.indeterminate = lockIndeterminate
  })
  const toggleLocked = useCallback((next: boolean) => {
    if (busy) return
    if (lockState === null) return
    try {
      setNodesLocked(scene, lockState.actionable, next)
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const raw = err instanceof Error ? err.message : String(err)
      onToast?.(kernelErrorMessage(code ?? 'Unknown', raw), code ?? undefined)
      return
    }
    onLockChanged?.()
  }, [lockState, scene, onToast, onLockChanged, busy])

  const handleAddTag = useCallback((segments: string[]): boolean => {
    if (busy || segments.length === 0) return false
    if (nodeInfo !== null && nodeInfo.kindNum !== null) {
      try {
        scene.add_node_tag(nodeInfo.kindNum, nodeInfo.id, segments)
      } catch (err) {
        if (!toastLockRefusal(err)) throw err
        return false
      }
    } else if (multi !== null) {
      // One undo step across the whole selection (kernel compound). Locked
      // items are left behind (OW-1), with one toast saying so.
      try {
        const go = leaveBehindIds(scene, multi, onToast)
        if (go === null) return false
        scene.add_node_tag_many(new Uint8Array(go.kinds), new BigUint64Array(go.ids), segments)
      } catch (err) {
        if (toastLockRefusal(err)) return false
        const errorText = err instanceof Error ? err.message : String(err)
        onToast?.(t`Add tag failed: ${errorText}`)
        return false
      }
    } else {
      return false
    }
    setTagInput('')
    setAddingTag(false)
    onTagsChanged()
    return true
  }, [nodeInfo, multi, scene, onTagsChanged, onToast, toastLockRefusal, busy])

  const cancelAddTag = useCallback(() => {
    setTagInput('')
    setAddingTag(false)
  }, [])

  const handleRemoveTagFromAll = useCallback((path: string[]) => {
    if (busy) return
    if (multi === null) return
    try {
      const go = leaveBehindIds(scene, multi, onToast)
      if (go === null) return
      scene.remove_node_tag_many(new Uint8Array(go.kinds), new BigUint64Array(go.ids), path)
    } catch (err) {
      if (toastLockRefusal(err)) return
      const errorText = err instanceof Error ? err.message : String(err)
      onToast?.(t`Remove tag failed: ${errorText}`)
      return
    }
    onTagsChanged()
  }, [multi, scene, onTagsChanged, onToast, toastLockRefusal, busy])

  const handleRemoveTag = useCallback((path: string[]) => {
    if (busy) return
    if (nodeInfo === null || nodeInfo.kindNum === null) return
    try {
      scene.remove_node_tag(nodeInfo.kindNum, nodeInfo.id, path)
    } catch (err) {
      if (!toastLockRefusal(err)) throw err
      return
    }
    onTagsChanged()
  }, [nodeInfo, scene, onTagsChanged, toastLockRefusal, busy])

  // A selected dimension or leader text (read-only). Re-derived on every
  // document change, since the text and tags can change without the id doing so.
  const annotationInfo = useMemo(() => {
    if (selectedIds.length !== 0 || selectedAnnotation === null) return null
    const ann = scene as unknown as AnnotationScene
    const kind = ann.annotation_kind(selectedAnnotation)
    if (kind === undefined) return null
    const type = kind === 'leader' ? t`Text` : kind === 'radial' ? t`Radial dimension` : t`Dimension`
    const name = kind === 'leader' ? ann.annotation_text(selectedAnnotation) || type : type
    const tags = (ann.annotation_tags?.(selectedAnnotation) ?? []).map((t) => t.split('/'))
    return { name, type, tags }
    // docRev: text and tags change on every mutation without changing identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, selectedIds, selectedAnnotation, docRev, t])

  // A selected construction guide (read-only).
  const guideInfo = useMemo(() => {
    if (selectedIds.length !== 0 || selectedAnnotation !== null || selectedGuide === null) return null
    const guides = scene as unknown as GuideScene
    const kind = guides.guide_kind(selectedGuide)
    if (kind === undefined) return null
    const tags = guides.guide_tags(selectedGuide).map((t) => t.split('/'))
    return { name: kind === 'point' ? t`Guide point` : t`Guide line`, type: t`Guide`, tags }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, selectedIds, selectedAnnotation, selectedGuide, docRev, t])

  // --------------------------------------------------------------------------
  // Render
  // --------------------------------------------------------------------------

  if (annotationInfo !== null) {
    return (
      <div style={PANEL_STYLE}>
        <div>
          <div style={LABEL_STYLE}><Trans>Name</Trans></div>
          <div style={VALUE_STYLE}>{annotationInfo.name}</div>
        </div>
        <div>
          <div style={LABEL_STYLE}><Trans>Type</Trans></div>
          <div style={VALUE_STYLE}>{annotationInfo.type}</div>
        </div>
        {annotationInfo.tags.length > 0 && (
          <div>
            <div style={LABEL_STYLE}><Trans>Tags</Trans></div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
              {annotationInfo.tags.map((path) => (
                <div key={path.join('/')} style={VALUE_STYLE}>
                  {path.join(' / ')}
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    )
  }

  if (guideInfo !== null) {
    return (
      <div style={PANEL_STYLE}>
        <div>
          <div style={LABEL_STYLE}><Trans>Name</Trans></div>
          <div style={VALUE_STYLE}>{guideInfo.name}</div>
        </div>
        <div>
          <div style={LABEL_STYLE}><Trans>Type</Trans></div>
          <div style={VALUE_STYLE}>{guideInfo.type}</div>
        </div>
        {guideInfo.tags.length > 0 && (
          <div>
            <div style={LABEL_STYLE}><Trans>Tags</Trans></div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
              {guideInfo.tags.map((path) => (
                <div key={path.join('/')} style={VALUE_STYLE}>
                  {path.join(' / ')}
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    )
  }

  // Nothing selected → an empty panel, no boilerplate.
  if (nodeInfo === null && selectedIds.length === 0 && others === 0) {
    return <div style={PANEL_STYLE} />
  }

  // Multi-selection → a quiet count line, the union Bounding Box of every
  // selected node's mesh (if any), and a Tags section for the whole
  // selection: a chip per tag EVERY selected node carries, × removes it from
  // every selected node, + adds one to every selected node — each as ONE
  // undo step (playtest: "apply a tag to multiple selected objects").
  if (nodeInfo === null) {
    return (
      <div style={PANEL_STYLE}>
      {busyReason !== undefined && (
        <div role="status" data-testid="object-info-busy" style={{ ...VALUE_STYLE, color: 'var(--text-faint, #888)', padding: '4px 8px' }}>
          {busyReason}
        </div>
      )}
        <div style={{ fontSize: '11px', color: 'var(--text-faint, #666)', padding: '4px 8px' }}>
          {countLine ?? plural(selectedCount, { one: '# selected', other: '# selected' })}
        </div>
        {lockState !== null && (
          <div data-testid="object-info-locked" style={{ padding: '4px 8px' }}>
            <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
              <input
                ref={lockedBox}
                type="checkbox"
                checked={lockState.actionable.length > 0 && lockState.lockedCount === lockState.actionable.length}
                disabled={lockState.actionable.length === 0 || busy}
                title={busyReason}
                onChange={(e) => toggleLocked(e.target.checked)}
              />
              <span style={{ ...LABEL_STYLE, marginBottom: 0 }}><Trans>Locked</Trans></span>
            </label>
          </div>
        )}
        {bounds !== null && <BoundingBoxRow bounds={bounds} />}
        <SmoothSection
          scene={scene}
          docRev={docRev}
          objects={selectedIds.filter((n) => n.kind === 'object').map((n) => n.id)}
          onGeometryChanged={onGeometryChanged}
          onToast={onToast}
        />
        {measure !== null && <MeasureRows measure={measure} display={lengthDisplay} />}
        {multi !== null && (
          <div>
            <div style={{ display: 'flex', alignItems: 'center', gap: '6px', marginBottom: '2px' }}>
              <div style={{ ...LABEL_STYLE, marginBottom: 0 }}><Trans>Tags</Trans></div>
              {!addingTag && (
                <button
                  onClick={() => setAddingTag(true)}
                  disabled={busy}
                  title={busyReason ?? t`Add tag to all selected`}
                  aria-label={t`Add tag to all selected`}
                  style={ADD_TAG_BUTTON_STYLE}
                >
                  +
                </button>
              )}
            </div>
            {multi.tags.length > 0 && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
                {multi.tags.map((path) => {
                  const tagPath = path.join(' / ')
                  return (
                    <TagChip
                      key={tagPathKey(path)}
                      path={path}
                      onRemove={busy ? undefined : () => handleRemoveTagFromAll(path)}
                      onSelect={onSelectTag}
                      removeLabel={t`Remove tag ${tagPath} from all selected`}
                    />
                  )
                })}
              </div>
            )}
            {addingTag && !busy && (
              <TagCombobox
                scene={scene}
                value={tagInput}
                onValueChange={setTagInput}
                carried={new Set(multi.tags.map(tagPathKey))}
                onAdd={handleAddTag}
                onCancel={cancelAddTag}
                label={t`New tag for all selected`}
                inputStyle={INPUT_STYLE}
                style={{ marginTop: multi.tags.length > 0 ? '6px' : '2px' }}
              />
            )}
          </div>
        )}
        {multi !== null && <MaterialsRow key={selectedKeyForReset} ids={materialIds} scene={scene} onSelect={onSelectMaterial} />}
      </div>
    )
  }

  const drawnLength = (nodeInfo as { length?: number | null }).length ?? null

  return (
    <div style={PANEL_STYLE}>
      {busyReason !== undefined && (
        <div role="status" data-testid="object-info-busy" style={{ ...VALUE_STYLE, color: 'var(--text-faint, #888)', padding: '4px 8px' }}>
          {busyReason}
        </div>
      )}
      {/* Name — sketches can't be named yet; show the read-only default label
       * instead. A component instance splits into Definition Name (the shared
       * label — renames every instance) and Instance Name (this placement's
       * own override; the Outliner then shows "Instance (Definition)"). */}
      {nodeInfo.kind !== 'object' && nodeInfo.kind !== 'group' && nodeInfo.kind !== 'instance' ? (
        <div>
          <div style={LABEL_STYLE}><Trans>Name</Trans></div>
          <div style={VALUE_STYLE}>{nodeInfo.defaultLabel}</div>
        </div>
      ) : nodeInfo.kind === 'instance' && !nodeInfo.linked ? (
        <>
          <div>
            <div style={LABEL_STYLE}><Trans>Definition Name</Trans></div>
            <input
              style={INPUT_STYLE}
              ref={defNameInputRef}
              aria-label={t`Definition Name`}
              value={localDefName}
              readOnly={defNameLocked || busy}
              onChange={(e) => setLocalDefName(e.target.value)}
              onBlur={commitDefName}
              onKeyDown={(e) => handleNameKey(e, () => setLocalDefName(nodeInfo.defName ?? ''))}
              title={t`Shared by every instance of this component`}
              spellCheck={false}
            />
          </div>
          <div>
            <div style={LABEL_STYLE}><Trans>Instance Name</Trans></div>
            <input
              style={INPUT_STYLE}
              ref={nameInputRef}
              aria-label={t`Instance Name`}
              value={localName}
              readOnly={frozenSingle || busy}
              onChange={(e) => setLocalName(e.target.value)}
              onBlur={commitName}
              onKeyDown={(e) => handleNameKey(e, () => setLocalName(nodeInfo.nameFromScene ?? ''))}
              placeholder={nodeInfo.defaultLabel}
              title={t`This instance only — leave empty to show the definition name`}
              spellCheck={false}
            />
          </div>
        </>
      ) : (
        <div>
          <div style={LABEL_STYLE}><Trans>Name</Trans></div>
          <input
            ref={nameInputRef}
            style={INPUT_STYLE}
            value={localName}
            readOnly={frozenSingle || busy}
            onChange={(e) => setLocalName(e.target.value)}
            onBlur={commitName}
            onKeyDown={(e) => handleNameKey(e, () => setLocalName(nodeInfo.nameFromScene ?? ''))}
            placeholder={nodeInfo.defaultLabel}
            spellCheck={false}
          />
        </div>
      )}

      {/* Locked (OW-1): a locked thing cannot change until it is unlocked.
       * While it is, the name and tags above and below are read-only. */}
      {lockState !== null && (
        <div data-testid="object-info-locked">
          <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
            <input
              ref={lockedBox}
              type="checkbox"
              checked={lockState.actionable.length > 0 && lockState.lockedCount === lockState.actionable.length}
              disabled={lockState.actionable.length === 0 || busy}
              title={busyReason}
              onChange={(e) => toggleLocked(e.target.checked)}
            />
            <span style={{ ...LABEL_STYLE, marginBottom: 0 }}><Trans>Locked</Trans></span>
          </label>
          {nodeInfo !== null && frozenSingle && lockState.lockedCount === 0 && lockState.newerOnlyCount === 0 && (
            <div style={{ ...VALUE_STYLE, color: 'var(--text-faint, #888)' }}>
              <Trans>Part of something that is locked.</Trans>
            </div>
          )}
          {nodeInfo !== null && lockState.newerCount > 0 && (
            <div data-testid="object-info-newer" style={{ ...VALUE_STYLE, color: 'var(--text-faint, #888)' }}>
              {newerInfoLine(lockState.newerSince)}
            </div>
          )}
          {nodeInfo !== null && lockState.approx && (
            <div data-testid="object-info-approx" style={{ ...VALUE_STYLE, color: 'var(--text-faint, #888)' }}>
              <Trans>Shown approximately.</Trans>
            </div>
          )}
        </div>
      )}

      {/* Type — an instance also shows how many placements share its
       * definition; the count selects them all (viewport + Outliner). */}
      <div>
        <div style={LABEL_STYLE}><Trans>Type</Trans></div>
        <div style={VALUE_STYLE}>
          <span>{nodeInfo.drawnLabel ?? (nodeInfo.kind === 'instance' && nodeInfo.linked ? kindLabel(nodeInfo.linkedKind ?? 'object') : kindLabel(nodeInfo.kind))}</span>
          {nodeInfo.linkedCount > 1 && (
            <>
              {' '}
              <button
                type="button"
                data-testid="object-info-linked-count"
                onClick={selectAllInstances}
                title={t`Select every linked copy`}
                style={LINK_BUTTON_STYLE}
              >
                {`(${linkedCountLabel(nodeInfo.linkedCount)})`}
              </button>
            </>
          )}
          {nodeInfo.store !== null && (
            <div data-testid="object-info-store" style={{ ...VALUE_STYLE, color: 'var(--text-faint, #888)' }}>
              {nodeInfo.store}
            </div>
          )}
          {nodeInfo.kind === 'instance' && !nodeInfo.linked && nodeInfo.instanceIds.length > 0 && (
            <>
              {' '}
              <button
                onClick={selectAllInstances}
                title={t`Select every instance of this component`}
                style={{
                  background: 'none',
                  border: 'none',
                  padding: 0,
                  font: 'inherit',
                  fontFamily: 'var(--font-family-ui)',
                  color: 'var(--accent-base, #7aa7e0)',
                  cursor: 'pointer',
                }}
              >
                {plural(instanceCount, { one: '(# instance)', other: '(# instances)' })}
              </button>
            </>
          )}
          {pathSegments.length > 0 && (
            <div
              data-testid="object-info-path"
              style={{ ...VALUE_STYLE, color: 'var(--text-faint, #888)', marginTop: '1px' }}
            >
              {t({ comment: 'Precedes the list of groups and components that contain the selection, e.g. "in Kitchen › Cabinet"', message: 'in' })}{' '}
              {pathSegments.map((seg, i) => {
                const segLabel = seg.label
                return (
                <span key={nodeKey(seg.node)}>
                  {i > 0 && (
                    <>
                      {' '}
                      <span className="hew-ltr hew-flip-icon">›</span>
                      {' '}
                    </>
                  )}
                  {seg.selectable ? (
                    <button
                      type="button"
                      onClick={() => onSelectMany([seg.node])}
                      title={t`Select ${segLabel}`}
                      style={{
                        background: 'none',
                        border: 'none',
                        padding: 0,
                        font: 'inherit',
                        color: 'var(--accent-base, #7aa7e0)',
                        cursor: 'pointer',
                      }}
                    >
                      {seg.label}
                    </button>
                  ) : (
                    seg.label
                  )}
                </span>
                )
              })}
            </div>
          )}
        </div>
      </div>

      {/* Length — a drawn line, or a curve (the sum of its edges). */}
      {drawnLength !== null && (
        <div>
          <div style={LABEL_STYLE}><Trans>Length</Trans></div>
          <div style={VALUE_STYLE} data-testid="object-info-length">{formatLength(drawnLength)}</div>
        </div>
      )}

      {/* Points — a drawn thing only: how many distinct vertices its line
       * work has. Read-only, unlike Segments below — only a circle has a
       * facet density to edit, the rest is the shape as drawn. */}
      {nodeInfo.points !== null && (
        <div>
          <div style={LABEL_STYLE}><Trans>Points</Trans></div>
          <div style={VALUE_STYLE}>{nodeInfo.points}</div>
        </div>
      )}

      {/* Segments — a drawn circle only, on a face or over the void. Editing it
       * re-facets that circle in place (one undo step); the circle itself,
       * its centre and its radius are unchanged. Commits on Enter or blur, like the name fields. */}
      {nodeInfo.segments !== null && (
        <div>
          <div style={LABEL_STYLE}><Trans>Segments</Trans></div>
          <input
            style={INPUT_STYLE}
            aria-label={t`Segments`}
            type="number"
            min={MIN_CIRCLE_SEGMENTS}
            step={1}
            value={localSegments}
            readOnly={busy}
            onChange={(e) => setLocalSegments(e.target.value)}
            onBlur={commitSegments}
            onKeyDown={(e) => {
              if (isComposingKey(e)) return
              if (e.key === 'Enter') {
                e.currentTarget.blur()
              } else if (e.key === 'Escape') {
                // A focused input's own Escape-revert must not ALSO pop the
                // enclosing group/component edit context — same class as the
                // dialogs' Escape dismiss (see dialogs.test.tsx). Stopping
                // propagation here doesn't change the revert contract itself.
                e.stopPropagation()
                setLocalSegments(String(nodeInfo.segments))
                segmentsCancelledRef.current = true
                e.currentTarget.blur()
              }
            }}
            title={busyReason ?? t`How many straight facets this circle is drawn with (minimum ${MIN_CIRCLE_SEGMENTS}). Changing it rebuilds the circle.`}
            spellCheck={false}
          />
        </div>
      )}

      {/* Geometry — only for objects: Solid, or the Model Health verdict
       * ("Surface" is a sheet drawn on purpose, never styled as a problem)
       * with a Show link into the Model Health panel. */}
      {nodeInfo.solid !== null && (
        <div>
          <div style={LABEL_STYLE}><Trans>Geometry</Trans></div>
          <div
            style={{
              ...VALUE_STYLE,
              color: nodeInfo.solid
                ? 'var(--status-solid)'
                : 'var(--text-secondary)',
              fontWeight: 'bold',
              display: 'flex',
              alignItems: 'baseline',
              gap: '8px',
              flexWrap: 'wrap',
            }}
          >
            <span data-object-verdict>
              {/* oxlint-disable-next-line lingui/no-unlocalized-strings -- 'closerLook' is a health row-class identifier, not copy */}
              {nodeInfo.solid ? t`Solid` : geometryLine(nodeInfo.health === null ? 'closerLook' : classifyRow(nodeInfo.health), nodeInfo.health?.rims.length ?? 0, nodeInfo.health?.accepted ?? false, nodeInfo.health === null ? undefined : openReason(nodeInfo.health))}
            </span>
            {nodeInfo.health !== null && !nodeInfo.solid && (
              <>
                {canCloseRow(nodeInfo.health) && (
                  <button
                    type="button"
                    title={busyReason ?? TOOLTIP.close(rowPlacements(nodeInfo.health))}
                    style={HEALTH_ACTION_STYLE}
                    disabled={busy}
                    onClick={() => runHealthRepair(() => scene.cap_rims(nodeInfo.healthId!, null))}
                  >
                    {ACTION.close}
                  </button>
                )}
                {classifyRow(nodeInfo.health) === 'flatPanels' && (
                  <button
                    type="button"
                    title={busyReason ?? TOOLTIP.addThickness}
                    disabled={busy}
                    style={HEALTH_ACTION_STYLE}
                    onClick={() => setThickenOpen(true)}
                  >
                    {ACTION.addThickness}
                  </button>
                )}
                <button
                  type="button"
                  title={busyReason ?? (nodeInfo.health.accepted ? TOOLTIP.unkeep(rowPlacements(nodeInfo.health)) : TOOLTIP.keep(rowPlacements(nodeInfo.health)))}
                  style={HEALTH_ACTION_STYLE}
                  disabled={busy}
                  onClick={() => runHealthRepair(() => scene.set_accepted_surface(nodeInfo.healthId!, !nodeInfo.health!.accepted))}
                >
                  {nodeInfo.health.accepted ? ACTION.unkeep : ACTION.keep}
                </button>
              </>
            )}
            {thickenOpen && nodeInfo.health !== null && (
              <ThickenDialog
                count={1}
                onCancel={() => setThickenOpen(false)}
                busyReason={busyReason}
                onConfirm={(distance, centered) => runThicken(nodeInfo.health!, distance, centered)}
              />
            )}
            {!nodeInfo.solid && onShowHealth !== undefined && (
              <button
                type="button"
                aria-label={ACTION.showInList}
                onClick={() => onShowHealth(nodeInfo.healthId!)}
                style={{
                  background: 'none',
                  border: 'none',
                  padding: 0,
                  cursor: 'pointer',
                  color: 'var(--accent-base)',
                  fontFamily: 'inherit',
                  fontSize: 'inherit',
                  fontWeight: 'normal',
                  textDecoration: 'underline',
                }}
              >
                {ACTION.showInList}
              </button>
            )}
            {mendHint && (
              <span data-object-mend-hint style={{ fontWeight: 'normal', color: 'var(--text-faint)', flexBasis: '100%' }}>
                {MEND.hint}
              </span>
            )}
          </div>
        </div>
      )}

      {/* Smooth and Soften — objects only, a linked Object included (it acts
       * on the shared shape, so every copy follows). */}
      {nodeInfo.smoothIds.length > 0 && (
        <SmoothSection scene={scene} docRev={docRev} objects={nodeInfo.smoothIds} onGeometryChanged={onGeometryChanged} onToast={onToast} />
      )}

      {/* Bounding Box — world AABB extents; hidden for a mesh-less selection
       * (e.g. a Sketch, or a stale instance). */}
      {bounds !== null && <BoundingBoxRow bounds={bounds} />}
      {measure !== null && <MeasureRows measure={measure} display={lengthDisplay} />}

      {/* Tags — sketches can't be tagged yet. Empty state is just the "+"
       * button next to the label: no chips, no "No tags" text. */}
      {(nodeInfo.kind === 'object' || nodeInfo.kind === 'group' || nodeInfo.kind === 'instance') && (
      <div>
        <div style={{ display: 'flex', alignItems: 'center', gap: '6px', marginBottom: '2px' }}>
          <div style={{ ...LABEL_STYLE, marginBottom: 0 }}><Trans>Tags</Trans></div>
          {!addingTag && !frozenSingle && (
            <button
              onClick={() => setAddingTag(true)}
              disabled={busy}
              title={busyReason ?? t`Add tag`}
              aria-label={t`Add tag`}
              style={ADD_TAG_BUTTON_STYLE}
            >
              +
            </button>
          )}
        </div>

        {nodeInfo.tags.length > 0 && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
            {nodeInfo.tags.map((path) => (
              <TagChip
                key={tagPathKey(path)}
                path={path}
                onRemove={frozenSingle || busy ? undefined : () => handleRemoveTag(path)}
                onSelect={onSelectTag}
              />
            ))}
          </div>
        )}

        {/* Add-tag field — revealed by the "+" button. */}
        {addingTag && !busy && (
          <TagCombobox
            scene={scene}
            value={tagInput}
            onValueChange={setTagInput}
            carried={new Set(nodeInfo.tags.map(tagPathKey))}
            onAdd={handleAddTag}
            onCancel={cancelAddTag}
            label={t`New tag`}
            inputStyle={INPUT_STYLE}
            style={{ marginTop: nodeInfo.tags.length > 0 ? '6px' : '2px' }}
          />
        )}
      </div>
      )}

      {/* Materials — everything painted on the selection, union over a
       * group's or component's contents. Same eligibility as Tags. */}
      {(nodeInfo.kind === 'object' || nodeInfo.kind === 'group' || nodeInfo.kind === 'instance') && (
        <MaterialsRow key={selectedKeyForReset} ids={materialIds} scene={scene} onSelect={onSelectMaterial} />
      )}
    </div>
  )
}

// ---------------------------------------------------------------------------
// MaterialsRow — a swatch and a name per distinct material on the selection.
// Clicking one selects it in the Materials pane. Read-only: there is no
// remove affordance (unpainting is the Paint tool's job). Shows "None" when
// nothing is painted; past MAX_MATERIAL_SWATCHES the rest fold into a
// "+N more" button that expands the list.
// ---------------------------------------------------------------------------

/** Swatches shown before the rest fold into "+N more". */
export const MAX_MATERIAL_SWATCHES = 12

function MaterialsRow({
  ids,
  scene,
  onSelect,
}: {
  ids: bigint[]
  scene: WasmScene
  onSelect?: (id: bigint) => void
}) {
  const { t } = useLingui()
  const [expanded, setExpanded] = useState(false)
  const shown = expanded ? ids : ids.slice(0, MAX_MATERIAL_SWATCHES)
  const hidden = ids.length - shown.length
  return (
    <div data-testid="object-info-materials">
      <div style={LABEL_STYLE}><Trans>Materials</Trans></div>
      {ids.length === 0 ? (
        <div style={{ ...VALUE_STYLE, color: 'var(--text-secondary, #ccc)' }}><Trans>None</Trans></div>
      ) : (
        <div style={{ display: 'flex', flexDirection: 'column', gap: '2px' }}>
          {shown.map((id) => {
            const info = scene.material_info(id)
            if (info === undefined) return null
            const name = info.name()
            const hex = '#' + [info.r(), info.g(), info.b()].map((c) => c.toString(16).padStart(2, '0')).join('')
            return (
              <button
                key={id.toString()}
                data-testid="material-entry"
                title={t`Show in Materials pane`}
                onClick={() => onSelect?.(id)}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: '6px',
                  background: 'none',
                  border: 'none',
                  padding: '1px 0',
                  textAlign: 'start',
                  cursor: onSelect !== undefined ? 'pointer' : 'default',
                  ...VALUE_STYLE,
                  minWidth: 0,
                }}
              >
                <span
                  aria-hidden="true"
                  style={{
                    width: '14px',
                    height: '14px',
                    borderRadius: '2px',
                    border: '1px solid var(--border-strong, #444)',
                    background: hex,
                    flexShrink: 0,
                  }}
                />
                <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{name}</span>
              </button>
            )
          })}
          {hidden > 0 && (
            <button
              onClick={() => setExpanded(true)}
              style={{
                background: 'none',
                border: 'none',
                padding: '1px 0',
                textAlign: 'start',
                cursor: 'pointer',
                color: 'var(--text-muted, #999)',
                fontSize: '11px',
                fontFamily: 'var(--font-family-ui)',
              }}
            >
              <Trans>+{hidden} more</Trans>
            </button>
          )}
        </div>
      )}
    </div>
  )
}

// ---------------------------------------------------------------------------
// BoundingBoxRow — world AABB extents as "X 12mm × Y 34mm × Z 56mm", each
// axis letter colored to match the viewport's axis colors (X=red, Y=green,
// Z=blue — Z is height) and each extent formatted with the same length
// formatter Tape Measure / typed entry use, so it always reads in the
// active length format (docs/dev/DEVELOPMENT.md rule 6 — display-layer
// formatting only, kernel lengths stay f64 meters throughout). Labeled
// "Bounding Box" (not "Dimensions") so it's clear the three numbers are the
// selection's axis-aligned extents, not e.g. a single object property.
// ---------------------------------------------------------------------------

/* oxlint-disable lingui/no-unlocalized-strings -- X/Y/Z are axis names, kept as in SketchUp */
function BoundingBoxRow({ bounds }: { bounds: Bounds }) {
  const [ex, ey, ez] = boundsExtents(bounds)
  return (
    <div>
      <div style={LABEL_STYLE}><Trans>Bounding Box</Trans></div>
      <div style={VALUE_STYLE}>
        <span style={{ color: 'var(--axis-red)' }}>X</span> {formatLength(ex)}
        <span style={{ color: 'var(--text-faint, #888)' }}> × </span>
        <span style={{ color: 'var(--axis-green)' }}>Y</span> {formatLength(ey)}
        <span style={{ color: 'var(--text-faint, #888)' }}> × </span>
        <span style={{ color: 'var(--axis-blue)' }}>Z</span> {formatLength(ez)}
      </div>
    </div>
  )
}
/* oxlint-enable lingui/no-unlocalized-strings */

// ---------------------------------------------------------------------------
// MeasureRows — Volume, Surface area, and Size under the Bounding Box. Values
// are formatted in the active display units (units.ts), display only. An open
// leaf makes the volume meaningless, so it reads "—" with a "Not closed" note.
// ---------------------------------------------------------------------------

/* oxlint-disable lingui/no-unlocalized-strings -- axis letters and the dash glyph */
function MeasureRows({ measure, display }: { measure: SelectionMeasure; display: LengthDisplay }) {
  const { t } = useLingui()
  const { format, precision } = display
  const sizeTitle =
    measure.sizeSource === null
      ? t`Size along the world axes`
      : measure.sizeSource === 'attribute'
        ? t`Size along the part axes (set on this part)`
        : t`Size along the part axes (from its largest face)`
  return (
    <>
      <div>
        <div style={LABEL_STYLE}><Trans>Volume</Trans></div>
        <div style={VALUE_STYLE} data-testid="measure-volume">
          {measure.volume === null ? (
            <>
              <span>—</span>
              <span style={{ color: 'var(--text-faint, #888)' }}> <Trans>Not closed</Trans></span>
            </>
          ) : (
            formatVolumeIn(measure.volume, format, precision)
          )}
        </div>
      </div>
      <div>
        <div style={LABEL_STYLE}><Trans>Surface area</Trans></div>
        <div style={VALUE_STYLE} data-testid="measure-area">{formatAreaIn(measure.area, format, precision)}</div>
      </div>
      {measure.size !== null && (
        <div>
          <div style={LABEL_STYLE}><Trans>Size</Trans></div>
          <div style={VALUE_STYLE} data-testid="measure-size" title={sizeTitle}>
            {formatLengthIn(measure.size[0], format, precision)}
            <span style={{ color: 'var(--text-faint, #888)' }}> × </span>
            {formatLengthIn(measure.size[1], format, precision)}
            <span style={{ color: 'var(--text-faint, #888)' }}> × </span>
            {formatLengthIn(measure.size[2], format, precision)}
          </div>
        </div>
      )}
    </>
  )
}
/* oxlint-enable lingui/no-unlocalized-strings */

// ---------------------------------------------------------------------------
// TagChip — a single removable tag chip
// ---------------------------------------------------------------------------

function TagChip({
  path,
  onRemove,
  removeLabel,
  onSelect,
}: {
  path: string[]
  /** Absent while the tagged thing is locked: the chip shows, no ×. */
  onRemove?: () => void
  removeLabel?: string
  /** Click on the name (not the ×): select this tag in the Tags pane. */
  onSelect?: (path: string[]) => void
}) {
  const { t } = useLingui()
  const display = path.join(' / ')
  return (
    <div
      style={{
        display: 'flex',
        alignItems: 'center',
        gap: '4px',
        background: 'var(--accent-tint-18, #1e3a5e)',
        borderRadius: '3px',
        padding: '2px 6px',
        fontSize: '11px',
        color: 'var(--accent-text-on-tint, #aaccee)',
        fontFamily: 'var(--font-family-ui)',
      }}
    >
      <button
        onClick={() => onSelect?.(path)}
        title={t`Show in Tags pane`}
        data-testid="tag-chip-select"
        style={{
          flex: 1,
          minWidth: 0,
          background: 'none',
          border: 'none',
          padding: 0,
          font: 'inherit',
          color: 'inherit',
          textAlign: 'start',
          cursor: onSelect !== undefined ? 'pointer' : 'default',
          overflow: 'hidden',
          textOverflow: 'ellipsis',
          whiteSpace: 'nowrap',
        }}
      >
        {display}
      </button>
      {onRemove !== undefined && (<button
        onClick={onRemove}
        aria-label={removeLabel ?? t`Remove tag ${display}`}
        title={removeLabel ?? t`Remove tag`}
        style={{
          background: 'none',
          border: 'none',
          color: 'var(--accent-text-on-tint, #7799bb)',
          cursor: 'pointer',
          fontSize: '12px',
          lineHeight: 1,
          padding: '0 1px',
          flexShrink: 0,
        }}
      >
        ×
      </button>)}
    </div>
  )
}

/** A multi-selection's kind/id arrays without its locked items (OW-1): the
 *  tag edit runs on the rest and says so once. Null when all are locked. */
function leaveBehindIds(
  scene: WasmScene,
  multi: { kinds: number[]; ids: bigint[] },
  toast: ((message: string, code?: string) => void) | undefined,
): { kinds: number[]; ids: bigint[] } | null {
  const names = ['object', 'group', 'instance'] as const
  const nodes: NodeRef[] = multi.ids.map((id, i) => ({ kind: names[multi.kinds[i]] ?? 'object', id }))
  const go = leaveBehind(scene, nodes, toast ?? (() => {}))
  if (go === null) return null
  return { kinds: go.map((n) => nodeKindToNumber(n.kind)), ids: go.map((n) => n.id) }
}
