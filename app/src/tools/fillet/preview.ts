/* oxlint-disable lingui/no-unlocalized-strings -- True Curves strings are not yet wrapped for translation: this file is English-only until they are */
/** Preview stage: asking the previewer and drawing its answer. */

import * as THREE from 'three'
import { parseKernelErrorCode, kernelErrorMessage } from '../../kernelErrors'
import { formatLength, formatLengthLimit } from '../../settings/units'
import { typedEntryBlocked, typedReadout } from '../typedEntry'
import { makeFatSegments, disposeFatSegments, PREVIEW_LINE_STYLE } from '../../viewport/fatLine'
import { getFilletSettings, setFilletThreeWayCorners, type FilletProfile } from '../filletSettings'
import { clampCornerSegments, limitedSentence, parseProfileWidth, parseRadiusLimit, profileTooWideSentence, type V3 } from '../filletMath'
import { chamferedCornerPolyline, cornerDefaultSegments, roundedCornerPolyline } from '../filletCorner2d'
import { gripStateIsActive, type GripId, type GripState } from '../filletGrips'
import { toWorldPoint, type Frame } from '../filletPick'
import type { SolidTarget, CornerArm, Sized, Resolved, ArmedStage, SizeLimit } from './types'
import { whenReady, type BlendPreviewResult, type Deferred } from './previewer'
import { FACE_MASK_MAX_TRIANGLES, PATCH_COLOR, RAIL_COLOR, CLAMPED_RAIL_COLOR, HIGHLIGHT_STYLE, SLOW_PREVIEW_MS, SEARCHING_REFUSALS, SLOW_PREVIEW_HINT } from './constants'
import { sizeOf, scaledSized } from './helpers'
import { resolve, limitKey, specJson, facetsOf, currentAmount, cornerClamp, cornerLimitText, sizeToTry } from './spec'
import { sizeWanted } from './chains'
import { followGripChain, gripsAsSet } from './gripChain'
import type { FilletContext } from './context'
import { effectsOf } from './effectsText'

/** What one solid target blends at the size being previewed. */
interface TargetView {
  view: SolidTarget
  /** The largest size the pick takes, world meters (see `Plan.cap`). */
  cap: number | null
}

/** Slack on comparing a size drawn with a limit found by search. */
const DRAWN_REL = 1e-6

/** How often a drag of one grip searches the limit again after its first
 *  search: each time it moves into a new `heldBucket`, up to this many. */
const HELD_RESEARCHES = 3

/** A coarse bucket of the held grip's value: an eighth of the chain for a
 *  stop or a radius point's position, a factor of 1.25 for a radius. */
function heldBucket(g: GripState, held: GripId, length: number): string {
  const step = length / 8
  const ratio = (r: number): string => String(Math.floor(Math.log(Math.max(r, 1e-12)) / Math.log(1.25)))
  switch (held.kind) {
    case 'stop':
      return String(Math.floor(g.stops[held.end] / step))
    case 'handlePos': {
      const h = g.handles[held.index]
      return h === undefined ? '' : String(Math.floor(h.at / step))
    }
    case 'handleRadius': {
      const h = g.handles[held.index]
      return h === undefined ? '' : ratio(h.radius)
    }
    case 'endRadius': {
      const at = held.end === 'start' ? 0 : length
      const h = g.handles.find((x) => Math.abs(x.at - at) < 1e-9)
      return h === undefined ? '' : ratio(h.radius)
    }
    case 'radius':
      return ''
  }
}

/** `g` as a cache key, the grip `held` (being dragged) left out; `length`
 *  is the chain's, where an end's radius handle sits. */
function gripSignature(g: GripState, held: GripId | null, length: number): string {
  const stop = (end: 'start' | 'end'): number | string =>
    held !== null && held.kind === 'stop' && held.end === end ? 'held' : g.stops[end]
  const handles = g.handles.map((h, i) => {
    const isHeld =
      held !== null &&
      (((held.kind === 'handlePos' || held.kind === 'handleRadius') && held.index === i) ||
        (held.kind === 'endRadius' && Math.abs(h.at - (held.end === 'start' ? 0 : length)) < 1e-9))
    return isHeld ? 'held' : `${h.at}:${h.radius}`
  })
  return JSON.stringify([stop('start'), stop('end'), handles.filter((h) => h !== 'held')])
}

export class PreviewStage {
  /** The size each object was last drawn at, world units. */
  private drawnAt = new Map<bigint, number>()

  constructor(private readonly c: FilletContext) {}

  /** Redraws the armed preview. `typedRedraw`: the redraw answers typing
   *  (a key in the size field, Backspace) or a settings or profile change,
   *  not a pointer move; only then, with a typed size and no drag under
   *  way, does it take the typed preview (once per typed size, as the
   *  kernel asks). A pointer or grip-drag redraw takes the quick preview
   *  even with a typed size in the field. */
  drawArmedPreview(typedRedraw = false): void {
    const s = this.c.stage
    if (s.kind !== 'armed') return
    const round = this.startRound()
    const amount = currentAmount(s)
    this.c.clampedHeadline = null
    const blocked = this.c.placementBlock(s.targets)
    if (blocked !== null) {
      this.clearPreviewDrawing()
      this.drawHighlightOnly(s)
      const asked = amount === null ? null : resolve(s.targets[0], amount, s.profile)
      const headline = asked === null || 'error' in asked ? null : asked.headline
      const unread = s.typed === '' ? undefined : typedEntryBlocked(s.typed, this.c.typedBox())
      this.c.showBlocked(s.typed !== '' ? typedReadout(s.typed) : headline === null ? '' : formatLength(headline), unread ?? blocked)
      return
    }
    if (amount === null) {
      this.clearPreviewDrawing()
      this.c.measureTyped(s.typed, this.c.typedBox())
      this.drawHighlightOnly(s)
      return
    }
    const resolved = resolve(s.targets[0], amount, s.profile)
    if ('error' in resolved) {
      this.clearPreviewDrawing()
      this.c.statusLine = resolved.error
      return
    }
    this.clearPatch()
    this.c.statusLine = null
    this.c.lastLabel = resolved.label
    // What each solid blends at this size.
    const wanted = gripsAsSet(s).grips
    const holding = s.grab !== null && s.grab.kind !== 'radius'
    const views = s.targets.map((t, i) => {
      if (t.kind !== 'solid') return null
      const size = sizeWanted(resolved.sized, wanted, t.frame.scale)
      const plan = this.c.plans.plan(t, resolved.sized, s.profile, size)
      const view = i === 0 && holding && s.shownView !== null ? s.shownView : plan.view(size)
      return { view, cap: plan.cap }
    })
    s.shownView = views[0]?.view ?? null
    const moved = s.shownView !== null && followGripChain(s, s.shownView)
    if (s.typed === '') {
      this.c.measure(resolved.headline === null ? '' : formatLength(resolved.headline))
    } else {
      this.c.measureTyped(s.typed, this.c.typedBox())
    }
    this.drawHighlightOnly(s, views.map((v) => v?.view ?? null))
    let corners = 0
    this.c.slowSkipped = false
    this.c.clampedHeadline = null
    const exact = typedRedraw && amount.src === 'typed' && s.grab === null
    this.drawnAt.clear()
    // A synchronous previewer answers each target inside the loop; an
    // asynchronous one answers later, and the round finishes once every
    // target has.
    const drawn: Array<Deferred<number>> = []
    for (const [i, t] of s.targets.entries()) {
      if (t.kind === 'corner') {
        this.drawCornerPreview(t, resolved.sized)
        drawn.push(0)
        continue
      }
      const v = views[i] ?? { view: t, cap: null }
      drawn.push(this.drawSolidPreview(t, v, resolved, s, exact, round))
    }
    if (moved) this.c.size.refreshGripMarkers()
    this.whenDrawn(drawn, round, (counts) => {
      this.drawTogether(s, counts, resolved, views, exact, round, s.targets.length)
    })
  }

  /** Runs `then` with every target's three-way corner count: at once where
   *  all are drawn, else when the last answer comes, unless the round was
   *  dropped meanwhile. */
  private whenDrawn(drawn: Array<Deferred<number>>, round: number, then: (counts: number[]) => void): void {
    if (drawn.every((d): d is number => typeof d === 'number')) {
      then(drawn)
      return
    }
    void Promise.all(drawn).then((counts) => {
      if (round !== this.c.epoch || !counts.every((n): n is number => typeof n === 'number')) return
      then(counts)
      this.c.hooks.requestRender()
    })
  }

  /** Several objects commit at one size, the tightest limit among them: any
   *  drawn larger is drawn again at it (and again should that find a tighter
   *  one, `passes` times at most), then the round finishes. */
  private drawTogether(
    s: ArmedStage,
    counts: number[],
    resolved: Resolved,
    views: ReadonlyArray<TargetView | null>,
    typed: boolean,
    round: number,
    passes: number,
  ): void {
    const held = this.c.clampedHeadline
    const larger =
      held === null || passes === 0
        ? []
        : s.targets.flatMap((t, i) =>
            t.kind === 'solid' && (this.drawnAt.get(t.object) ?? 0) > held * (1 + DRAWN_REL) ? [{ t, i }] : [],
          )
    if (held === null || larger.length === 0) {
      this.finishArmedRound(s, Math.max(0, ...counts))
      return
    }
    const next = [...counts]
    const drawn = larger.map(({ t, i }) => {
      this.clearPatch(t.object)
      const bound: SizeLimit = { key: '', max: held / t.frame.scale, limitedBy: 'unknown' }
      return this.drawSolidPreview(t, views[i] ?? { view: t, cap: null }, resolved, s, typed, round, bound)
    })
    this.whenDrawn(drawn, round, (again) => {
      larger.forEach(({ i }, k) => (next[i] = again[k]))
      this.drawTogether(s, next, resolved, views, typed, round, passes - 1)
    })
  }

  /** What follows once every target's preview has been drawn. */
  private finishArmedRound(s: ArmedStage, corners: number): void {
    // The readout shows the size that will be made: at a limit, the limit
    // (spelled as the status line spells it), not how far the pointer went.
    if (s.typed === '' && (s.grab === null || s.grab.kind === 'radius') && this.c.clampedHeadline !== null) {
      this.c.measure(formatLengthLimit(this.c.clampedHeadline))
    }
    // A grip being typed for keeps its own value in the box, whatever the
    // preview did to the radius.
    if (s.active.kind !== 'radius') {
      if (s.gripTyped === '') this.c.measure(this.c.size.gripReadout(s))
      else this.c.measureTyped(s.gripTyped, 'filletRound')
    }
    if (this.c.slowSkipped && this.c.statusLine === null) this.c.statusLine = SLOW_PREVIEW_HINT
    setFilletThreeWayCorners(corners)
  }

  /** Starts a preview round: whatever an earlier round still has in flight
   *  is dropped, and its answer will not be applied. Returns the round's id. */
  startRound(): number {
    this.c.previewer.cancel()
    return ++this.c.epoch
  }

  /** A target held at `max`: the tightest clamp among the targets is the
   *  size the handle shows and the commit makes. True where `max` is that
   *  clamp so far, so its limit is the one to name. */
  noteClamp(max: number, by = 'unknown'): boolean {
    if (this.c.clampedHeadline !== null && !(max < this.c.clampedHeadline * (1 - DRAWN_REL))) {
      this.c.clampedHeadline = Math.min(this.c.clampedHeadline, max)
      return false
    }
    this.c.clampedHeadline = max
    this.c.clampedBy = by
    return true
  }

  /** Highlights the edges each target blends: `views` at the present size,
   *  or the targets as the profile takes them where there is no size. */
  drawHighlightOnly(s: ArmedStage, views: ReadonlyArray<SolidTarget | null> = []): void {
    this.clearHighlight()
    const lines: number[] = []
    for (const [i, target] of s.targets.entries()) {
      if (target.kind !== 'solid') continue
      const t = views[i] ?? this.c.plans.widen(target, s.profile)
      for (const c of t.chains) {
        for (let i = 0; i + 2 < c.segments.length; i += 3) {
          const p = toWorldPoint(t.frame, [c.segments[i], c.segments[i + 1], c.segments[i + 2]])
          lines.push(p[0], p[1], p[2])
        }
      }
    }
    if (lines.length >= 6) {
      const line = makeFatSegments(lines, HIGHLIGHT_STYLE)
      line.name = 'FilletHighlight'
      this.c.root.add(line)
    }
  }

  /** Previews one solid target; returns its three-way corner count (or a
   *  promise of it, when the previewer answers later).
   *  `typed`: a typed redraw of a typed size (see `drawArmedPreview`),
   *  which previews as its commit makes it (a swept
   *  edge takes the commit's rounds); any other redraw takes the quick
   *  preview, which is asked again on every move. */
  drawSolidPreview(
    t: SolidTarget,
    v: TargetView,
    resolved: Resolved,
    s: ArmedStage,
    typed: boolean,
    round: number,
    bound?: SizeLimit,
  ): Deferred<number> {
    const k = 1 / t.frame.scale
    const asked = sizeOf(resolved.sized)
    // A limit found without grips still bounds the size with them (a stop or
    // a radius point never lets the base size grow), so the pointer's raw
    // size does not reach the kernel beside a stop and refuse it as out of
    // range. A preview with grips set records its limit apart, under them.
    // A typed preview's limit is the commit's (its search takes the
    // commit's rounds); a quick one's may be lower. Neither stands in for
    // the other.
    // Nor does one chain's limit stand for another's.
    const key = this.limitCacheKey(t, v.view, resolved.sized, s.profile, typed)
    // With grips set, the limit found with these grips (the held one left
    // out: a drag holds the limit it found and the kernel clamps further
    // where it must, rather than searching on every move); else the
    // grip-free one, which bounds them too.
    const length = s.gripChain?.length ?? 0
    // The held grip by its bucket: a new bucket searches again, a few times
    // a drag at most (after that the drag holds the limit it last found).
    const heldId = s.grab === null || s.grab.kind === 'radius' ? null : JSON.stringify(s.grab)
    if (heldId === null) s.held = null
    else if (s.grab !== null) {
      const bucket = heldBucket(s.grips, s.grab, length)
      if (s.held === null || s.held.id !== heldId) s.held = { id: heldId, bucket, searches: 0 }
      else if (bucket !== s.held.bucket && s.held.searches < HELD_RESEARCHES) {
        s.held.bucket = bucket
        s.held.searches++
      }
    }
    const gripKey = this.gripCacheKey(s, key)
    const withGrips = gripKey === null ? undefined : s.gripLimits.get(t)
    const plain = s.limits.get(t)
    const limit =
      withGrips !== undefined && withGrips.key === gripKey ? withGrips : plain !== undefined && plain.key === key ? plain : undefined
    const own: SizeLimit | null = limit !== undefined && asked !== null && asked * k > limit.max ? limit : null
    // `bound`: another object's limit, which this one is drawn within.
    const heldLimit = bound !== undefined && (own === null || bound.max < own.max) ? bound : own
    const limitScale = heldLimit !== null && asked !== null ? heldLimit.max / (asked * k) : 1
    const sized = heldLimit !== null ? scaledSized(resolved.sized, limitScale) : resolved.sized
    if (this.c.slowObjects.has(t.object)) {
      this.releaseMask(t.object)
      this.c.slowSkipped = true
      return 0
    }
    const json = specJson(v.view, sized, s.profile, k, s.grips, resolved.sized, limitScale)
    return whenReady(
      this.c.previewer.request({ kind: 'create', object: t.object, spec: json, typed }),
      () => this.c.epoch === round,
      (r) =>
        this.applySolidPreview(t, v, resolved, s, typed, round, r, {
          key,
          gripKey,
          heldLimit,
          bound,
          facets: facetsOf(json),
          spec: json,
          tried: asked === null ? null : (sizeOf(sized) ?? asked) * k,
        }),
    )
  }

  /** The key of a target's cached size limit, grips apart. */
  private limitCacheKey(t: SolidTarget, view: SolidTarget, sized: Sized, profile: FilletProfile, typed: boolean): string {
    return `${limitKey(t, sized, profile)}|${typed ? 'typed' : 'quick'}|${view.edges.join(',')}`
  }

  /** `key` with the grips set, the held one left out; null with none set. */
  private gripCacheKey(s: ArmedStage, key: string): string | null {
    if (!gripStateIsActive(s.grips)) return null
    return `${key}|${gripSignature(s.grips, s.grab, s.gripChain?.length ?? 0)}|${s.held?.bucket ?? ''}`
  }

  /** The widest a custom profile was found to go on `view`, in the object's
   *  units, by a search a preview of this stage already ran: null where it
   *  found no size, undefined where none has run for this ask. */
  cachedWidest(
    s: ArmedStage,
    t: SolidTarget,
    view: SolidTarget,
    sized: Sized,
    profile: FilletProfile,
    facets: number | '',
  ): number | null | undefined {
    for (const typed of [true, false]) {
      const key = this.limitCacheKey(t, view, sized, profile, typed)
      const gripKey = this.gripCacheKey(s, key)
      const entry = gripKey === null ? s.limits.get(t) : s.gripLimits.get(t)
      if (entry !== undefined && entry.key === (gripKey ?? key) && entry.searched === facets) return entry.max
      if (s.capFailed.get(t)?.has(`none|${gripKey ?? key}`) === true) return null
    }
    return undefined
  }

  /** Searches, once, for the widest a refused custom profile goes, and caches
   *  it as a clamped preview's limit is cached. True where there is a size
   *  to preview at; an ask with none is remembered and not searched again. */
  private searchWidest(
    t: SolidTarget,
    s: ArmedStage,
    held: { key: string; gripKey: string | null; facets: number | ''; spec: string; tried: number },
  ): boolean {
    const key = held.gripKey ?? held.key
    const failed = s.capFailed.get(t) ?? new Set<string>()
    // No size at all, or the size found for this very ask did not preview.
    if (failed.has(`none|${key}`) || failed.has(`wide|${key}|${held.facets}`)) return false
    let max: number | null = null
    try {
      max = sizeToTry(held.tried, this.c.wasmScene.max_blend_size(t.object, held.spec))
    } catch {
      // No width fits: the refusal stands.
    }
    if (max === null) {
      s.capFailed.set(t, failed.add(`none|${key}`))
      return false
    }
    const cache = held.gripKey === null ? s.limits : s.gripLimits
    cache.set(t, { key, max, limitedBy: 'unknown', searched: held.facets })
    return true
  }

  /** Applies a solid target's preview answer: caches the limit it found,
   *  words the clamp, and draws the patch and rails. Returns the target's
   *  three-way corner count. */
  private applySolidPreview(
    t: SolidTarget,
    v: TargetView,
    resolved: Resolved,
    s: ArmedStage,
    typed: boolean,
    round: number,
    r: BlendPreviewResult,
    held: {
      key: string
      gripKey: string | null
      heldLimit: SizeLimit | null
      bound: SizeLimit | undefined
      facets: number | ''
      spec: string
      /** The size in `spec`, object units; null for a profile with none. */
      tried: number | null
    },
  ): Deferred<number> {
    const { key, gripKey, heldLimit, bound, facets, spec, tried } = held
    // The largest size the picks' chains take, in the object's units, when
    // the size asked is past it.
    const asked = sizeOf(resolved.sized)
    const past = v.cap !== null && asked !== null && asked > v.cap * (1 + 1e-9) ? v.cap / t.frame.scale : null
    const capKey = `${gripKey ?? key}|${past}|${facets}`
    if (r.kind === 'refused') {
      // A refusal that searched for no limit takes as long as a preview
      // (a typed one's time says nothing about following the pointer).
      if (!typed && !SEARCHING_REFUSALS.has(r.code ?? '') && r.elapsedMs >= SLOW_PREVIEW_MS) {
        this.c.slowObjects.add(t.object)
      }
      if (heldLimit !== null && heldLimit !== bound) {
        // The size the limit was found at no longer previews (its facet
        // count differs): ask the kernel afresh.
        s.limits.delete(t)
        s.gripLimits.delete(t)
        const failed = s.capFailed.get(t) ?? new Set<string>()
        if (heldLimit.max === past) s.capFailed.set(t, failed.add(capKey))
        // A searched width refused at the facet count it was searched with
        // is not searched for again.
        if (heldLimit.searched === facets) s.capFailed.set(t, failed.add(`wide|${gripKey ?? key}|${facets}`))
        return this.drawSolidPreview(t, v, resolved, s, typed, round, bound)
      }
      if (heldLimit === null && past !== null && s.capFailed.get(t)?.has(capKey) !== true) {
        // Past the largest size, the preview is the shape at that size.
        s.limits.set(t, { key, max: past, limitedBy: 'unknown' })
        return this.drawSolidPreview(t, v, resolved, s, typed, round, bound)
      }
      // The kernel preview holds a custom profile at no limit, so the tool
      // asks for it and previews there.
      if (r.code === 'ProfileTooWide' && tried !== null && this.searchWidest(t, s, { key, gripKey, facets, spec, tried })) {
        return this.drawSolidPreview(t, v, resolved, s, typed, round, bound)
      }
      this.drawnAt.delete(t.object)
      // The quick preview cannot build every corner the commit can (a loop
      // that rolls a ball around a junction, a seam through a curve): its
      // "can't blend this corner" is not the commit's answer, so it is not
      // said. A typed preview or a commit that refuses still says it.
      const quickOnly = !typed && r.code === 'UnsupportedVertex'
      if (!quickOnly) this.c.statusLine = this.refusalText(r.message, t.frame.scale)
      this.releaseMask(t.object)
      return 0
    }
    const clamped = heldLimit !== null || r.clamped
    // Only a pointer preview that did not search tells how long following
    // the pointer takes (one held at a known limit did not search).
    if (!typed && !r.clamped && r.elapsedMs >= SLOW_PREVIEW_MS) this.c.slowObjects.add(t.object)
    if (heldLimit !== null) {
      // Held at a cached limit; with grips the kernel may clamp further
      // (a stop shortens the run), and then its own size is the truth.
      const max = r.clamped ? Math.min(heldLimit.max, r.maxSize) : heldLimit.max
      const by = r.clamped && r.maxSize < heldLimit.max ? r.limitedBy : heldLimit.limitedBy
      if (gripKey !== null && max < heldLimit.max) s.gripLimits.set(t, { key: gripKey, max, limitedBy: by })
      this.drawnAt.set(t.object, max * t.frame.scale)
      if (this.noteClamp(max * t.frame.scale, by)) this.c.statusLine = limitedSentence(resolved.label, max * t.frame.scale, by, formatLengthLimit)
    } else if (clamped) {
      // The preview's search and the pick's agree to within its precision:
      // the drag then stops exactly at the pick's size.
      const max = past !== null && (r.maxSize > past || past - r.maxSize <= 1e-3 * past) ? past : r.maxSize
      const found = { max, limitedBy: r.limitedBy }
      if (gripKey === null) s.limits.set(t, { key, ...found })
      else s.gripLimits.set(t, { key: gripKey, ...found })
      this.drawnAt.set(t.object, max * t.frame.scale)
      if (this.noteClamp(max * t.frame.scale, r.limitedBy)) {
        this.c.statusLine = limitedSentence(resolved.label, max * t.frame.scale, r.limitedBy, formatLengthLimit)
      }
    } else if (asked !== null) {
      this.drawnAt.set(t.object, asked)
    }
    this.drawResult(t.object, t.frame, r, clamped)
    return r.threeWayCorners
  }

  /** Draws an answer's patch and rails, hiding the faces the patch replaces
   *  when the object is small enough to mask. */
  drawResult(
    object: bigint,
    frame: Frame,
    r: Extract<BlendPreviewResult, { kind: 'ok' }>,
    clamped: boolean,
    own: number | null = null,
  ): void {
    this.c.effects.set(object, effectsOf(r.removedBlends, r.convertedBlends, r.extendedBlends, own))
    const masked = frame.instance === null ? this.c.hooks.setFaceMask(object, r.replacedFaces, FACE_MASK_MAX_TRIANGLES) : false
    if (masked) this.c.maskedObjects.add(object)
    this.drawPatch(frame, r.positions, r.normals, r.indices, !masked)
    this.drawRails(frame, r.rails, clamped)
    for (const child of this.c.root.children) {
      if ((child.name === 'FilletPatch' || child.name === 'FilletRail') && child.userData.object === undefined) child.userData.object = object
    }
  }

  drawPatch(frame: Frame, positions: Float32Array, normals: Float32Array, indices: Uint32Array, offset: boolean): void {
    if (indices.length === 0) return
    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(positions, 3))
    geo.setAttribute('normal', new THREE.BufferAttribute(normals, 3))
    geo.setIndex(new THREE.BufferAttribute(indices, 1))
    const mat = new THREE.MeshPhongMaterial({
      color: PATCH_COLOR,
      side: THREE.DoubleSide,
      polygonOffset: offset,
      polygonOffsetFactor: offset ? -1 : 0,
      polygonOffsetUnits: offset ? -1 : 0,
    })
    const mesh = new THREE.Mesh(geo, mat)
    mesh.name = 'FilletPatch'
    this.placeInFrame(mesh, frame)
    this.c.root.add(mesh)
  }

  drawRails(frame: Frame, rails: Float32Array, clamped: boolean): void {
    if (rails.length < 6) return
    const line = makeFatSegments(rails, {
      ...PREVIEW_LINE_STYLE,
      color: clamped ? CLAMPED_RAIL_COLOR : RAIL_COLOR,
      widthPx: 2.5,
    })
    line.name = 'FilletRail'
    this.placeInFrame(line, frame)
    this.c.root.add(line)
  }

  placeInFrame(obj: THREE.Object3D, frame: Frame): void {
    if (frame.pose === null) return
    const m = frame.pose
    obj.matrixAutoUpdate = false
    obj.matrix.set(m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11], 0, 0, 0, 1)
  }

  drawCornerPreview(t: CornerArm, sized: Sized): void {
    let poly: V3[] | null = null
    const settings = getFilletSettings()
    const held = cornerClamp(t, sized)
    if (held !== null) {
      sized = held.sized
      this.noteClamp(held.limit)
      this.c.statusLine = `${held.label} limited to ${formatLengthLimit(held.limit)} by the shorter side.`
    }
    if (sized.kind === 'round') {
      const segs = clampCornerSegments(settings.segmentsOverride ?? cornerDefaultSegments(sized.radius, t.theta))
      poly = roundedCornerPolyline(t.geom, sized.radius, segs)
      if (poly === null) this.c.statusLine = cornerLimitText(t, sized.kind)
    } else if (sized.kind === 'chamfer') {
      poly = chamferedCornerPolyline(t.geom, sized.a, sized.b, t.corner.normal)
      if (poly === null) this.c.statusLine = cornerLimitText(t, sized.kind)
    }
    if (poly === null || poly.length < 2) return
    const flat: number[] = []
    for (let i = 0; i + 1 < poly.length; i++) flat.push(...poly[i], ...poly[i + 1])
    const line = makeFatSegments(flat, { ...PREVIEW_LINE_STYLE, color: RAIL_COLOR, widthPx: 3 })
    line.name = 'FilletRail'
    this.c.root.add(line)
  }

  /** Removes the preview patch and rails, of one object or of all, but keeps
   *  any face mask: the mask is rebuilt only when the replaced set changes,
   *  not on every move. */
  clearPatch(object?: bigint): void {
    if (object === undefined) this.c.effects.clear()
    else this.c.effects.delete(object)
    for (const child of [...this.c.root.children]) {
      if (object !== undefined && child.userData.object !== object) continue
      if (child.name === 'FilletPatch') {
        const m = child as THREE.Mesh
        m.geometry.dispose()
        ;(m.material as THREE.Material).dispose()
        this.c.root.remove(child)
      } else if (child.name === 'FilletRail') {
        disposeFatSegments(child)
        this.c.root.remove(child)
      }
    }
  }

  /** Removes the whole preview, masks included. */
  clearPreviewDrawing(): void {
    this.startRound()
    this.clearPatch()
    for (const o of [...this.c.maskedObjects]) this.releaseMask(o)
  }

  releaseMask(object: bigint): void {
    if (this.c.maskedObjects.delete(object)) this.c.hooks.clearFaceMask(object)
  }

  /** The status text for a refused preview or commit. The kernel gives the
   *  sizes in a refusal in the object's own units: `scale` is the placement's,
   *  for an object reached through an instance. */
  refusalText(err: unknown, scale = 1): string {
    const raw = err instanceof Error ? err.message : String(err)
    const code = parseKernelErrorCode(err)
    const radius = parseRadiusLimit(raw)
    if (radius !== null) return limitedSentence(this.c.lastLabel, radius.max * scale, radius.limitedBy, formatLengthLimit)
    const width = parseProfileWidth(raw)
    if (width !== null) return profileTooWideSentence(width.needed * scale, width.available * scale, formatLength)
    return kernelErrorMessage(code ?? 'Unknown', raw)
  }

  clearHighlight(): void {
    for (const child of [...this.c.root.children]) {
      if (child.name === 'FilletHighlight') {
        disposeFatSegments(child)
        this.c.root.remove(child)
      }
    }
  }
}
