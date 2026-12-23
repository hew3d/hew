/**
 * Corner oracle for the start verdict: `evaluateStart` against the kernel's
 * own full-sweep outcome on closed-path corner placements.
 *
 * Fixture `fixtures/followMeCornerOracle.json` (about 110 KB, 305 placements,
 * 181 of which the kernel refuses) is produced by the real kernel. Each case
 * is a closed path (a plain straight meeting a plain or a curve-attributed
 * neighbor), a profile ring and its plane (square to the straight), and the
 * kernel's `Object::from_follow_me_with` full-sweep outcome (`ok` or
 * `refused`, with the kernel's error name). To regenerate, from the repo root
 * (each step through the slot when on the shared machine):
 *
 *   node app/scripts/followMeCornerOracleGen.mjs cases > /tmp/cases.json
 *   cargo run --release -q -p kernel --example follow_me_corner_oracle -- /tmp/cases.json > /tmp/kernel.json
 *   node app/scripts/followMeCornerOracleGen.mjs merge /tmp/cases.json /tmp/kernel.json > app/src/tools/fixtures/followMeCornerOracle.json
 *
 * Scope: the FULL sweep only. A partial stop is judged by the kernel too (a
 * stop short of the wedge usually commits) and is not part of this oracle; a
 * gate keyed to the verdict must let forward partial stops through.
 *
 * Two directions are asserted:
 *  - soundness (all cases): a red verdict (any reason) means the kernel
 *    refuses the full sweep. A red the kernel would build is a wrong red.
 *  - completeness (the `overhangClass` cases: plane exact and through the
 *    vertex, ring straddling it by more than 2e-4 on both sides, the flank
 *    across the corner plain, and no interior crossing of the plane elsewhere
 *    on the path): the verdict is `corner-overhang` for every row the kernel
 *    refuses (the class holds no kernel-ok row, so the test cannot catch a
 *    wrong red; that is the soundness test's job). The two excluded kinds are pinned as known gaps below. Outside that class
 *    the verdict is allowed to stay silent (the kernel refuses for many
 *    reasons the hover cannot see), so "iff" is only claimed there.
 */
import { describe, it, expect } from 'vitest'
import { evaluateStart, type PathPolyline, type PathSegment, type Vec3 } from './followMeStart'
import fixture from './fixtures/followMeCornerOracle.json'

interface Curve { c: Vec3; r: number }
interface Row {
  id: number
  tag: string
  path: number
  ring: Vec3[]
  normal: Vec3
  overhangClass: boolean
  kernel: 'ok' | 'refused'
  kernelError: string | null
}
const paths = fixture.paths as unknown as { pts: Vec3[]; curves: (Curve | null)[] }[]
const rows = fixture.cases as unknown as Row[]

function polyline(pts: Vec3[], curves: (Curve | null)[]): PathPolyline {
  const segments: PathSegment[] = pts.map((a, k) => ({
    a,
    b: pts[(k + 1) % pts.length],
    curve: curves[k] === null ? null : { center: curves[k]!.c, radius: curves[k]!.r },
  }))
  return { segments, closed: true, exact: true } as PathPolyline
}
const verdictOf = (pts: Vec3[], curves: (Curve | null)[], ring: Vec3[], normal: Vec3) =>
  evaluateStart(polyline(pts, curves), { point: ring[0], normal }, ring)
const isRed = (v: { kind: string }) => v.kind === 'refused'

describe('start verdict vs the kernel: closed-path corners (oracle)', () => {
  it('the fixture holds a few hundred placements, over 100 of them refused by the kernel', () => {
    expect(rows.length).toBeGreaterThanOrEqual(200)
    expect(rows.filter((r) => r.kernel === 'refused').length).toBeGreaterThanOrEqual(100)
    expect(rows.some((r) => r.overhangClass)).toBe(true)
  })

  // The six placements RED-RECON found: a plain straight meeting a
  // curve-attributed segment, plane square to the straight and through the
  // joint, profile straddling it. The kernel sweeps them (carry_off_tangent_
  // joint), so the verdict must not be red.
  describe('the six counterexamples: the kernel commits, so no red', () => {
    for (const id of [261, 274, 286, 568, 635]) {
      it(`generated case ${id}`, () => {
        const r = rows.find((x) => x.id === id)!
        expect(r.kernel).toBe('ok')
        const p = paths[r.path]
        const v = verdictOf(p.pts, p.curves, r.ring, r.normal)
        expect(v, `${r.tag}`).not.toMatchObject({ kind: 'refused' })
      })
    }

    it('D path, profile on the chord end (probe batch 1, case 365)', () => {
      const r = 2.788300351239741
      const n = 12
      const pts: Vec3[] = []
      for (let i = 0; i <= n; i++) {
        const t = (2 * Math.PI / 3) * i / n
        pts.push([r * Math.cos(t), r * Math.sin(t), 0])
      }
      const curves: (Curve | null)[] = [...Array(n).fill({ c: [0, 0, 0], r }), null]
      const ring: Vec3[] = [
        [2.763300350806728, -0.043301269939221926, -0.4],
        [2.8133003516727535, 0.043301269939221926, -0.4],
        [2.8133003516727535, 0.043301269939221926, 0.4],
        [2.763300350806728, -0.043301269939221926, 0.4],
      ]
      const normal: Vec3 = [0.8660253987844384, -0.5000000086602541, 0]
      // Kernel `Object::from_follow_me_with` full sweep: ok (recorded in
      // RED-RECON.md; this placement is not in the generated fixture).
      expect(verdictOf(pts, curves, ring, normal)).not.toMatchObject({ kind: 'refused' })
    })
  })

  it('soundness: a red verdict never sits on a placement the kernel builds', () => {
    const wrong = rows
      .filter((r) => r.kernel === 'ok')
      .filter((r) => {
        const p = paths[r.path]
        return isRed(verdictOf(p.pts, p.curves, r.ring, r.normal))
      })
      .map((r) => r.id)
    expect(wrong).toEqual([])
  })

  it('overhang class: the verdict is red (corner-overhang) for every row the kernel refuses', () => {
    const bad: { id: number; kernel: string; verdict: string }[] = []
    for (const r of rows.filter((x) => x.overhangClass)) {
      const p = paths[r.path]
      const v = verdictOf(p.pts, p.curves, r.ring, r.normal)
      const red = v.kind === 'refused' && v.reason === 'corner-overhang'
      if (red !== (r.kernel === 'refused')) {
        bad.push({ id: r.id, kernel: r.kernel, verdict: JSON.stringify(v) })
      }
    }
    expect(bad).toEqual([])
  })

  // Known gaps, pinned so a later fix flips them deliberately (and then the
  // corner-overhang gate can be turned on): the verdict says ok and the kernel
  // refuses the full sweep.
  //  - 109, 110, 113: L-shape reflex vertex; the plane crosses another
  //    segment's interior far from the ring, the verdict takes that for a
  //    legal seam, and the kernel's advance check then refuses (PathTooTight).
  //  - 251: D path, a tangent-joint carry the kernel refuses (PathTooTight)
  //    but that cannot be told apart from the six wrongly-red carries without
  //    simulating the carried sweep, so the verdict stays silent.
  it('known gaps: ids 109, 110, 113 and 251 read not-red while the kernel refuses', () => {
    for (const id of [109, 110, 113, 251]) {
      const r = rows.find((x) => x.id === id)!
      expect(r.kernel, `${id} kernel`).toBe('refused')
      expect(r.overhangClass, `${id} class`).toBe(false)
      const p = paths[r.path]
      const v = verdictOf(p.pts, p.curves, r.ring, r.normal)
      expect(isRed(v), `${id} verdict ${JSON.stringify(v)}`).toBe(false)
    }
  })

  // A placement that does NOT meet the kernel's carry_off_tangent_joint
  // preconditions (a plain straight within 1 - NORMAL_DIRECTION of square to
  // the plane, the joint within POINT_MERGE of it) is no carry: the kernel
  // does not slide the profile and refuses it, so a red is TRUE here. Built
  // from generated rows 261 and 568 (the kernel builds them as generated) by
  // tilting the plane about the joint, or shifting the ring along the normal
  // by less than the app's 1e-4 slop but more than 1e-9. Kernel full-sweep
  // outcomes, probed with the oracle example: every row below is refused
  // (PathTooTight or PathDetachedFromProfile). The carried-joint branch must
  // not turn these into "unknown": it applies only when the kernel's own
  // preconditions hold.
  describe('not a carry: the kernel refuses, so corner-overhang stays red', () => {
    const dotv = (a: Vec3, b: Vec3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    function perturbed(id: number, how: { tilt?: number; shift?: number }) {
      const r = rows.find((x) => x.id === id)!
      const p = paths[r.path]
      let ring = r.ring
      let normal = r.normal
      if (how.shift !== undefined) {
        ring = ring.map((q) => [0, 1, 2].map((i) => q[i] + how.shift! * normal[i]) as unknown as Vec3)
      }
      if (how.tilt !== undefined) {
        const sd = p.pts.map((q) => Math.abs(dotv([q[0] - r.ring[0][0], q[1] - r.ring[0][1], q[2] - r.ring[0][2]], r.normal)))
        const v = p.pts[sd.indexOf(Math.min(...sd))]
        const c = Math.cos(how.tilt)
        const s = Math.sin(how.tilt)
        ring = ring.map((q) => {
          const d = [q[0] - v[0], q[1] - v[1], q[2] - v[2]]
          return [v[0] + c * d[0] - s * d[1], v[1] + s * d[0] + c * d[1], v[2] + d[2]] as Vec3
        })
        normal = [c * normal[0] - s * normal[1], s * normal[0] + c * normal[1], normal[2]]
      }
      return verdictOf(p.pts, p.curves, ring, normal)
    }
    const cases: [string, number, { tilt?: number; shift?: number }][] = [
      ['261 tilted 2e-3 (kernel PathTooTight)', 261, { tilt: 2e-3 }],
      ['261 tilted 2e-4 (kernel PathTooTight)', 261, { tilt: 2e-4 }],
      ['286 tilted 5e-3 (kernel PathTooTight)', 286, { tilt: 5e-3 }],
      ['568 shifted 5e-5 off the joint (kernel PathDetachedFromProfile)', 568, { shift: 5e-5 }],
      ['568 tilted 5e-3 (kernel PathDetachedFromProfile)', 568, { tilt: 5e-3 }],
    ]
    for (const [name, id, how] of cases) {
      it(name, () => {
        expect(perturbed(id, how)).toEqual({ kind: 'refused', reason: 'corner-overhang' })
      })
    }
  })
})
