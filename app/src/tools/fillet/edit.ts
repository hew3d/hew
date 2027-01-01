/* oxlint-disable lingui/no-unlocalized-strings -- True Curves strings are not yet wrapped for translation: this file is English-only until they are */
/** Edit stage: resizing, re-faceting, removing and switching an existing blend. */

import { afterLate, whenReady } from './previewer'
import type { Snap } from '../types'
import { sameRay, type Ray } from '../../viewport/math'
import { parseKernelErrorCode, kernelErrorMessage } from '../../kernelErrors'
import { draggedLength } from '../displayedValue'
import { formatLength, formatLengthLimit } from '../../settings/units'
import { applyAffine3x4Linear, normalizeV3 } from '../../viewport/geoHelpers'
import { arcSegments } from '../arcMath'
import { getFilletSettings, setFilletProfile, toggledProfile } from '../filletSettings'
import { noteTypedAttempt, typedEntryBlocked, typedReadout } from '../typedEntry'
import { MIN_FILLET_SIZE, clampBlendSegments, limitedSentence, type V3 } from '../filletMath'
import { lineParamNearRay } from '../filletGrips'
import { blendHoverAt, kernelLength, throughInstance, toWorldPoint, type Frame, type Hover } from '../filletPick'
import type { Pick, EditStage, Sized } from './types'
import { FACE_MASK_MAX_TRIANGLES, SLOW_PREVIEW_MS, SLOW_PREVIEW_HINT } from './constants'
import { offsetBy, formatBuiltSize } from './helpers'
import { editProfileJson, editSize, sizeToTry, fittedNote, type Fit } from './spec'
import type { FilletContext } from './context'
import { effectsOf } from './effectsText'

/** Nothing typed, and the handle never moved or came back to where it was. */
function isUnchanged(s: EditStage): boolean {
  if (s.typed !== '') return false
  const size = editSize(s)
  return size === null || Math.abs(size - s.size0) < 1e-9
}

/** Sizes this close (a micrometer) are one size. */
const SAME_SIZE_M = 1e-6

/** What an edited blend's size is called: the same names the armed pick uses
 *  for its kind, taken from the blend itself, not from the sticky profile. */
export function editSizeLabel(s: EditStage): string {
  if (s.kindOfBlend === 'chamfer') return 'Distance'
  if (s.kindOfBlend === 'profile') return 'Width'
  return 'Radius'
}

/** The size a resize made, in the shape the status note names it. */
function sizedOfEdit(s: EditStage, size: number): Sized {
  if (s.kindOfBlend === 'chamfer') return { kind: 'chamfer', a: size, b: size, asymmetric: false }
  if (s.kindOfBlend === 'profile') return { kind: 'shape', width: size }
  return { kind: 'round', radius: size }
}

/** What an edit's size limit depends on besides the size. */
function editLimitKey(): string {
  const { profile, segmentsOverride } = getFilletSettings()
  return [profile.kind, profile.kind === 'shape' ? profile.id : '', segmentsOverride ?? ''].join('|')
}

export class EditStageOps {
  constructor(private readonly c: FilletContext) {}

  enterEdit(h: Extract<Hover, { kind: 'blend' }>, ray: Ray, held = false): void {
    // The click is where the blend is checked (this blend alone): a hover
    // never asks, as the check restores the blend.
    let row: { id: number; kind: string; size: number | null; intact: boolean } | null
    try {
      row = JSON.parse(this.c.wasmScene.blend_feature_json(h.object, h.blendId))
    } catch {
      return
    }
    if (row === null) return
    this.c.noteBlendIntact(h.object, h.blendId, row.intact)
    if (!row.intact) {
      this.c.hooks.onToast(kernelErrorMessage('BlendModified', ''))
      return
    }
    const n = this.c.wasmScene.face_normal(h.object, h.face)
    const world = toWorldPoint(h.frame, h.point)
    const normal: V3 = h.frame.pose === null ? [n[0], n[1], n[2]] : applyAffine3x4Linear(h.frame.pose, [n[0], n[1], n[2]])
    const axis = normalizeV3(normal) ?? [0, 0, 1]
    this.c.hover = { kind: 'none' }
    this.c.stage = {
      kind: 'edit',
      object: h.object,
      frame: h.frame,
      blendId: h.blendId,
      kindOfBlend: row.kind,
      size0: (row.size ?? 0.01) * h.frame.scale,
      hasSize: row.size !== null,
      typed: '',
      amount: null,
      anchorPoint: world,
      anchorNormal: normal,
      anchorRay: ray,
      armedScreen: this.c.screen,
      limit: null,
      handle: { base: world, axis },
      grab: held,
      pressEnter: held,
      grabScreen: held ? this.c.screen : null,
      grabRay: held ? ray : null,
    }
    this.c.preview.clearHighlight()
    this.c.measure(formatLength((row.size ?? 0) * h.frame.scale))
    this.drawEditPreview()
    this.refreshEditMarkers()
  }

  drawEditPreview(): void {
    const s = this.c.stage
    if (s.kind !== 'edit') return
    const round = this.c.preview.startRound()
    this.c.preview.clearPatch()
    const size = editSize(s)
    if (size === null) {
      this.c.preview.clearPreviewDrawing()
      this.refreshEditMarkers()
      return
    }
    const blocked = this.c.placementBlock([s])
    if (blocked !== null) {
      this.c.preview.clearPreviewDrawing()
      this.refreshEditMarkers()
      this.c.showBlocked(s.typed === '' ? formatLength(size) : typedReadout(s.typed), typedEntryBlocked(s.typed, 'filletRound') ?? blocked)
      return
    }
    const k = 1 / s.frame.scale
    const key = editLimitKey()
    const limit = s.limit !== null && s.limit.key === key ? s.limit : null
    const atLimit = limit !== null && size * k > limit.max
    const json = editProfileJson(s, atLimit ? limit.max / k : size, k, size)
    if (json === null) {
      this.c.preview.clearPreviewDrawing()
      this.c.statusLine = 'Pick the profile under More shapes first.'
      this.refreshEditMarkers()
      return
    }
    this.c.statusLine = null
    this.c.measure(s.typed === '' ? formatLength(size) : typedReadout(s.typed), typedEntryBlocked(s.typed, 'filletRound'))
    this.refreshEditMarkers()
    if (this.c.slowObjects.has(s.object)) {
      this.c.preview.releaseMask(s.object)
      this.c.statusLine = SLOW_PREVIEW_HINT
      return
    }
    const drawn = whenReady(
      this.c.previewer.request({ kind: 'edit', object: s.object, blendId: s.blendId, spec: json }),
      () => this.c.epoch === round,
      (r) => {
        if (r.kind === 'refused') {
          if (limit !== null && atLimit) {
            s.limit = null
            this.drawEditPreview()
            return
          }
          this.c.preview.clearPreviewDrawing()
          this.c.statusLine = this.c.preview.refusalText(r.message, s.frame.scale)
          return
        }
        if (!r.clamped && r.elapsedMs >= SLOW_PREVIEW_MS) this.c.slowObjects.add(s.object)
        const clamped = atLimit || r.clamped
        if (limit !== null && atLimit) {
          this.c.statusLine = limitedSentence(editSizeLabel(s), limit.max * s.frame.scale, limit.limitedBy, formatLengthLimit)
        } else if (clamped) {
          s.limit = { key, max: r.maxSize, limitedBy: r.limitedBy }
          this.c.statusLine = limitedSentence(editSizeLabel(s), r.maxSize * s.frame.scale, r.limitedBy, formatLengthLimit)
        }
        // The readout shows the size that will be made, as the armed one does.
        const held = limit !== null && atLimit ? limit.max : r.maxSize
        if (clamped && s.typed === '') this.c.measure(formatLengthLimit(held * s.frame.scale))
        this.c.preview.drawResult(s.object, s.frame, r, clamped, s.blendId)
      },
    )
    // A late answer repaints outside any event; a direct one rides the event.
    afterLate(drawn, () => this.c.hooks.requestRender())
  }

  enterOnEdit(s: EditStage): void {
    if (s.typed !== '') {
      const t = this.c.size.parseTyped(s.typed, false)
      if (t === null) return
      if (t.kind === 'segments') {
        this.c.size.applySegmentsOverride(t.n)
        s.typed = ''
        this.refacetEdited(s)
        return
      }
      if (t.kind !== 'length') {
        this.c.hooks.onToast('Type one length.')
        return
      }
    }
    // Closing the edit without a change is silent for a click; Enter says so.
    const unchanged = isUnchanged(s)
    this.commitEdit()
    if (unchanged) this.sayUnchanged(s)
  }

  /** The status note for an edit that left the blend as it was; `fit` when a
   *  larger size was asked of a blend already at its limit. */
  sayUnchanged(s: EditStage, fit?: Fit): void {
    const noun = s.kindOfBlend === 'chamfer' || s.kindOfBlend === 'profile' ? s.kindOfBlend : 'fillet'
    const limit = fit === undefined ? '' : ` Fits up to ${formatLengthLimit(fit.max)} here.`
    const size = fit === undefined ? formatBuiltSize(s.size0) : formatLengthLimit(s.size0)
    const already = s.hasSize ? ` The ${noun} is already ${size}.` : ''
    this.c.commit.say(`Nothing changed.${limit}${already}`)
  }

  /** A facet count typed over a blend being edited re-facets it at its
   *  current size (`8s` on a band: eight facets, nothing else changed). The
   *  note stays up through the commit so the status bar says what happened. */
  refacetEdited(s: EditStage): void {
    if (this.c.placementBlock([s]) !== null) {
      this.drawEditPreview()
      return
    }
    const json = editProfileJson(s, s.size0, kernelLength(s.frame))
    if (json === null) {
      this.drawEditPreview()
      return
    }
    let effects = effectsOf(undefined, undefined, undefined, null)
    try {
      const through = throughInstance(s.frame)
      const report =
        through === null
          ? this.c.wasmScene.resize_blend(s.object, s.blendId, json)
          : this.c.wasmScene.resize_blend_in_component(through, s.object, s.blendId, json)
      effects = effectsOf(report.removed_blends(), report.converted_blends(), report.extended_blends(), s.blendId)
      report.free()
    } catch (err) {
      this.c.hooks.onToast(this.c.preview.refusalText(err, s.frame.scale), parseKernelErrorCode(err) ?? undefined)
      return
    }
    const { note, noteRay } = this.c
    const object = s.object
    this.c.commit.clearAfterCommit()
    this.c.hooks.onCommit([object])
    this.c.note = note
    this.c.noteRay = noteRay
    this.c.commit.tellEffects(effects)
  }

  commitEdit(): void {
    const s = this.c.stage
    if (s.kind !== 'edit') return
    // The click would use the typed size: an unreadable one stays, red.
    if (s.typed !== '') {
      noteTypedAttempt()
      if (typedEntryBlocked(s.typed, 'filletRound') !== undefined) {
        this.c.measureTyped(s.typed, 'filletRound')
        return
      }
    }
    this.c.finishedAt = this.c.screen
    const asked = editSize(s)
    if (asked === null || isUnchanged(s)) {
      // Nothing changed: the edit closes and the blend stays as it was.
      this.c.commit.clearAfterCommit()
      return
    }
    if (this.c.placementBlock([s]) !== null) {
      this.drawEditPreview()
      return
    }
    if (!(asked > MIN_FILLET_SIZE)) {
      this.c.hooks.onToast('Type a size larger than zero.')
      return
    }
    // A dragged size past the limit the preview showed resizes to that limit,
    // with the asked size's facet count.
    const shown = s.typed === '' && s.limit !== null && s.limit.key === editLimitKey() ? s.limit : null
    let size = asked
    let fit: Fit | null = null
    if (shown !== null && asked / s.frame.scale > shown.max) {
      fit = { max: shown.max * s.frame.scale, limitedBy: shown.limitedBy }
      // Already as large as it goes: there is nothing to resize.
      if (Math.abs(fit.max - s.size0) <= SAME_SIZE_M) {
        this.c.commit.clearAfterCommit()
        this.sayUnchanged(s, fit)
        return
      }
      size = fit.max
    }
    let effects = effectsOf(undefined, undefined, undefined, null)
    // The second try is for a limit that is off in its last bits.
    for (let tries = 2; ; tries--) {
      // The resize takes world lengths through an instance.
      const json = editProfileJson(s, size, kernelLength(s.frame), asked)
      if (json === null) {
        this.c.hooks.onToast('Pick the profile under More shapes first.')
        return
      }
      try {
        const through = throughInstance(s.frame)
        const report =
          through === null
            ? this.c.wasmScene.resize_blend(s.object, s.blendId, json)
            : this.c.wasmScene.resize_blend_in_component(through, s.object, s.blendId, json)
        effects = effectsOf(report.removed_blends(), report.converted_blends(), report.extended_blends(), s.blendId)
        report.free()
        break
      } catch (err) {
        const found =
          tries > 0
            ? this.c.commit.fitAfter(err, s.frame.scale, () => ({
                kind: 'edit',
                object: s.object,
                blendId: s.blendId,
                // The preview is of the definition object, in its units.
                spec: editProfileJson(s, size, 1 / s.frame.scale, asked) ?? json,
              }))
            : null
        const next = found === null ? null : sizeToTry(size, found.max)
        if (found === null || next === null) {
          this.c.hooks.onToast(this.c.preview.refusalText(err, s.frame.scale), parseKernelErrorCode(err) ?? undefined)
          return
        }
        // Already as large as it goes: there is nothing to resize.
        if (Math.abs(found.max - s.size0) <= SAME_SIZE_M) {
          this.c.commit.clearAfterCommit()
          this.sayUnchanged(s, found)
          return
        }
        fit = found
        size = next
      }
    }
    const object = s.object
    this.c.commit.clearAfterCommit()
    this.c.hooks.onCommit([object])
    if (fit !== null) this.c.commit.say(fittedNote(fit, sizedOfEdit(s, size)))
    this.c.commit.tellEffects(effects)
  }

  removeEdited(): void {
    const s = this.c.stage
    if (s.kind !== 'edit') return
    this.removeBlend(s.object, s.frame, s.blendId)
  }

  removeHovered(h: Extract<Hover, { kind: 'blend' }>): void {
    this.removeBlend(h.object, h.frame, h.blendId)
  }

  removeBlend(object: bigint, frame: Frame, blendId: number): void {
    const blocked = this.c.placementBlock([{ object, frame }])
    if (blocked !== null) {
      this.c.showBlocked('', blocked)
      return
    }
    let effects = effectsOf(undefined, undefined, undefined, null)
    try {
      const through = throughInstance(frame)
      const done =
        through === null
          ? this.c.wasmScene.remove_blend(object, blendId)
          : this.c.wasmScene.remove_blend_in_component(through, object, blendId)
      effects = effectsOf(done.removed_blends(), done.converted_blends(), done.extended_blends(), blendId)
      done.free()
    } catch (err) {
      const code = parseKernelErrorCode(err)
      // The kernel's own check refused it: the hover says so from now on.
      if (code === 'BlendModified') this.c.noteBlendIntact(object, blendId, false)
      this.c.hooks.onToast(this.c.preview.refusalText(err), code ?? undefined)
      return
    }
    this.c.commit.clearAfterCommit()
    this.c.hooks.onCommit([object])
    this.c.commit.tellEffects(effects)
  }

  toggleKind(): void {
    const s = this.c.stage
    if (s.kind === 'edit') {
      this.switchEditedKind(s)
      return
    }
    const next = toggledProfile(s.kind === 'armed' ? s.profile : getFilletSettings().profile)
    setFilletProfile(next)
    if (s.kind === 'armed') {
      s.profile = next
      this.c.preview.drawArmedPreview(true)
      this.c.hooks.requestRender()
    }
  }

  /** After a kind switch the pointer is still over the band: the edit
   *  re-opens on the result (one frame later, after the scene refresh). */
  reenterEditAt(point: V3, normal: V3): void {
    // A ray from just outside the band, down its normal: the rebuilt band
    // is under it whether or not the pointer still is (it may sit on the
    // handle, a size away).
    const ray: Ray = {
      origin: [point[0] + normal[0] * 0.05, point[1] + normal[1] * 0.05, point[2] + normal[2] * 0.05],
      direction: [-normal[0], -normal[1], -normal[2]],
    }
    this.c.schedule(() => {
      // Cancelled before the frame (a tool switch, Esc): nothing to re-open.
      if (this.c.stage.kind !== 'idle' || this.c.root.parent !== this.c.previewGroup) return
      const h = blendHoverAt(this.c.wasmScene, ray)
      if (h === null) return
      this.enterEdit(h, ray, false)
      this.c.hooks.requestRender()
    })
  }

  /** Alt on a blend being edited: resize to the other kind at the same size. */
  switchEditedKind(s: EditStage): void {
    const size = editSize(s) ?? s.size0
    const blocked = this.c.placementBlock([s])
    if (blocked !== null) {
      this.c.showBlocked(formatLength(size), blocked)
      return
    }
    const toChamfer = s.kindOfBlend !== 'chamfer'
    let effects = effectsOf(undefined, undefined, undefined, null)
    // World meters, as the resize takes them through an instance too; a
    // nested object takes its own.
    const length = size * kernelLength(s.frame)
    const json = toChamfer
      ? JSON.stringify({ kind: 'chamfer', setback_a: length, setback_b: length })
      : JSON.stringify({
          kind: 'round',
          radius: length,
          segments: clampBlendSegments(arcSegments(size, Math.PI / 2)),
        })
    try {
      const through = throughInstance(s.frame)
      const report =
        through === null
          ? this.c.wasmScene.resize_blend(s.object, s.blendId, json)
          : this.c.wasmScene.resize_blend_in_component(through, s.object, s.blendId, json)
      effects = effectsOf(report.removed_blends(), report.converted_blends(), report.extended_blends(), s.blendId)
      report.free()
    } catch (err) {
      this.c.hooks.onToast(this.c.preview.refusalText(err, s.frame.scale), parseKernelErrorCode(err) ?? undefined)
      return
    }
    const object = s.object
    const { anchorPoint, anchorNormal } = s
    this.c.commit.clearAfterCommit()
    this.c.hooks.onCommit([object])
    this.c.commit.tellEffects(effects)
    this.reenterEditAt(anchorPoint, anchorNormal)
  }

  pointerDownEdit(s: EditStage, snap: Snap | null, ray: Ray): void {
    if (s.grab) {
      this.releaseEditHandle(s, ray)
      return
    }
    if (this.editHandleUnder(s, ray)) {
      s.grab = true
      s.pressEnter = false
      s.grabScreen = this.c.screen
      s.grabRay = ray
      return
    }
    // Elsewhere finishes the edit; an edge, or a band on another object,
    // gets the click.
    const object = s.object
    this.commitEdit()
    if (this.c.stage.kind === 'idle' && this.c.pick.clickWantsNext(ray, new Set([object]))) this.c.dispatchKeepingNote(snap, ray)
  }

  editHandleUnder(s: EditStage, ray: Ray): boolean {
    const m = this.c.gripsView.pick(ray.origin, ray.direction)
    void s
    return m !== null && m.id.kind === 'radius'
  }

  releaseEditHandle(s: EditStage, ray: Ray): void {
    const moved = s.grabScreen === null ? !sameRay(s.grabRay, ray) : this.c.movedEnough(s.grabScreen)
    const pressEnter = s.pressEnter
    s.pressEnter = false
    s.grab = false
    if (moved) {
      this.c.pendingMove = null
      if (s.typed === '') this.editSizeFromHandle(s, ray)
      this.drawEditPreview()
      this.refreshEditMarkers()
      return
    }
    if (!pressEnter) this.commitEdit()
  }

  editSizeFromHandle(s: EditStage, ray: Ray): void {
    const along = lineParamNearRay(s.handle.base, s.handle.axis, ray.origin, ray.direction)
    if (along === null) return
    const size = draggedLength(Math.max(MIN_FILLET_SIZE, along))
    // Back where the box reads as it did at the start: the blend's own size,
    // which the display may not show exactly.
    s.amount = size === draggedLength(s.size0) ? s.size0 : size
  }

  /** The edit stage's gizmo: the handle at the band, at the current size. */
  refreshEditMarkers(): void {
    const s = this.c.stage
    if (s.kind !== 'edit') {
      this.c.gripsView.clear()
      this.c.labels.clear()
      return
    }
    const size = editSize(s) ?? s.size0
    const pos = offsetBy(s.handle.base, s.handle.axis, size)
    this.c.gripsView.setMarkers([{ id: { kind: 'radius' }, pos, from: s.handle.base, active: true }])
    this.c.labels.set([
      { key: 'radius', pos, dir: s.handle.axis, text: s.typed === '' ? formatLength(size) : typedReadout(s.typed), active: true },
    ])
  }
}
