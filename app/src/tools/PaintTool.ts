/**
 * PaintTool — hover-highlight the picked face, click to paint it with the
 * current material. Also the eyedropper (Alt-sample) and Shift/Ctrl+Shift
 * "replace everywhere" gestures (paint-tool design §1–2).
 *
 * Gesture (single-click mode):
 *   1. Hover: pick_face() → highlight the face under the cursor
 *   2. Click: call scene.paint_logical_face(object, face, currentMaterialId),
 *      which paints the whole logical face (a whole fillet, a whole cylinder
 *      wall) as one undo step
 *   3. Esc: cancel hover state
 *
 * Modifiers, read at pointerdown (the Viewport idiom Ctrl/Cmd already uses
 * for the whole-object fill below):
 *   - Alt held: eyedropper. Samples the clicked face's EFFECTIVE material
 *     (its own, else the object's base, else the Default swatch) and makes
 *     it current — the palette selection follows via `onSample`.
 *   - Shift: replace every face/object-default in the DOCUMENT whose
 *     material equals the clicked face's effective material with the
 *     current material (`scene.replace_material`, one atomic undo step).
 *   - Ctrl/Cmd+Shift: same replace, confined to the clicked object.
 *   - Ctrl/Cmd alone (no Shift): fills the whole object's base material
 *     (`set_object_material`), clearing faces painted one by one first so
 *     the whole solid shows the new material.
 *   - A plain click on something selected paints the whole selection the
 *     same way (every selected solid, one undo step); a click off the
 *     selection paints one face. A click reached through a component
 *     placement paints the placement instead (below).
 *
 * The current material is set via `setCurrentMaterial(id)` from the
 * MaterialPalette panel. Sentinel `BigInt(0xFFFFFFFFFFFFFFFF)` = default/unpaint.
 *
 * Face picking reuses the existing pick_face() path (same as PushPullTool).
 *
 * Component placements (docs/agents/PLUGINS.md "Materials"): at the top of
 * the editing context, a click on geometry reached through an instance
 * paints THAT PLACEMENT (`set_instance_material`) — its unpainted faces
 * show the color, painted faces and painted bases keep theirs. Plain click
 * and ⌘/Ctrl-click do the same (an instance has one knob). Inside the
 * instance's own editing context the faces are the definition's, painted
 * one by one as above. Alt on a placement samples the material the clicked
 * member inherits (the nearest painted placement on its path, the same
 * nearest-wins rule the renderer draws with) when there is one, else the
 * face's own or base material. Shift replace sweeps placement materials
 * across the document; Ctrl/Cmd+Shift repaints the clicked placement when
 * the clicked face takes its color from it.
 */

import { t } from '@lingui/core/macro'
import type { Tool, Snap } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import type { NodeRef } from '../panels/treeModel'
import { inHistoryBracket } from './transformSelection'
import { isLinkedSet, isWrapperPlacement } from '../linkedCopies'
import { lockHintForPick, type LockHint } from '../lock/lockModel'
import { leaveBehind } from '../lock/lockGate'
import { canPaintAlone, paintLook, paintedCopies, type LinkedPaint } from '../linkedNoticeReach'
import { linkedCopyNoticeAvailable } from '../settings/linkedCopyNotices'

export type OnPaintCommit = (objectId: bigint) => void
export type OnToast = (message: string, code?: string) => void

/** Fired when Alt-click samples a face's effective material; the caller
 *  makes it current AND follows the palette selection (same effect as
 *  picking the swatch directly, minus the tool re-activation — Paint is
 *  already active). */
export type OnSampleMaterial = (id: bigint) => void

/** Fired after a committed `replace_material` — the caller re-tessellates.
 *  `scope` distinguishes a targeted single-object refresh from a
 *  document-wide one (an unknown, possibly large set of touched objects);
 *  `objectId` is the clicked object (meaningless, and ignored, for
 *  `'document'`). */
export type OnReplaceCommit = (scope: 'document' | 'object', objectId: bigint) => void

/** Fired after a placement is painted with the world instances whose
 *  drawing changed (the painted one, or every world placement drawing a
 *  nested one) — the caller refreshes them. `componentIds` names a linked
 *  set's definition when a linked copy was painted: the kernel may have
 *  moved the shared solid's base onto the copies first, so the set's
 *  member geometry is stale too. */
export type OnInstancePaintCommit = (instanceIds: bigint[], componentIds: bigint[]) => void

/** Fired when the hovered placement changes (`null`: no placement under the
 *  pointer, or the tool went idle) — the caller outlines it. */
export type OnHoverInstance = (instanceId: bigint | null) => void

/** The first instance paint of a session explains itself once (a
 *  component placement and a linked copy each have their own wording). */
let instancePaintExplained = false
let linkedPaintExplained = false

/** Test hook: forget that the explanations were shown. */
export function resetInstancePaintExplained(): void {
  instancePaintExplained = false
  linkedPaintExplained = false
}

/** What a click on the selection fills: every solid to paint (a component's
 *  definition members and a group's solids included) and an optional note for
 *  the user (a component paint changes every copy). */
export interface PaintFillPlan {
  objects: bigint[]
  /** Component placements to paint (`set_instance_material`: each keeps its
   *  own look, copies are untouched). Omitted, none. */
  instances?: bigint[]
  message: string | null
}

/** Asked at each plain click with the picked solid (and the instance it was
 *  seen through); `null` when the click is off the selection. */
export type SelectionFillResolver = (object: bigint, instance: bigint | undefined) => PaintFillPlan | null

/** Fired after a whole-selection fill — the caller re-tessellates all of them. */
export type OnFillCommit = (objectIds: bigint[]) => void

/** `u64::MAX` as a BigInt — sentinel for "default / unpaint". */
export const MATERIAL_SENTINEL: bigint = BigInt('18446744073709551615')

/** The material `member` inherits as drawn by `instance`: the nearest
 *  painted placement on its path (`instance_expanded_inherited`, parallel
 *  to `instance_expanded_members`; a member placed more than once reads
 *  its first placement, as a pick names the member, not the placement),
 *  or the sentinel. A face shows it only when it has no paint of its own
 *  and its Object no base. */
export function inheritedMaterialAt(
  scene: Pick<WasmScene, 'instance_expanded_members' | 'instance_expanded_inherited'>,
  instance: bigint,
  member: bigint,
): bigint {
  const members = scene.instance_expanded_members(instance)
  const inherited = scene.instance_expanded_inherited(instance)
  for (let i = 0; i < members.length; i++) {
    if (members[i] === member) return inherited[i] ?? MATERIAL_SENTINEL
  }
  return MATERIAL_SENTINEL
}

export class PaintTool implements Tool {
  readonly name = 'Paint'

  /** Live status-bar guidance (see Tool.statusHint). `wholeObject`/
   *  `replaceScope` are set-then-consumed within one click, so the hint
   *  documents those modifiers as a static reminder rather than branching on
   *  a state a poll can never observe live; `eyedropper` DOES reflect the
   *  live Alt-held state (Viewport keeps it updated continuously, since the
   *  cursor swap needs the same live signal), so this hint IS state-aware
   *  for that one modifier. */
  statusHint(): string {
    if (this.eyedropper) {
      return t`Alt-click a face to sample its material.`
    }
    return t`Click a face to paint it with the current material. Click something selected to paint all of it. Shift-click replaces it everywhere, Ctrl/Cmd+Shift-click replaces within the object, Ctrl/Cmd-click fills the whole object, Alt = eyedropper.`
  }

  private wasmScene: WasmScene
  private onCommit: OnPaintCommit
  private onToast: OnToast
  private onSample: OnSampleMaterial
  private onReplace: OnReplaceCommit
  private onFill: OnFillCommit
  private selectionFill: SelectionFillResolver | null = null
  private currentMaterialId: bigint = MATERIAL_SENTINEL
  /** When true, the next click fills the whole object (base material). */
  private wholeObject = false
  /** Live Alt-held state (Viewport keeps this updated continuously via
   *  keydown/keyup, not just at pointerdown, since the cursor swap needs it
   *  between clicks too — see the class doc). */
  private eyedropper = false
  /** Set fresh at each pointerdown (Shift → 'document', Ctrl/Cmd+Shift →
   *  'object', neither → null); consumed by that same click. */
  private replaceScope: 'document' | 'object' | null = null

  /** The face currently hovered over (for highlight), or null. */
  hoveredObject: bigint | null = null
  hoveredFace: bigint | null = null
  /** The placement a click would paint (an instance pick at the top of the
   *  editing context), or null. */
  hoveredInstance: bigint | null = null

  /** The snap last seen on hover (for cue rendering). */
  lastSnap: Snap | null = null

  private getSessionStack: () => NodeRef[]
  private onInstanceCommit: OnInstancePaintCommit
  private onHoverInstance: OnHoverInstance

  constructor(
    wasmScene: WasmScene,
    onCommit: OnPaintCommit,
    onToast: OnToast,
    onSample: OnSampleMaterial,
    onReplace: OnReplaceCommit,
    getSessionStack: () => NodeRef[] = () => [],
    onInstanceCommit: OnInstancePaintCommit = () => {},
    onHoverInstance: OnHoverInstance = () => {},
    onFill: OnFillCommit = (ids) => { for (const id of ids) onCommit(id) },
  ) {
    this.onFill = onFill
    this.wasmScene = wasmScene
    this.onCommit = onCommit
    this.onToast = onToast
    this.onSample = onSample
    this.onReplace = onReplace
    this.getSessionStack = getSessionStack
    this.onInstanceCommit = onInstanceCommit
    this.onHoverInstance = onHoverInstance
  }

  private onLinkedPaint: ((paint: LinkedPaint) => void) | null = null

  /** Hear of each paint that changed what linked copies show. */
  setOnLinkedPaint(cb: (paint: LinkedPaint) => void): void {
    this.onLinkedPaint = cb
  }

  /** Call before a write to `objects` and `instances`; run what it returns
   *  once the write has landed. A paint that changes nothing on screen, or
   *  reaches one thing only, reports nothing. */
  private _watchLinked(
    objects: readonly bigint[],
    instances: readonly bigint[] = [],
    alone: LinkedPaint['alone'] = null,
  ): () => void {
    // With no notice to follow, the meshes are not read at all.
    const listening = this.onLinkedPaint !== null && linkedCopyNoticeAvailable('paint')
    const copies = listening ? paintedCopies(this.wasmScene, objects, instances) : 0
    if (copies < 2) return () => {}
    const before = paintLook(this.wasmScene, objects, instances)
    return () => {
      if (paintLook(this.wasmScene, objects, instances) !== before) this.onLinkedPaint?.({ copies, alone })
    }
  }

  /** The placement a pick paints, or undefined: the pick's instance, unless
   *  it is the frame being edited (or one enclosing it) — inside its own
   *  editing context a placement's faces are painted one by one. */
  private _paintableInstance(pick: { instance(): bigint | undefined }): bigint | undefined {
    const instance = pick.instance()
    if (instance === undefined) return undefined
    const inFrame = this.getSessionStack().some((f) => f.kind === 'instance' && f.id === instance)
    return inFrame ? undefined : instance
  }

  /** See `inheritedMaterialAt`. */
  private _inheritedAt(instance: bigint, member: bigint): bigint {
    return inheritedMaterialAt(this.wasmScene, instance, member)
  }

  private _setHoveredInstance(id: bigint | null): void {
    if (id === this.hoveredInstance) return
    this.hoveredInstance = id
    this.onHoverInstance(id)
  }

  /** Let a plain click on the selection paint all of it (see `PaintFillPlan`). */
  setSelectionFill(resolver: SelectionFillResolver | null): void {
    this.selectionFill = resolver
  }

  /** Set the active material id. `MATERIAL_SENTINEL` = unpaint. */
  setCurrentMaterial(id: bigint): void {
    this.currentMaterialId = id
  }

  getCurrentMaterial(): bigint {
    return this.currentMaterialId
  }

  /**
   * When `b` is true the next click sets the **object base material** via
   * `set_object_material` instead of painting a single face. Auto-resets to
   * false after one click.
   */
  setWholeObject(b: boolean): void {
    this.wholeObject = b
  }

  /** Live Alt-held state — switches the cursor to the eyedropper and, at the
   *  next click, samples instead of paints. Unlike `wholeObject`, this is
   *  NOT one-shot: Viewport keeps it in sync with the real key state via
   *  keydown/keyup for as long as Paint stays active, so the cursor can
   *  react between clicks too. */
  setEyedropper(b: boolean): void {
    this.eyedropper = b
  }

  getEyedropper(): boolean {
    return this.eyedropper
  }

  /** Set the next click's replace scope (`null` = plain paint/whole-object,
   *  per `wholeObject`). Auto-resets after that click, same posture as
   *  `wholeObject`. */
  setReplaceScope(scope: 'document' | 'object' | null): void {
    this.replaceScope = scope
  }

  /** The hovered thing's lock hint while idle (Tool.hoverHint): a locked
   *  thing cannot be painted, and the line beside the cursor says so. */
  private _hoverLock: LockHint | null = null
  /** The ray of the last hover, to look again after an undo or redo. */
  private _hoverRay: Ray | null = null

  hoverHint(): string | null {
    return this.eyedropper ? null : (this._hoverLock?.message ?? null)
  }

  onPointerLeave(): void {
    this._hoverLock = null
    this._hoverRay = null
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this.lastSnap = snap
    this._hoverRay = ray

    // Ray-cast for the nearest face to drive the hover highlight.
    const pick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )

    if (pick !== undefined) {
      try {
        this.hoveredObject = pick.object()
        this.hoveredFace = pick.face()
        this._hoverLock = lockHintForPick(this.wasmScene, this.hoveredObject, pick.instance())
        this._setHoveredInstance(this._paintableInstance(pick) ?? null)
      } finally {
        pick.free()
      }
    } else {
      this._hoverLock = null
      this.hoveredObject = null
      this.hoveredFace = null
      this._setHoveredInstance(null)
    }
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // Re-pick at click position (move may have been slightly different).
    const pick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )

    if (pick === undefined) return

    const wholeObject = this.wholeObject
    this.wholeObject = false
    const replaceScope = this.replaceScope
    this.replaceScope = null

    try {
      const objectHandle = pick.object()
      const faceHandle = pick.face()
      const instance = this._paintableInstance(pick)
      // A locked thing is not painted: the click says so and offers Unlock.
      // Sampling (Alt) only reads, so it stays allowed.
      if (!this.eyedropper) {
        const locked = lockHintForPick(this.wasmScene, objectHandle, pick.instance())
        if (locked !== null) {
          this.onToast(locked.message, locked.code)
          return
        }
      }
      // A plain click on a selected thing (a placement included) paints the
      // whole selection; ⌘/Ctrl-click stays single-target.
      const plan = wholeObject || this.eyedropper || replaceScope !== null ? null : (this.selectionFill?.(objectHandle, pick.instance()) ?? null)
      const selectionPlan =
        plan !== null && (plan.objects.length > 0 || (plan.instances?.length ?? 0) > 0) ? plan : null
      // Alt (eyedropper) takes priority over every other modifier — SketchUp
      // parity, and it keeps the gesture unambiguous (Alt+Shift held together
      // samples, it never also replaces).
      if (this.eyedropper) {
        const inherited =
          pick.instance() !== undefined ? this._inheritedAt(pick.instance() as bigint, objectHandle) : MATERIAL_SENTINEL
        if (inherited !== MATERIAL_SENTINEL) {
          this.currentMaterialId = inherited
          this.onSample(inherited)
        } else {
          this._sample(objectHandle, faceHandle)
        }
      } else if (replaceScope !== null) {
        this._commitReplace(objectHandle, faceHandle, replaceScope, pick.instance(), instance)
      } else if (selectionPlan !== null) {
        this._fill(selectionPlan.objects, selectionPlan.message, selectionPlan.instances ?? [], {
          object: objectHandle,
          face: faceHandle,
        })
      } else if (instance !== undefined) {
        // ⌘/Ctrl-click, or a plain click off the selection: just this
        // placement (it has one knob).
        this._commitInstance(instance)
      } else if (wholeObject) {
        this._fill([objectHandle], null, [], { object: objectHandle, face: faceHandle })
      } else {
        this._commit(objectHandle, faceHandle)
      }
    } finally {
      pick.free()
    }
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
    }
  }

  cancel(): void {
    this.hoveredObject = null
    this.hoveredFace = null
    this.lastSnap = null
    this._hoverLock = null
    this._hoverRay = null
    this._setHoveredInstance(null)
  }

  /** An undo or redo can lock, unlock or remove what is under the pointer. */
  onHistoryChanged(): void {
    if (this._hoverRay !== null) this.onPointerMove(this.lastSnap, this._hoverRay)
  }

  /** Paint one placement (its own material), explaining the first time per
   *  session that its faces are the component's to paint inside it. A
   *  linked copy shows the new color even when the set's shared solid had
   *  a base: the kernel moves that base onto the other copies first, in
   *  the same undo step. */
  private _commitInstance(instance: bigint): void {
    try {
      // A linked wrapper's set is refreshed whatever its size; the "linked
      // copy" explanation is for a set of two or more only. A wrapper left
      // with one copy reads as a plain Object: it says nothing.
      const wrapper = isWrapperPlacement(this.wasmScene, instance)
      const linked = isLinkedSet(this.wasmScene, instance)
      // Reaches other copies only when the placement is inside one that is open.
      const landed = this._watchLinked([], [instance])
      const touched = this.wasmScene.set_instance_material(instance, this.currentMaterialId)
      const def = wrapper ? this.wasmScene.instance_def(instance) : undefined
      this.onInstanceCommit(touched.length > 0 ? [...touched] : [instance], def !== undefined ? [def] : [])
      landed()
      if (wrapper && !linked) {
        // Nothing to explain.
      } else if (linked) {
        if (!linkedPaintExplained) {
          linkedPaintExplained = true
          this.onToast(
            t`Painting a linked copy colors just that copy. Edit the copy to paint faces on every copy.`,
          )
        }
      } else if (!instancePaintExplained) {
        instancePaintExplained = true
        this.onToast(
          t`Painting a component colors this placement. Edit the component to paint its faces.`,
        )
      }
    } catch (err) {
      this._handleError(err)
    }
  }

  private _commit(objectHandle: bigint, faceHandle: bigint): void {
    try {
      const landed = this._watchLinked([objectHandle])
      this.wasmScene.paint_logical_face(objectHandle, faceHandle, this.currentMaterialId)
      this.onCommit(objectHandle)
      landed()
    } catch (err) {
      this._handleError(err)
    }
  }

  /** Fill whole solids: per-face paint is cleared first (a whole-solid fill
   *  supersedes it), then the base material is set, all in one undo step.
   *  The clears are `replace_material` sweeps over each material the object
   *  carries, so no per-face wasm call is needed. */
  private _fill(
    objects: bigint[],
    message: string | null,
    instances: bigint[] = [],
    known?: { object: bigint; face: bigint },
  ): void {
    // Painting a selection leaves locked items behind (OW-1).
    const asked = objects.length + instances.length
    const go = leaveBehind(
      this.wasmScene,
      [
        ...objects.map((id) => ({ kind: 'object' as const, id })),
        ...instances.map((id) => ({ kind: 'instance' as const, id })),
      ],
      this.onToast,
    )
    if (go === null) return
    objects = go.filter((n) => n.kind === 'object').map((n) => n.id)
    instances = go.filter((n) => n.kind === 'instance').map((n) => n.id)
    if (go.length < asked) message = null
    // A solid already filled with this material is left out: clearing and
    // setting it again would record an undo step for no visible change.
    objects = objects.filter((id) => !this._isFilled(id, known))
    try {
      const touchedInstances: bigint[] = []
      const linkedDefs = new Set<bigint>()
      const landed = this._watchLinked(objects, instances)
      inHistoryBracket(this.wasmScene, t`Paint`, () => {
        for (const instance of instances) {
          const linked = this.wasmScene.is_linked(instance)
          const touched = this.wasmScene.set_instance_material(instance, this.currentMaterialId)
          touchedInstances.push(...(touched.length > 0 ? [...touched] : [instance]))
          const def = linked ? this.wasmScene.instance_def(instance) : undefined
          if (def !== undefined) linkedDefs.add(def)
        }
        for (const object of objects) {
          for (const m of Array.from(this.wasmScene.object_materials(object))) {
            this.wasmScene.replace_material(false, object, m, MATERIAL_SENTINEL)
          }
          this.wasmScene.set_object_material(object, this.currentMaterialId)
        }
      })
      if (touchedInstances.length > 0) this.onInstanceCommit(touchedInstances, [...linkedDefs])
      if (objects.length === 1) this.onCommit(objects[0])
      else if (objects.length > 1) this.onFill(objects)
      landed()
      if (message !== null) this.onToast(message)
    } catch (err) {
      this._handleError(err)
    }
  }

  /** Whether `object`'s base is the current material and it carries no other.
   *  The base is only readable through one of the object's faces: the clicked
   *  one (`known`), else a face beside a sharp edge. With neither (a smooth
   *  solid elsewhere in the selection) the answer is no. */
  private _isFilled(object: bigint, known?: { object: bigint; face: bigint }): boolean {
    const current = this.currentMaterialId
    const carried = Array.from(this.wasmScene.object_materials(object))
    if (current === MATERIAL_SENTINEL ? carried.length !== 0 : carried.length !== 1 || carried[0] !== current) return false
    let face = known?.object === object ? known.face : undefined
    if (face === undefined) {
      const edge = this.wasmScene.object_sharp_edges(object)[0]
      if (edge !== undefined) face = this.wasmScene.edge_faces(object, edge)[0]
    }
    if (face === undefined) return false
    const info = this.wasmScene.face_material(object, face)
    if (info === undefined) return false
    try {
      return info.object_default() === current
    } finally {
      info.free()
    }
  }

  /** Alt-click: sample the clicked face's effective material (its own,
   *  else the object's base, else the Default swatch) and make it current —
   *  the palette selection follows via `onSample`. A stale pick (the object
   *  vanished between the hover-pick and this click) is a silent no-op,
   *  same posture as a pick miss elsewhere in this tool. */
  private _sample(objectHandle: bigint, faceHandle: bigint): void {
    const info = this.wasmScene.face_material(objectHandle, faceHandle)
    if (info === undefined) return
    try {
      const effective = this._effectiveMaterial(info)
      this.currentMaterialId = effective
      this.onSample(effective)
    } finally {
      info.free()
    }
  }

  /** Shift/Ctrl+Shift-click: replace every assignment (in `scope`) equal to
   *  the clicked face's effective material with the current material, in
   *  one atomic kernel op. Through a placement (`instance`), a face with no
   *  paint and no base shows the material its placements give it, so that
   *  is the `from` (a linked copy's color lives on its placement). Within
   *  the object, where that color comes from `placement`'s own material, the
   *  placement is repainted too, in the same undo step. */
  private _commitReplace(
    objectHandle: bigint,
    faceHandle: bigint,
    scope: 'document' | 'object',
    instance: bigint | undefined,
    placement: bigint | undefined,
  ): void {
    const info = this.wasmScene.face_material(objectHandle, faceHandle)
    if (info === undefined) return
    let from: bigint
    try {
      from = this._effectiveMaterial(info)
    } finally {
      info.free()
    }
    let inherited = false
    if (from === MATERIAL_SENTINEL && instance !== undefined) {
      from = this._inheritedAt(instance, objectHandle)
      inherited = from !== MATERIAL_SENTINEL
    }
    const to = this.currentMaterialId
    try {
      // A document-wide replace already sweeps placement materials.
      const restamp =
        scope === 'object' && inherited && from !== to && placement !== undefined &&
        this.wasmScene.instance_material(placement) === from
          ? placement
          : undefined
      const alone = canPaintAlone(this.wasmScene, objectHandle, instance, from)
        ? { instance: instance as bigint, material: to }
        : null
      if (restamp === undefined) {
        // "Everywhere" is what was asked: no notice for a document-wide replace.
        const landed = scope === 'document' ? () => {} : this._watchLinked([objectHandle], [], alone)
        this.wasmScene.replace_material(scope === 'document', objectHandle, from, to)
        this.onReplace(scope, objectHandle)
        landed()
        return
      }
      const def = this.wasmScene.is_linked(restamp) ? this.wasmScene.instance_def(restamp) : undefined
      const landed = this._watchLinked([objectHandle], [restamp], alone)
      const touched = inHistoryBracket(this.wasmScene, t`Paint`, () => {
        this.wasmScene.replace_material(false, objectHandle, from, to)
        return this.wasmScene.set_instance_material(restamp, to)
      })
      this.onReplace(scope, objectHandle)
      this.onInstanceCommit(touched.length > 0 ? [...touched] : [restamp], def !== undefined ? [def] : [])
      landed()
    } catch (err) {
      this._handleError(err)
    }
  }

  /** A face's effective material: its own, else its object's base, else the
   *  Default swatch (both resolve to `MATERIAL_SENTINEL` already — the wasm
   *  boundary uses the identical sentinel convention on both knobs). */
  private _effectiveMaterial(info: { face(): bigint; object_default(): bigint }): bigint {
    const own = info.face()
    return own !== MATERIAL_SENTINEL ? own : info.object_default()
  }

  private _handleError(err: unknown): void {
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    const message = kernelErrorMessage(code ?? 'Unknown', rawMsg)
    this.onToast(message, code ?? undefined)
  }
}
