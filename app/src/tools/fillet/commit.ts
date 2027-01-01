/* oxlint-disable lingui/no-unlocalized-strings -- True Curves strings are not yet wrapped for translation: this file is English-only until they are */
/** Commit stage: committing, retyping and recommitting. */

import { i18n } from '@lingui/core'
import { BUSY_REFUSED } from '../../busyCard'
import { buildTreeIndexMap, nodeKey, nodeRefFromJs, resolveLabel } from '../../panels/treeModel'
import { parseKernelErrorCode } from '../../kernelErrors'
import { formatLengthLimit } from '../../settings/units'
import { inHistoryBracket } from '../transformSelection'
import { runDraft, refreshAfterDraft } from '../draftCommit'
import { editCurveBuffer, isCurveInputKey, type CurveToken } from '../curveInput'
import { getFilletSettings, setFilletThreeWayCorners, type FilletProfile } from '../filletSettings'
import { MIN_FILLET_SIZE, clampCornerSegments, parseRadiusLimit } from '../filletMath'
import { cornerDefaultSegments } from '../filletCorner2d'
import { kernelLength, throughInstance } from '../filletPick'
import { emptyGripState, gripStateIsActive, type GripState } from '../filletGrips'
import type { Amount, CornerArm, ArmTarget, Sized, Resolved, RetypeSpec, GripChain, SolidTarget } from './types'
import { tokenOf } from './helpers'
import { resolve, specJson, cornerClamp, sizedAt, sizeToTry, fittedNote, facetsOf, type Fit } from './spec'
import { sizeWanted } from './chains'
import { gripsAsSet, gripsFor } from './gripChain'
import type { BlendPreviewRequest } from './previewer'
import type { FilletContext } from './context'
import { effectsOf, effectsNoticeText, hasEffects, type BlendEffects } from './effectsText'
import { typeInto, typedReadout } from '../typedEntry'

/** What one target of a commit blends. */
interface Work {
  t: ArmTarget
  /** The target as it blends at the size asked; null for a drawn corner. */
  view: SolidTarget | null
  grips: GripState
  /** The largest size the pick's chains take, world meters (`Plan.cap`). */
  cap: number | null
}

export class CommitStage {
  constructor(private readonly c: FilletContext) {}

  /** What the blends of the commit under way removed or converted. */
  private gathered: { removed: number[]; converted: number[]; extended: number[] } = {
    removed: [],
    converted: [],
    extended: [],
  }

  commitArmed(amount: Amount): void {
    const s = this.c.stage
    if (s.kind !== 'armed') return
    // Blocked: nothing commits, and the preview keeps saying why.
    if (this.c.placementBlock(s.targets) !== null) {
      this.c.preview.drawArmedPreview(true)
      return
    }
    const finishedBefore = this.c.finishedAt
    this.c.finishedAt = this.c.screen
    const set = gripsAsSet(s)
    const commit = () => this.commitTargets(s.targets, s.profile, amount, set.grips, set.chain)
    // An object too slow to preview takes seconds to commit: say so first.
    if (this.c.hooks.busy !== undefined && s.targets.some((t) => t.kind === 'solid' && this.c.slowObjects.has(t.object))) {
      const took = this.c.hooks.busy(s.profile.kind === 'chamfer' ? 'Chamfering…' : 'Rounding…', () => {
        // Should the stage have moved on while the card painted, commit
        // nothing.
        if (this.c.stage === s) commit()
      })
      // Another long change holds the card: nothing ran, the stage stays
      // armed with what was typed, and the toast says so.
      if (took === false) {
        this.c.finishedAt = finishedBefore
        this.c.hooks.onToast(i18n._(BUSY_REFUSED))
      }
      return
    }
    commit()
  }

  commitTargets(targets: ArmTarget[], profile: FilletProfile, amount: Amount, grips?: GripState, gripChain: GripChain | null = null): void {
    // The commit refreshes the document: that is not another write (D36).
    this.c.retype.ownWrite(() => this.commitTargetsOwn(targets, profile, amount, grips, gripChain))
  }

  private commitTargetsOwn(targets: ArmTarget[], profile: FilletProfile, amount: Amount, grips: GripState | undefined, gripChain: GripChain | null): void {
    const resolved = resolve(targets[0], amount, profile)
    if ('error' in resolved) {
      this.c.hooks.onToast(resolved.error)
      return
    }
    if (resolved.headline !== null && !(resolved.headline > MIN_FILLET_SIZE)) {
      this.c.hooks.onToast('Move more before finishing, or type a size.')
      return
    }
    const gripState = grips ?? emptyGripState()
    const depthBefore = this.c.wasmScene.undo_depth()
    // The preview drew its facets at the asked size; a held commit keeps them.
    let facetsFor = resolved.sized
    let handleScale = 1
    if (amount.src === 'handle' && amount.held !== undefined) {
      handleScale = amount.held.handleScale
      const asked = resolve(targets[0], amount.held.asked, profile)
      if (!('error' in asked)) facetsFor = asked.sized
    }
    const made = this.runCommit(targets, profile, resolved, { grips: gripState, chain: gripChain }, facetsFor, handleScale)
    if (made === null) return
    this.c.lastLabel = resolved.label
    // The repeat and the retype keep the size asked for, not the one a limit
    // cut it to: the next edge gets all of it if it fits there. A pointer's
    // size is only what was made. Repeating leaves the remembered size alone.
    const asked = amount.src === 'handle' && amount.held !== undefined ? amount.held.asked : amount
    const repeated = asked.src === 'handle' && asked.repeat !== undefined
    const token = tokenOf(asked.src === 'typed' || repeated ? resolved : made.resolved)
    if (token !== null && !repeated) this.c.lastToken = token
    this.c.lastVaried = gripStateIsActive(gripState)
    this.clearAfterCommit()
    // A drag past the limit was held to it by the preview, so the kernel
    // refused nothing; it says what limited it as a typed size does.
    const heldBy = amount.src === 'handle' ? amount.held?.limitedBy ?? null : null
    if (made.fit === null && heldBy !== null && made.resolved.headline !== null) {
      this.sayFitted({ ...made, fit: { max: made.resolved.headline, limitedBy: heldBy } })
    } else {
      this.sayFitted(made)
    }
    // Entries by undo depth: a bracketed multi-object commit moves the
    // generation by several but the depth by one.
    this.c.retype.arm(
      { targets, profile, token, grips: gripState, gripChain, size: made.resolved.headline },
      Math.max(1, this.c.wasmScene.undo_depth() - depthBefore),
    )
  }

  /** Runs the kernel commit for every target as ONE undo step. A size past
   *  what a target takes is brought down to its limit and tried again, so
   *  several targets end at the tightest one. Returns what was made, or null
   *  for a refusal, which is toasted and changed nothing. */
  runCommit(
    targets: ArmTarget[],
    profile: FilletProfile,
    asked: Resolved,
    set: { grips: GripState; chain: GripChain | null },
    facetsFor: Sized,
    askedHandleScale: number,
  ): { resolved: Resolved; fit: Fit | null } | null {
    let resolved = asked
    let handleScale = askedHandleScale
    let fit: Fit | null = null
    let refusing: Work | null = null
    // What each solid blends at this size, all read before any is changed.
    // The preview chose by the size asked, which a held commit keeps in
    // `facetsFor`.
    const works: Work[] = targets.map((t) => {
      if (t.kind !== 'solid') return { t, view: null, grips: set.grips, cap: null }
      const size = sizeWanted(facetsFor, set.grips, t.frame.scale)
      const plan = this.c.plans.plan(t, facetsFor, profile, size)
      const view = plan.view(size)
      return { t, view, grips: gripsFor(t, view, set.chain, set.grips), cap: plan.cap }
    })
    const step = (): void => {
      this.gathered = { removed: [], converted: [], extended: [] }
      for (const w of works) {
        refusing = w
        this.commitOne(w.view ?? w.t, profile, resolved, w.grips, facetsFor, handleScale)
      }
    }
    // Each target lowers the size once at most, with a second try for a
    // limit that is off in its last bits.
    for (let tries = 2 * targets.length; ; tries--) {
      try {
        if (targets.length > 1) inHistoryBracket(this.c.wasmScene, 'Fillet', step)
        else step()
        break
      } catch (err) {
        const who = refusing as Work | null
        const size = resolved.headline
        if (tries > 0 && who !== null && who.t.kind === 'solid' && size !== null) {
          const t = who.t
          const view = who.view ?? t
          let found = this.fitAfter(
            err,
            t.frame.scale,
            () => ({
              kind: 'create',
              object: t.object,
              spec: specJson(view, resolved.sized, profile, 1 / t.frame.scale, who.grips, facetsFor, handleScale),
              typed: true,
            }),
            (facets) => {
              const s = this.c.stage
              return s.kind === 'armed' ? this.c.preview.cachedWidest(s, t, view, resolved.sized, profile, facets) : undefined
            },
          )
          let next = found === null ? null : sizeToTry(size, found.max)
          if (next === null) {
            // Past the largest size the pick's chains take, that is the limit,
            // whatever the kernel makes of the edges it was handed.
            found = this.pastPick(who, resolved, set.grips, handleScale)
            next = found === null ? null : sizeToTry(size, found.max)
          }
          if (found !== null && next !== null) {
            fit = found
            handleScale *= next / size
            resolved = { ...resolved, sized: sizedAt(resolved.sized, next), headline: next }
            continue
          }
        }
        const code = parseKernelErrorCode(err)
        this.c.lastLabel = resolved.label
        let text = this.c.preview.refusalText(err, who !== null && who.t.kind === 'solid' ? who.t.frame.scale : 1)
        // Several objects commit as one step: one refusal leaves all of them
        // as they were, and the toast says which one stopped it.
        if (targets.length > 1 && who !== null && who.t.kind === 'solid') {
          const name = this.objectLabel(who.t.object)
          text = `Nothing changed. ${name} can't take this: ${text}`
        }
        this.c.statusLine = null
        this.c.hooks.onToast(text, code ?? undefined)
        return null
      }
    }
    const objects = targets.flatMap((t) => (t.kind === 'solid' ? [t.object] : []))
    if (objects.length > 0) this.c.hooks.onCommit(objects)
    if (targets.some((t) => t.kind === 'corner')) this.c.hooks.onSketchChange()
    this.tellEffects(effectsOf(this.gathered.removed, this.gathered.converted, this.gathered.extended, null))
    return { resolved, fit }
  }

  /** The limit of a pick whose chains stop below the size handed to the
   *  kernel (`asked` with its radius points, which a held commit has already
   *  cut down), as a primary size; null where the size is within the pick. */
  private pastPick(w: Work, asked: Resolved, grips: GripState, handleScale: number): Fit | null {
    if (w.t.kind !== 'solid' || w.cap === null || asked.headline === null) return null
    const wanted = sizeWanted(asked.sized, grips, w.t.frame.scale * handleScale)
    if (wanted === null || !(wanted > w.cap * (1 + 1e-9))) return null
    return { max: asked.headline * (w.cap / wanted), limitedBy: 'unknown' }
  }

  /** The limit behind a commit refused for its size, in world units, or null
   *  for any other refusal. `RadiusTooLarge` names it; `Obstructed` names
   *  none, so the preview of the same ask (`asking`) is asked for it.
   *  `ProfileTooWide` is not clamped by the preview, so the kernel's limit
   *  search is asked, unless a preview already did (`searched`). All answer in the object's own units: `scale` is the
   *  placement's. */
  fitAfter(
    err: unknown,
    scale: number,
    asking: () => BlendPreviewRequest,
    searched?: (facets: number | '') => number | null | undefined,
  ): Fit | null {
    const code = parseKernelErrorCode(err)
    if (code === 'RadiusTooLarge') {
      const found = parseRadiusLimit(err instanceof Error ? err.message : String(err))
      return found === null ? null : { max: found.max * scale, limitedBy: found.limitedBy }
    }
    if (code === 'ProfileTooWide') return this.widestFit(scale, asking(), searched)
    if (code !== 'Obstructed') return null
    const r = this.c.previewer.request(asking())
    if (r instanceof Promise || r.kind !== 'ok' || !r.clamped) return null
    return { max: r.maxSize * scale, limitedBy: r.limitedBy }
  }

  /** The kernel's largest size for the spec of a refused commit, or null
   *  where it finds none. */
  private widestFit(
    scale: number,
    req: BlendPreviewRequest,
    searched?: (facets: number | '') => number | null | undefined,
  ): Fit | null {
    const known = searched?.(facetsOf(req.spec))
    if (known !== undefined) return known === null ? null : { max: known * scale, limitedBy: 'unknown' }
    try {
      return { max: this.c.wasmScene.max_blend_size(req.object, req.spec) * scale, limitedBy: 'unknown' }
    } catch {
      return null
    }
  }

  /** Says in the status bar that a size was made at the limit. */
  sayFitted(made: { resolved: Resolved; fit: Fit | null }): void {
    if (made.fit !== null) this.say(fittedNote(made.fit, made.resolved.sized))
  }

  /** The notice after a commit that removed or converted blends beyond the
   *  one asked for: a toast, one sentence per line. Nothing when it did
   *  neither. */
  tellEffects(effects: BlendEffects): void {
    if (!hasEffects(effects)) return
    const text = effectsNoticeText(effects)
    if (text !== null) this.c.hooks.onToast(text)
  }

  /** A one-line confirmation in the status bar, until the pointer moves. */
  say(note: string): void {
    this.c.note = note
    this.c.noteRay = this.c.pendingMove?.ray ?? this.c.lastRay
  }

  /** The Outliner's label for an object (same resolver and positional index). */
  objectLabel(object: bigint): string {
    const scene = this.c.wasmScene
    let idx = 0
    try {
      const map = buildTreeIndexMap(
        scene.top_level_nodes().map(nodeRefFromJs),
        (groupId) => scene.group_members(groupId).map(nodeRefFromJs),
      )
      idx = map.get(nodeKey({ kind: 'object', id: object })) ?? 0
    } catch {
      idx = 0
    }
    return resolveLabel(scene.object_name(object), undefined, 'object', idx)
  }

  commitOne(
    t: ArmTarget,
    profile: FilletProfile,
    resolved: Resolved,
    grips: GripState,
    facetsFor: Sized,
    handleScale: number,
  ): void {
    if (t.kind === 'corner') {
      this.commitCorner(t, resolved.sized)
      return
    }
    const json = specJson(t, resolved.sized, profile, kernelLength(t.frame), grips, facetsFor, handleScale)
    const instance = throughInstance(t.frame)
    const report =
      instance === null
        ? this.c.wasmScene.blend_edges(t.object, json)
        : this.c.wasmScene.blend_edges_in_component(instance, t.object, json)
    this.gathered.removed.push(...report.removed_blends())
    this.gathered.converted.push(...report.converted_blends())
    this.gathered.extended.push(...report.extended_blends())
    report.free()
  }

  commitCorner(t: CornerArm, sized: Sized): void {
    const settings = getFilletSettings()
    // The preview held at the corner's limit: the commit makes that size.
    const held = cornerClamp(t, sized)
    let clampNote: string | null = null
    if (held !== null) {
      sized = held.sized
      // The size was cut down to fit: say so, as the preview did, but only
      // once the kernel has taken the commit (a refusal gets its own toast).
      clampNote = `${sized.kind === 'chamfer' ? 'Cut' : 'Rounded'} as far as this corner allows: ${formatLengthLimit(held.limit)}.`
    }
    let json: string
    if (sized.kind === 'round') {
      json = JSON.stringify({
        kind: 'round',
        radius: sized.radius,
        segments: clampCornerSegments(settings.segmentsOverride ?? cornerDefaultSegments(sized.radius, t.theta)),
      })
    } else if (sized.kind === 'chamfer') {
      json = JSON.stringify({ kind: 'chamfer', setback_a: sized.a, setback_b: sized.b })
    } else {
      throw new Error('BadSpec: a drawn corner takes a round or a chamfer')
    }
    const c = t.corner
    if (c.commit.kind === 'sketch') {
      this.c.wasmScene.sketch_blend_corner(c.commit.sketch, c.commit.vertex, json)
      if (clampNote !== null) this.c.hooks.onToast(clampNote)
      return
    }
    const { report } = runDraft(this.c.wasmScene, { kind: 'ctx', ctx: c.ctx }, 'Round corner', (d) => {
      this.c.wasmScene.draft_blend_corner(d, c.point[0], c.point[1], c.point[2], json)
    })
    refreshAfterDraft(report, {
      onObject: (o) => this.c.hooks.onCommit([o]),
      onSketch: () => this.c.hooks.onSketchChange(),
    })
    if (clampNote !== null) this.c.hooks.onToast(clampNote)
  }

  clearAfterCommit(): void {
    this.c.unsubSettings?.()
    this.c.unsubSettings = null
    this.c.stage = { kind: 'idle' }
    this.c.preview.clearPreviewDrawing()
    this.c.gripsView.clear()
    this.c.labels.clear()
    this.c.statusLine = null
    setFilletThreeWayCorners(0)
    this.c.measure('')
    this.c.hover = { kind: 'none' }
    this.c.preview.clearHighlight()
    this.c.pick.syncCornerProfile()
  }

  retypeKey(key: string): void {
    if (key === 'Enter') {
      const typed = this.c.retypeTyped
      const token = this.c.size.parseTyped(typed)
      // Text that does not read stays in the box to be corrected.
      if (token === null && this.c.size.keepsTypedOnEnter(typed)) return
      this.c.retypeTyped = ''
      this.c.measure('')
      if (token === null) return
      if (token.kind === 'segments') {
        this.c.size.applySegmentsOverride(token.n)
        return
      }
      this.retypeSize(token, typed)
      return
    }
    if (!isCurveInputKey(key)) return
    this.c.retypeTyped = typeInto(this.c.retypeTyped, key, editCurveBuffer)
    this.c.measureTyped(this.c.retypeTyped, this.c.typedBox())
  }

  retypeSize(token: CurveToken, typedText = ''): void {
    const outcome = this.c.retype.apply(
      (hot) => this.recommit(hot, token),
      (hot) => this.recommit(hot, hot.token),
      (hot) => ({ ...hot, token }),
    )
    if (outcome === 'stale') this.c.carryIntoEnded(typedText)
  }

  recommit(hot: RetypeSpec, token: CurveToken | null): boolean {
    if (token === null) return false
    const resolved = resolve(hot.targets[0], { src: 'typed', token }, hot.profile)
    if ('error' in resolved) {
      this.c.hooks.onToast(resolved.error)
      return false
    }
    if (resolved.headline !== null && !(resolved.headline > MIN_FILLET_SIZE)) {
      this.c.hooks.onToast('Type a size larger than zero.')
      return false
    }
    const made = this.runCommit(hot.targets, hot.profile, resolved, { grips: hot.grips, chain: hot.gripChain }, resolved.sized, 1)
    if (made === null) return false
    this.c.lastToken = tokenOf(resolved) ?? this.c.lastToken
    this.c.lastVaried = gripStateIsActive(hot.grips)
    this.sayFitted(made)
    return true
  }
}
