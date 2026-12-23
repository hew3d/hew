/* oxlint-disable lingui/no-unlocalized-strings -- a developer script, not UI text */
// Generator for followMeCornerOracle.json (see the header of
// app/src/tools/followMeCornerOracle.test.ts for the three-step regeneration command).
// Deterministic: a fixed-seed generator of closed-path corner placements (a
// plain straight meeting a plain or a curve-attributed neighbor; profile
// plane square to the straight, through the vertex, ring straddling it by
// varying amounts).
//   node app/scripts/followMeCornerOracleGen.mjs cases > cases.json
//   node app/scripts/followMeCornerOracleGen.mjs merge cases.json kernel.json > followMeCornerOracle.json
import { readFileSync } from 'node:fs'

let seed = 987654
const rnd = ()         => { seed = (seed * 1664525 + 1013904223) % 4294967296; return seed / 4294967296 }
const pick =     (a     )    => a[Math.floor(rnd() * a.length)]
const R = (a        , b        )         => a + (b - a) * rnd()
const sub = (a      , b      )       => [a[0]-b[0], a[1]-b[1], a[2]-b[2]]
const add = (a      , b      )       => [a[0]+b[0], a[1]+b[1], a[2]+b[2]]
const mul = (a      , k        )       => [a[0]*k, a[1]*k, a[2]*k]
const dot = (a      , b      )         => a[0]*b[0]+a[1]*b[1]+a[2]*b[2]
const crs = (a      , b      )       => [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]]
const nrm = (a      )       => { const l = Math.hypot(...a); return [a[0]/l, a[1]/l, a[2]/l] }

const poly = (name        , pts        , closed         )    => ({ name, pts, curves: Array(closed ? pts.length : pts.length - 1).fill(null), closed })

function arc(c      , r        , a0        , a1        , n        )         {
  const o         = []
  for (let i = 0; i <= n; i++) { const t = a0 + (a1 - a0) * i / n; o.push([c[0] + r*Math.cos(t), c[1] + r*Math.sin(t), 0]) }
  return o
}
function stadium(L        , r        , n        )    {
  const pts         = []; const curves       = []
  const rc       = [L, r, 0], lc       = [0, r, 0]
  pts.push([0, 0, 0]) // bottom straight 0 -> L
  curves.push(null)
  const a1 = arc(rc, r, -Math.PI/2, Math.PI/2, n)
  for (let i = 0; i <= n; i++) { pts.push(a1[i]); curves.push(i < n ? { c: rc, r } : null) }
  // top straight L,2r -> 0,2r : last arc pt is (L,2r)
  const a2 = arc(lc, r, Math.PI/2, 3*Math.PI/2, n)
  for (let i = 0; i < n; i++) { pts.push(a2[i]); curves.push({ c: lc, r }) }
  // pts: [0,0],[arc right ... (L,2r)] , arc left from (0,2r) .. to before (0,0)
  // fix curves: segment k runs pts[k]->pts[k+1]
  const cs       = []
  const m = pts.length
  for (let k = 0; k < m; k++) {
    const a = pts[k], b = pts[(k+1)%m]
    const mid       = [(a[0]+b[0])/2, (a[1]+b[1])/2, 0]
    const dr = Math.hypot(mid[0]-L, mid[1]-r), dl = Math.hypot(mid[0], mid[1]-r)
    // on right arc if mid within 0.2% of radius from rc and x >= L-1e-9
    if (Math.abs(dr - r*Math.cos(Math.PI/(2*n))) < 0.02*r && mid[0] >= L - 1e-9 && b[0] >= L - 1e-9 && a[0] >= L - 1e-9) cs.push({ c: rc, r })
    else if (Math.abs(dl - r*Math.cos(Math.PI/(2*n))) < 0.02*r && a[0] <= 1e-9 && b[0] <= 1e-9) cs.push({ c: lc, r })
    else cs.push(null)
  }
  return { name: 'stadium', pts, curves: cs, closed: true }
}
function dshape(r        , ang        , n        )    {
  const pts = arc([0,0,0], r, 0, ang, n)
  return { name: 'D', pts, curves: [...Array(n).fill({ c: [0,0,0]        , r }), null], closed: true }
}
function roundedRect(W        , H        , r        , n        )    {
  // 4 straights, 4 corner arcs
  const cs         = [[W-r, r, 0],[W-r, H-r, 0],[r, H-r, 0],[r, r, 0]]
  const starts = [-Math.PI/2, 0, Math.PI/2, Math.PI]
  const pts         = []; const curves       = []
  for (let q = 0; q < 4; q++) {
    const a = arc(cs[q], r, starts[q], starts[q] + Math.PI/2, n)
    for (let i = 0; i <= n; i++) { pts.push(a[i]); curves.push(i < n ? { c: cs[q], r } : null) }
  }
  return { name: 'roundRect', pts, curves, closed: true }
}

function rectRing(anchor      , normal      , e0      , lo        , hi        , wz        )         {
  const e = nrm(sub(e0, mul(normal, dot(e0, normal))))
  const w = nrm(crs(normal, e))
  // ccw about normal: (e,w) with cross(e,w)=normal
  const A = (a        , b        )       => add(anchor, add(mul(e, a), mul(w, b)))
  return [A(lo, -wz), A(hi, -wz), A(hi, wz), A(lo, wz)]
}
let lastPerturb = 0
const perturb = (n      )       => {
  const e = pick([0, 0, 1e-12, 1e-10, 1e-8, 1e-5])
  lastPerturb = e
  if (e === 0) return n
  const t = nrm(crs(n, Math.abs(n[2]) < 0.9 ? [0,0,1] : [1,0,0]))
  return nrm(add(n, mul(t, e)))
}

function cases()         {
  const out         = []
  const closedPaths      = []
  for (let i = 0; i < 2; i++) {
    const W = R(3, 9), H = R(2, 6)
    closedPaths.push(poly('rect', [[0,0,0],[W,0,0],[W,H,0],[0,H,0]], true))
    closedPaths.push(poly('tri', [[0,0,0],[W,0,0],[W*R(0.2,0.9),H,0]], true))
    closedPaths.push(poly('Lshape', [[0,0,0],[W,0,0],[W,H,0],[W*0.5,H,0],[W*0.5,H*2,0],[0,H*2,0]], true))
    closedPaths.push(poly('skew3D', [[0,0,0],[W,0,0],[W,H,H*0.5],[0,H,H*0.5]], true))
    closedPaths.push(poly('hex3D', [[0,0,0],[W,0,0],[W+H*0.5,H*0.6,1],[W,H,2],[0,H,2],[-H*0.5,H*0.6,1]], true))
    closedPaths.push(dshape(R(1.5, 4), R(1.5, 2.6), 12))
    closedPaths.push(stadium(R(2, 5), R(0.8, 2), 8))
    closedPaths.push(roundedRect(R(5, 8), R(4, 6), R(0.5, 1.5), 6))
  }
  for (const p of closedPaths) {
    const m = p.pts.length
    for (let j = 0; j < m; j++) {
      for (const flank of ['next', 'prev']         ) {
        const sq = flank === 'next' ? j : (j + m - 1) % m
        if (p.curves[sq] !== null) continue
        const other = flank === 'next' ? (j + m - 1) % m : j
        const sa = p.pts[sq], sb = p.pts[(sq+1)%m]
        const dir = nrm(sub(sb, sa))
        const normal0 = pick([dir, mul(dir, -1)])
        const vtx = p.pts[j]
        const od = nrm(sub(p.pts[(other+1)%m], p.pts[other]))
        const dIn = flank === 'next' ? od : mul(od, -1)
        const proj = sub(dIn, mul(normal0, dot(dIn, normal0)))
        if (Math.hypot(...proj) < 1e-6) continue
        const e = nrm(proj)
        for (let t = 0; t < 7; t++) {
          const lo = pick([-1e-9, -1e-6, -1e-5, -5e-5, -2e-4, -0.003, -0.02, -0.2, -0.6])
          const hi = pick([-0.3, -0.02, -1e-4, -1e-5, 0, 1e-9, 1e-5, 1e-4, 5e-4, 0.02, 0.2, 0.6])
          if (hi <= lo) continue
          const off = pick([0, 0, 0, 1e-10, -1e-10, 1e-7, 1e-5, -1e-5, 1e-3])
          const normal = perturb(normal0)
          const tilt = lastPerturb
          const anchor = add(vtx, mul(normal0, off))
          const ring = rectRing(anchor, normal, e, lo, hi, pick([0.03, 0.2]))
          out.push({ id: out.length, tag: `${p.name}/${flank}`, pts: p.pts, curves: p.curves, ring, normal, nostops: true, lo, hi, off, tilt, otherCurved: p.curves[other] !== null })
        }
      }
    }
  }
  return out
}

const [mode, ...args] = process.argv.slice(2)
if (mode === 'cases') {
  process.stdout.write(JSON.stringify(cases()))
} else if (mode === 'merge') {
  const cs         = JSON.parse(readFileSync(args[0], 'utf8'))
  const ks                                 = JSON.parse(readFileSync(args[1], 'utf8'))
  const full = new Map(ks.map((k) => [k.id, k.full]))
  // Keep: every case that touches a curve-attributed joint, every case in the
  // decisive overhang class, and an even stride of the rest, so that the
  // fixture holds a few hundred cases with well over 100 kernel refusals.
  const keep = (c      , i        )          =>
    c.otherCurved || c.curves.some((x) => x !== null) && i % 3 === 0 || i % 4 === 0 ||
    (c.lo < -2e-4 && c.hi > 2e-4 && c.tilt <= 1e-10 && Math.abs(c.off) <= 1e-10)
  // The decisive overhang class: plane exact and through the vertex, ring
  // straddling it by more than 2e-4 each side. Left OUT, as known gaps: a
  // joint where the flank across the corner is curve-attributed (the kernel
  // carries the profile off a tangent joint; telling those from the wrongly
  // red ones needs the carried sweep), and a path that crosses the plane
  // again in a segment interior (the kernel's advance check can refuse
  // there, which the verdict does not mirror).
  const interiorCrossing = (c      )          => {
    const n = c.normal, o = c.ring[0]
    const sd = c.pts.map((p) => dot(sub(p, o), n))
    return sd.some((a, k) => {
      const b = sd[(k + 1) % sd.length]
      return a * b < 0 && Math.abs(a) > 1e-9 && Math.abs(b) > 1e-9
    })
  }
  const inClass = (c      )          =>
    c.lo < -2e-4 && c.hi > 2e-4 && c.tilt <= 1e-10 && Math.abs(c.off) <= 1e-10 && !c.otherCurved && !interiorCrossing(c)
  const paths                                            = []
  const key = (c      ) => JSON.stringify([c.pts, c.curves])
  const idx = new Map                ()
  const rows = cs.filter(keep).map((c) => {
    const k = key(c)
    if (!idx.has(k)) { idx.set(k, paths.length); paths.push({ pts: c.pts, curves: c.curves }) }
    const kernel = full.get(c.id)
    return { id: c.id, tag: c.tag, path: idx.get(k) , ring: c.ring, normal: c.normal, overhangClass: inClass(c), kernel: kernel === 'ok' ? 'ok' : 'refused', kernelError: kernel === 'ok' ? null : kernel }
  })
  process.stdout.write(JSON.stringify({ paths, cases: rows }))
}
