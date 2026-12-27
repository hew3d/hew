/**
 * Which edges a pick blends at a given size.
 *
 * The tangent chain from a clicked edge can run round the flat end an earlier
 * blend left, and that bend limits how large a ball rolls along the whole
 * chain. The kernel then offers shorter chains cut just before such an end,
 * longest first, each with the largest size it takes
 * (`Scene::pick_candidates`); a pick blends the first that reaches the size
 * wanted. Several picked edges each choose on the object as it stands, and
 * the chosen chains are united.
 *
 * One edge picked with propagation off is only part of a smooth run. Where
 * the kernel cannot end a blend of the profile there, the pick takes the
 * whole run, as it would with propagation on.
 *
 * Asking the kernel runs limit searches that can take most of a second, so
 * every answer is kept until the document or the profile changes.
 */

import type { Scene as WasmScene } from '../../wasm/loader'
import type { ChainInfo, Hover } from '../filletPick'
import { kernelLength, readChain, throughInstance } from '../filletPick'
import type { FilletProfile } from '../filletSettings'
import type { GripState } from '../filletGrips'
import { scaledSized, sizeOf } from './helpers'
import { blendPickOf, facetsOf, limitKey, resolve, specJson, type SpecTarget } from './spec'
import type { Pick, Sized, SolidTarget } from './types'

/** The size the kernel is asked about: it must be a valid one, and the
 *  answer does not depend on it, only on the facet count, which otherwise
 *  follows the size. World meters. */
const NOMINAL_SIZE = 0.001
/** A limit found with the small size's facet count this close to the size
 *  wanted, as a fraction of it, cannot decide whether it reaches that size:
 *  the chains are then asked again with the size's own count. Wider than
 *  what the facet count moves a limit by. */
const FACET_BAND = 0.05
/** Slack on comparing a size with a limit found by search. */
const SIZE_REL = 1e-9
/** A search answer this close below the size asked reaches it. */
const REACHES_REL = 1e-6
/** The world sizes a pick is tried at to learn whether it builds at all: a
 *  size too large is not a refusal, but a profile may not fit the larger. */
const PROBE_SIZES = [NOMINAL_SIZE, NOMINAL_SIZE / 10]
/** Halvings looking for the largest size a union takes where the kernel
 *  refuses the top of its range outright. */
const UNION_PROBES = 8

export interface Candidate {
  chain: ChainInfo
  /** World meters; undefined for a single chain with no limit searched. */
  max: number | undefined
}

/** What a target blends at each size. */
export interface Plan {
  /** The largest size the pick takes (world meters), where the pick offers
   *  shorter chains; null where the preview's own clamp is the only limit. */
  cap: number | null
  /** The target as it blends at `size` (world meters; null for a profile with
   *  no size): the target itself where that is the chain as picked. */
  view(size: number | null): SolidTarget
}

/** The edges of the face a face pick names, or the clicked edge: the edges
 *  whose own chains are offered. None where propagation is off, since a pick
 *  then takes exactly its edge. */
export function seedsOfHover(scene: WasmScene, h: Extract<Hover, { kind: 'edge' | 'face' }>, noPropagate: boolean): bigint[] {
  if (h.kind === 'edge') return noPropagate ? [] : [h.edge]
  return h.chain.edges.filter((e) => Array.from(scene.edge_faces(h.object, e)).includes(h.face))
}

/** Whether `edge` borders a blend's face: the outline of its flat end, when
 *  a sharp chain runs along it. */
function onBlendEnd(scene: WasmScene, object: bigint, edge: bigint): boolean {
  return Array.from(scene.edge_faces(object, edge)).some((f) => scene.blend_of_face(object, f) !== undefined)
}

/** The part of the ordered chain around `edge` that runs along no blend's
 *  end: the whole chain where `edge` is itself on one. */
function stretchOf(scene: WasmScene, object: bigint, chain: ChainInfo, edge: bigint): bigint[] {
  const at = chain.edges.indexOf(edge)
  if (at < 0 || onBlendEnd(scene, object, edge)) return chain.edges
  const n = chain.edges.length
  const keep = new Set<number>([at])
  for (const step of [1, -1]) {
    for (let k = 1; k < n; k++) {
      let i = at + step * k
      if (chain.closed) i = ((i % n) + n) % n
      if (i < 0 || i >= n || onBlendEnd(scene, object, chain.edges[i])) break
      keep.add(i)
    }
  }
  return chain.edges.filter((_, i) => keep.has(i))
}

function pickedChain(scene: WasmScene, object: bigint, edge: bigint): ChainInfo {
  return readChain(scene.picked_edge(object, edge, true))
}

/** The edges a pick stands for when Shift-click decides whether another pick
 *  repeats it: each seed's own stretch of its chain. Two edges of one chain
 *  on different sides of a blend's end are different picks, since a size can
 *  take one without the other. */
export function standsFor(scene: WasmScene, p: Pick): Set<string> {
  if (p.seeds.length === 0) return new Set(p.chain.edges.map(String))
  const out = new Set<string>()
  for (const seed of p.seeds) {
    if (out.has(String(seed))) continue
    const chain = p.seeds.length === 1 ? p.chain : pickedChain(scene, p.object, seed)
    for (const e of stretchOf(scene, p.object, chain, seed)) out.add(String(e))
  }
  return out
}

function sameEdges(a: readonly bigint[], b: readonly bigint[]): boolean {
  if (a.length !== b.length) return false
  const s = new Set(a)
  return b.every((e) => s.has(e))
}

/** The size a pick's chain is chosen by: the size asked, or a radius point's
 *  where that is larger. Grips are in the object's own units, the rest world
 *  meters. Null for a profile with no size. */
export function sizeWanted(sized: Sized, grips: GripState, scale: number): number | null {
  const size = sizeOf(sized)
  return size === null ? null : Math.max(size, ...grips.handles.map((h) => h.radius * scale))
}

function choose(cands: Candidate[], size: number | null): Candidate {
  if (size === null) return cands[0]
  return cands.find((c) => c.max === undefined || c.max >= size * (1 - SIZE_REL)) ?? cands[cands.length - 1]
}

interface Seeded {
  /** The seed's whole tangent chain. */
  whole: ChainInfo
  cands: Candidate[]
}

interface Built {
  plan: Plan
  /** Every size at which what the plan blends changes. */
  limits: number[]
}

/** `sized` scaled to the nominal size; as it is for a profile with none. */
function nominalOf(sized: Sized): Sized {
  const size = sizeOf(sized)
  return size === null || !(size > 0) ? sized : scaledSized(sized, NOMINAL_SIZE / size)
}

/** The edges of `picks`, each once, in the order picked. */
function edgesOf(picks: readonly Pick[]): bigint[] {
  return [...new Set(picks.flatMap((p) => p.chain.edges))]
}

/** `p` taking the whole smooth run it is part of, as with propagation on. */
function wholeRun(p: Pick): Pick {
  if (p.run === undefined) return p
  const { run, ...rest } = p
  return { ...rest, chain: run.chain, seeds: [run.edge], exact: false }
}

/** The pick `picks` sends, as part of a key an answer is kept under. */
function pickKey(picks: readonly Pick[]): string {
  return JSON.stringify(blendPickOf(picks) ?? null)
}

/** The face a commit of `picks` names as the blend's side: the last one's,
 *  as `PickStage.buildSolidTarget` takes it. */
function sideFace(picks: readonly Pick[]): bigint | null {
  return picks[picks.length - 1].hitFace
}

/** What `ChainPlans.builds` keeps its answer under. A custom profile's
 *  answer depends on the face pointed at. The probe's chamfer is even and
 *  names none. */
function buildKey(picks: readonly Pick[], edges: bigint[], profile: FilletProfile): string {
  const p = picks[0]
  return `${p.object}|${p.frame.instance ?? ''}|${p.frame.scale}|${edges.join(',')}|${pickKey(picks)}|${profile.kind}|${profile.kind === 'shape' ? `${profile.id}|${sideFace(picks) ?? ''}` : ''}`
}

export class ChainPlans {
  private candidates = new Map<string, Candidate[]>()
  private plans = new Map<string, Built>()
  private buildable = new Map<string, boolean>()
  private sharp = new Map<bigint, number>()
  private takenAt = ''

  constructor(
    private readonly scene: WasmScene,
    /** The document state the answers belong to. */
    private readonly historyToken: () => string,
  ) {}

  /** Drops every answer once the document has changed. */
  private refresh(): void {
    const now = this.historyToken()
    if (now === this.takenAt) return
    this.candidates.clear()
    this.plans.clear()
    this.buildable.clear()
    this.sharp.clear()
    this.takenAt = now
  }

  /** Whether blending exactly the edges of `picks` (one object's) with
   *  `profile` builds at some size. */
  private builds(picks: readonly Pick[], profile: FilletProfile): boolean {
    const p = picks[0]
    const edges = edgesOf(picks)
    const key = buildKey(picks, edges, profile)
    let known = this.buildable.get(key)
    if (known !== undefined) return known
    // Only the facet count reads the angle, and no refusal turns on it.
    const target: SpecTarget = { edges, picks, frame: p.frame, primaryFace: sideFace(picks), anchor: { theta: Math.PI / 2, faceA: 0n } }
    known = PROBE_SIZES.some((size) => {
      const r = resolve({ kind: 'solid', anchor: target.anchor } as SolidTarget, { src: 'handle', size }, profile)
      if ('error' in r) return false
      const json = specJson(target, r.sized, profile, 1 / p.frame.scale, null)
      // The quick preview first; a swept edge may build only as its commit
      // makes it, which the typed one follows.
      for (const ask of ['blend_preview', 'blend_preview_typed'] as const) {
        try {
          this.scene[ask](p.object, json).free()
          return true
        } catch {
          // Refused.
        }
      }
      return false
    })
    this.buildable.set(key, known)
    return known
  }

  /** `widenPicks` of the one pick `p` where the answers kept already tell it,
   *  asking the kernel nothing; null where they do not. */
  knownWidening(p: Pick, profile: FilletProfile): Pick | null {
    if (p.run === undefined) return p
    this.refresh()
    const part = this.buildable.get(buildKey([p], edgesOf([p]), profile))
    if (part !== false) return part === true ? p : null
    const whole = wholeRun(p)
    const run = this.buildable.get(buildKey([whole], edgesOf([whole]), profile))
    return run === undefined ? null : run ? whole : p
  }

  /** How many sharp edges `object` has. */
  sharpEdgeCount(object: bigint): number {
    this.refresh()
    let n = this.sharp.get(object)
    if (n === undefined) {
      n = this.scene.object_sharp_edges(object).length
      this.sharp.set(object, n)
    }
    return n
  }

  /** The picks of one object as `profile` takes them: as picked where that
   *  builds; else with each part of a smooth run that cannot be blended alone
   *  (or, if that is not enough, every part) taking its whole run. The same
   *  array where nothing widens. */
  widenPicks(picks: Pick[], profile: FilletProfile): Pick[] {
    if (!picks.some((p) => p.run !== undefined)) return picks
    this.refresh()
    const ok = (ps: Pick[]): boolean => this.builds(ps, profile)
    if (ok(picks)) return picks
    const alone = picks.map((p) => (p.run !== undefined && !ok([p]) && ok([wholeRun(p)]) ? wholeRun(p) : p))
    const changed = alone.some((p, i) => p !== picks[i])
    if (changed && ok(alone)) return alone
    const all = picks.map(wholeRun)
    if (ok(all)) return all
    // Nothing builds: blending the picks as they are names why.
    return changed ? alone : picks
  }

  /** `t` with its picks as `profile` takes them (see `widenPicks`). */
  widen(t: SolidTarget, profile: FilletProfile): SolidTarget {
    const picks = this.widenPicks(t.picks, profile)
    if (picks === t.picks) return t
    const chains = new Map(picks.map((p) => [p.chain.edges.join(','), p.chain]))
    return { ...t, picks, edges: edgesOf(picks), chains: [...chains.values()] }
  }

  /** The plan for `t` under `profile`; `sized` supplies the proportions and
   *  the facet count, `wanted` the size the plan will be viewed at (see
   *  `sizeWanted`). */
  plan(asPicked: SolidTarget, sized: Sized, profile: FilletProfile, wanted: number | null): Plan {
    this.refresh()
    const t = this.widen(asPicked, profile)
    const nominal = nominalOf(sized)
    // Limits are searched with a small size's facets, once for all sizes,
    // except where a limit is too close to the size wanted to trust that.
    const rough = this.planWith(t, sized, profile, null)
    if (wanted === null || this.facets(t, nominal, profile, sized) === this.facets(t, nominal, profile, nominal)) return rough.plan
    if (!rough.limits.some((m) => Math.abs(m - wanted) <= FACET_BAND * wanted)) return rough.plan
    return this.planWith(t, sized, profile, sized).plan
  }

  private facets(t: SolidTarget, sized: Sized, profile: FilletProfile, facetsFor: Sized): number | '' {
    return facetsOf(specJson(t, sized, profile, 1, null, facetsFor))
  }

  /** The kept plan with limits searched at the facet count of `facetsFor`;
   *  null for the nominal size's. */
  private planWith(t: SolidTarget, sized: Sized, profile: FilletProfile, facetsFor: Sized | null): Built {
    const nominal = nominalOf(sized)
    const count = this.facets(t, nominal, profile, facetsFor ?? nominal)
    const profileKey = `${profile.kind}|${limitKey(t, sized, profile)}|${facetsFor === null ? '' : count}`
    const picks = `${t.picks.map((p) => `${p.seeds.join(',')}/${p.chain.edges.join(',')}`).join(';')}|${pickKey(t.picks)}`
    const key = `${t.object}|${t.frame.instance ?? ''}|${t.frame.scale}|${t.anchorEdge}|${picks}|${profileKey}`
    let built = this.plans.get(key)
    if (built === undefined) {
      built = this.build(t, sized, profile, profileKey, facetsFor)
      this.plans.set(key, built)
    }
    return built
  }

  private build(t: SolidTarget, sized: Sized, profile: FilletProfile, profileKey: string, facetsFor: Sized | null): Built {
    const asPicked: Plan = { cap: null, view: () => t }
    const seeds: Seeded[] = []
    const done = new Set<bigint>()
    for (const p of t.picks) {
      for (const seed of p.seeds) {
        // Seeds on one stretch of a chain are offered the same chains.
        if (done.has(seed)) continue
        const whole = p.seeds.length === 1 ? p.chain : pickedChain(this.scene, t.object, seed)
        if (!onBlendEnd(this.scene, t.object, seed)) for (const e of stretchOf(this.scene, t.object, whole, seed)) done.add(e)
        seeds.push({ whole, cands: this.candidatesFor(t, seed, whole, sized, profile, profileKey, facetsFor) })
      }
    }
    if (seeds.length === 0) return { plan: asPicked, limits: [] }
    const limits = seeds.flatMap((s) => s.cands.flatMap((c) => (c.max === undefined ? [] : [c.max])))
    const built = (plan: Plan): Built => ({ plan, limits: plan.cap === null ? limits : [...limits, plan.cap] })
    const narrows = seeds.some((s) => s.cands.length > 1 || !sameEdges(s.cands[0].chain.edges, s.whole.edges))
    const alone = t.picks.length === 1 && t.picks[0].seeds.length === 1
    if (alone) {
      const { cands } = seeds[0]
      const cap = cands[cands.length - 1].max ?? null
      if (!narrows) return built({ cap, view: () => t })
      const views = new Map<Candidate, SolidTarget>()
      return built({
        cap,
        view: (size) => {
          const c = choose(cands, size === null || cap === null ? size : Math.min(size, cap))
          if (sameEdges(c.chain.edges, t.edges)) return t
          let v = views.get(c)
          if (v === undefined) {
            v = { ...t, edges: c.chain.edges, chains: [c.chain] }
            views.set(c, v)
          }
          return v
        },
      })
    }
    if (!narrows) return built(asPicked)
    const union = this.unionOf(t, seeds)
    const cap = this.unionLimit(t, seeds, union, sized, profile, facetsFor)
    return built({ cap, view: (size) => union(size === null || cap === null ? size : Math.min(size, cap)) })
  }

  /** The kernel's chains for a click on `seed`, kept per edge and profile. */
  private candidatesFor(
    t: SolidTarget,
    seed: bigint,
    whole: ChainInfo,
    sized: Sized,
    profile: FilletProfile,
    profileKey: string,
    facetsFor: Sized | null,
  ): Candidate[] {
    const key = `${t.object}|${t.frame.instance ?? ''}|${t.frame.scale}|${seed}|${pickKey(t.picks)}|${profileKey}`
    const known = this.candidates.get(key)
    if (known !== undefined) return known
    const nominal = nominalOf(sized)
    let out: Candidate[] = []
    try {
      // World meters with an instance; the object's own without one.
      const k = kernelLength(t.frame)
      const answers = this.scene.pick_candidates(
        t.object,
        throughInstance(t.frame),
        seed,
        true,
        specJson(t, nominal, profile, k, null, facetsFor ?? nominal),
      )
      out = answers.map((a) => {
        try {
          const max = a.max()
          return { chain: readChain(a.chain()), max: max === undefined ? max : max / k }
        } finally {
          a.free()
        }
      })
    } catch {
      // A profile or object the query refuses: the pick stays as it is, and
      // blending it names why.
    }
    if (out.length === 0) out = [{ chain: whole, max: undefined }]
    this.candidates.set(key, out)
    return out
  }

  /** The target with every seed's chosen chain at a size, united. */
  private unionOf(t: SolidTarget, seeds: Seeded[]): (size: number | null) => SolidTarget {
    const segmentOf = new Map<bigint, Float32Array>()
    const keepSegments = (c: ChainInfo): void => {
      c.edges.forEach((e, i) => segmentOf.set(e, c.segments.subarray(i * 6, i * 6 + 6)))
    }
    for (const c of t.chains) keepSegments(c)
    for (const s of seeds) for (const c of s.cands) keepSegments(c.chain)
    // Edges no offered chain covers stay whatever the size: a pick made with
    // propagation off, or a face loop edge outside every seed's chain.
    const offered = new Set(seeds.flatMap((s) => s.whole.edges))
    const fixed = new Set<bigint>()
    for (const p of t.picks) {
      for (const e of p.chain.edges) if (p.seeds.length === 0 || !offered.has(e)) fixed.add(e)
    }
    const views = new Map<string, SolidTarget>()
    return (size) => {
      const set = new Set(fixed)
      for (const s of seeds) for (const e of choose(s.cands, size).chain.edges) set.add(e)
      // In the order picked, then as offered.
      const edges = t.edges.filter((e) => set.delete(e))
      edges.push(...set)
      // Two picks along one chain list its edges twice: such a target is
      // drawn from the united list instead.
      if (sameEdges(edges, t.edges) && t.chains.reduce((n, c) => n + c.edges.length, 0) === edges.length) return t
      const key = edges.join(',')
      let v = views.get(key)
      if (v === undefined) {
        const segments = new Float32Array(edges.length * 6)
        edges.forEach((e, i) => segments.set(segmentOf.get(e) ?? [], i * 6))
        v = { ...t, edges, chains: [{ ...t.chains[0], edges, segments, closed: false }] }
        views.set(key, v)
      }
      return v
    }
  }

  /** The largest size up to which the united chains build without a gap, or
   *  null where even the smallest range does not (blending then names why).
   *  The union changes only at a chain's own limit, so each range between
   *  those limits is searched in turn. */
  private unionLimit(
    t: SolidTarget,
    seeds: Seeded[],
    union: (size: number) => SolidTarget,
    sized: Sized,
    profile: FilletProfile,
    facetsFor: Sized | null,
  ): number | null {
    const size0 = sizeOf(sized)
    if (size0 === null || !(size0 > 0)) return null
    const k = 1 / t.frame.scale
    const largest = (v: SolidTarget, asked: number): number | null => {
      try {
        const probe = scaledSized(sized, asked / size0)
        const json = specJson(v, probe, profile, k, null, facetsFor ?? probe)
        return this.scene.max_blend_size(t.object, json) * t.frame.scale
      } catch {
        return null
      }
    }
    const limits = [...new Set(seeds.flatMap((s) => s.cands.flatMap((c) => (c.max === undefined ? [] : [c.max]))))].sort(
      (a, b) => a - b,
    )
    let reach = 0
    let below = 0
    for (const top of limits) {
      const v = union(top)
      let found = largest(v, top)
      if (found === null && below > 0) {
        // Refused outright at the top of the range: smaller sizes in it may
        // still build.
        let lo = below
        let hi = top
        for (let i = 0; i < UNION_PROBES; i++) {
          const mid = 0.5 * (lo + hi)
          const got = largest(v, mid)
          if (got !== null && got >= mid * (1 - REACHES_REL)) lo = mid
          else hi = mid
        }
        found = lo
      }
      if (found === null || found <= below * (1 + REACHES_REL)) break
      reach = Math.min(found, top)
      if (found < top * (1 - REACHES_REL)) break
      below = top
    }
    return reach > 0 ? reach : null
  }
}
