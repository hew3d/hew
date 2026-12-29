/**
 * The move between two records of the same points: a plain Object or group
 * keeps no pose, so a linked paste finds how its source was moved since Copy
 * from the middles of its edges. Which edge is which is told by parts of the
 * solid known by their handles (`pairedPoints`), never by their numbering: an
 * edit can renumber a symmetric solid into its own mirror image.
 */

type Affine12 = [number, number, number, number, number, number, number, number, number, number, number, number]
type V3 = [number, number, number]

const IDENTITY: Affine12 = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
/** The kernel's making tolerance (0.01 mm), in meters. */
const MAKING = 1e-5
/** The points come from single-precision mesh buffers: their error grows
 *  with the distance from the origin. */
const F32_ERROR = 4e-7

const sub = (a: V3, b: V3): V3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const dot = (a: V3, b: V3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const cross = (a: V3, b: V3): V3 => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
const scale = (a: V3, s: number): V3 => [a[0] * s, a[1] * s, a[2] * s]

/** Rows of the inverse of the matrix with rows `a`, `b`, `c`, transposed
 *  (`M^-T`); null when singular. */
function inverseTranspose(m: V3[]): V3[] | null {
  const rows = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])]
  const det = dot(m[0], rows[0])
  return Math.abs(det) < 1e-30 ? null : rows.map((r) => scale(r, 1 / det))
}

const apply = (m: Affine12, p: V3): V3 => [
  m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
  m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
  m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
]

const points = (a: ArrayLike<number>): V3[] =>
  Array.from({ length: a.length / 3 }, (_, i) => [a[3 * i], a[3 * i + 1], a[3 * i + 2]] as V3)

const mean = (a: V3[]): V3 =>
  scale(a.reduce<V3>((s, v) => [s[0] + v[0], s[1] + v[1], s[2] + v[2]], [0, 0, 0]), 1 / a.length)

/** The middle of the points' box in x and y, and its bottom. */
function bottomCenter(a: V3[]): V3 {
  const lo: V3 = [Infinity, Infinity, Infinity]
  const hi: V3 = [-Infinity, -Infinity, -Infinity]
  for (const v of a) {
    for (let k = 0; k < 3; k++) {
      lo[k] = Math.min(lo[k], v[k])
      hi[k] = Math.max(hi[k], v[k])
    }
  }
  return [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, lo[2]]
}

/** Whether the points lie in one plane (or on a line), within `tol`. */
function isFlat(a: V3[], tol: number): boolean {
  const m = mean(a)
  const c = a.map((v) => sub(v, m))
  const u = c.reduce((b, v) => (dot(v, v) > dot(b, b) ? v : b), [0, 0, 0] as V3)
  const n = c.reduce<V3>((b, v) => {
    const w = cross(u, v)
    return dot(w, w) > dot(b, b) ? w : b
  }, [0, 0, 0])
  const length = Math.hypot(...n)
  return length === 0 || c.every((v) => Math.abs(dot(v, n)) <= tol * length)
}

/** The least-squares linear part (rows) taking `p` about its mean to `q`
 *  about its mean; null for points on a line. `facing` is the way a flat
 *  shape's front looks in each. */
function linearFit(p: V3[], q: V3[], tol: number, facing?: [V3, V3]): V3[] | null {
  const pm = mean(p)
  const qm = mean(q)
  const pc = p.map((v) => sub(v, pm))
  const qc = q.map((v) => sub(v, qm))
  // Two widely spread directions, the same two points in both lists.
  const best = (measure: (v: V3) => number): number =>
    pc.reduce((b, v, i) => (measure(v) > measure(pc[b]) ? i : b), 0)
  const i = best((v) => dot(v, v))
  const j = best((v) => dot(cross(pc[i], v), cross(pc[i], v)))
  const normalOf = (a: V3[]): V3 | null => {
    const n = cross(a[i], a[j])
    const len = Math.hypot(n[0], n[1], n[2])
    const reach = Math.hypot(a[i][0], a[i][1], a[i][2])
    return len < 1e-18 ? null : scale(n, reach / len)
  }
  const pn = normalOf(pc)
  let qn = normalOf(qc)
  if (pn === null || qn === null) return null
  // A flat set of points says nothing about the direction out of it: the pair
  // of normals settles that: the shape's front goes to its front, or with
  // neither known the turn is picked over the mirror image. (A solid's points
  // settle it themselves, and a mirror would contradict the pair.)
  if (facing !== undefined && dot(pn, facing[0]) * dot(qn, facing[1]) < 0) qn = scale(qn, -1)
  const reach = Math.sqrt(dot(pc[i], pc[i]))
  const flat = pc.every((v) => Math.abs(dot(v, pn)) <= tol * reach)
  const cov: V3[] = [[0, 0, 0], [0, 0, 0], [0, 0, 0]]
  const mix: V3[] = [[0, 0, 0], [0, 0, 0], [0, 0, 0]]
  const add = (a: V3, b: V3): void => {
    for (let r = 0; r < 3; r++) {
      for (let c = 0; c < 3; c++) {
        cov[r][c] += a[r] * a[c]
        mix[r][c] += b[r] * a[c]
      }
    }
  }
  pc.forEach((v, k) => add(v, qc[k]))
  if (flat) add(pn, qn)
  // `cov` is symmetric, so its inverse transpose is its inverse.
  const inv = inverseTranspose(cov)
  if (inv === null) return null
  return mix.map((row) => [0, 1, 2].map((c) => row[0] * inv[0][c] + row[1] * inv[1][c] + row[2] * inv[2][c]) as V3)
}

/** The turn (or mirror) nearest `m`: the unit matrix averaged with its
 *  inverse transpose until the two agree. Null when singular. */
function nearestTurn(m: V3[]): V3[] | null {
  const size = Math.cbrt(Math.abs(dot(m[0], cross(m[1], m[2]))))
  if (!(size > 1e-12)) return null
  let out = m.map((row) => scale(row, 1 / size))
  for (let step = 0; step < 30; step++) {
    const other = inverseTranspose(out)
    if (other === null) return null
    out = out.map((row, r) => scale([row[0] + other[r][0], row[1] + other[r][1], row[2] + other[r][2]], 0.5))
  }
  return out.map((row) => row.map((v) => (Math.abs(v - Math.round(v)) < 1e-6 ? Math.round(v) : v)) as V3)
}

/** `linear` with the move that takes `from` to `to`. */
const placedAt = (linear: V3[], from: V3, to: V3): Affine12 =>
  [0, 1, 2].flatMap((r) => [...linear[r], to[r] - dot(linear[r], from)]) as Affine12

const transposed = (m: V3[]): V3[] => [0, 1, 2].map((r) => [m[0][r], m[1][r], m[2][r]] as V3)

/** Eigenvalues and unit eigenvectors of a symmetric 3×3 matrix (Jacobi). */
function eigen(m: V3[]): { value: number; vector: V3 }[] {
  const a = m.map((row) => [...row])
  const v = [[1, 0, 0], [0, 1, 0], [0, 0, 1]]
  for (let sweep = 0; sweep < 20; sweep++) {
    for (const [p, q] of [[0, 1], [0, 2], [1, 2]]) {
      if (Math.abs(a[p][q]) < 1e-15) continue
      const theta = (a[q][q] - a[p][p]) / (2 * a[p][q])
      const t = (theta < 0 ? -1 : 1) / (Math.abs(theta) + Math.hypot(theta, 1))
      const c = 1 / Math.hypot(t, 1)
      const s = t * c
      const spin = (x: number[], i: number, j: number): void => {
        const [u, w] = [x[i], x[j]]
        x[i] = c * u - s * w
        x[j] = s * u + c * w
      }
      a.forEach((row) => spin(row, p, q))
      const [rowP, rowQ] = [a[p], a[q]]
      a[p] = rowP.map((u, k) => c * u - s * rowQ[k])
      a[q] = rowP.map((u, k) => s * u + c * rowQ[k])
      v.forEach((row) => spin(row, p, q))
    }
  }
  return [0, 1, 2].map((k) => ({ value: a[k][k], vector: [v[0][k], v[1][k], v[2][k]] as V3 }))
}

/** How far off (radians) a stretch may lie from a direction of the shape. */
const ALONG = 2e-3

/** The stretch along `u` and evenly across it that is nearest `stretch`; with
 *  `v`, the one along `u`, `v` (made square to `u`) and square to both. Null
 *  for `u` along `v`. */
function stretchAlong(stretch: V3[], u: V3, v?: V3): V3[] | null {
  const by = (d: V3): number => dot(d, stretch.map((row) => dot(row, d)) as V3)
  const along = by(u)
  if (v === undefined) {
    const across = (stretch[0][0] + stretch[1][1] + stretch[2][2] - along) / 2
    return [0, 1, 2].map((r) => [0, 1, 2].map((c) => (along - across) * u[r] * u[c] + (r === c ? across : 0)) as V3)
  }
  const square = sub(v, scale(u, dot(u, v)))
  const length = Math.hypot(...square)
  if (length < 0.5) return null
  const w = scale(square, 1 / length)
  const n = cross(u, w)
  const [byW, byN] = [by(w), by(n)]
  return [0, 1, 2].map((r) => [0, 1, 2].map((c) => along * u[r] * u[c] + byW * w[r] * w[c] + byN * n[r] * n[c]) as V3)
}

/** Whether the symmetric `stretch` runs along the shape's own directions
 *  `axes` or the world's: one that does puts each of the shape's points
 *  (`about` its middle) within `tol` of where `stretch` puts it. Failing that
 *  the directions decide, for `axes` read off short edges: an axis stretched
 *  unlike the other two must be one of the shape's own, and of three unlike
 *  axes two must. A shear's axes lie between them. */
function alongOwnAxes(stretch: V3[], axes: V3[], about: V3[], tol: number): boolean {
  const parts = eigen(stretch)
  const own: V3[] = [...axes, [1, 0, 0], [0, 1, 0], [0, 0, 1]]
  const near = parts.map((e) =>
    own.reduce((b, d) => (Math.abs(dot(d, e.vector)) > Math.abs(dot(b, e.vector)) ? d : b)))
  const candidates = near.flatMap((u, i) => [
    stretchAlong(stretch, u),
    ...near.filter((_, j) => j !== i).map((v) => stretchAlong(stretch, u, v)),
  ])
  const close = candidates.some((m) => m !== null && about.every((p) =>
    Math.hypot(dot(m[0], p) - dot(stretch[0], p), dot(m[1], p) - dot(stretch[1], p), dot(m[2], p) - dot(stretch[2], p)) <= tol))
  if (close) return true
  const same = Math.max(...parts.map((e) => Math.abs(e.value))) * 1e-4
  const unlike = parts.filter((e) => parts.every((o) => o === e || Math.abs(o.value - e.value) > same))
  const along = unlike.filter((e) => axes.some((d) => Math.hypot(...cross(e.vector, d)) <= ALONG))
  return unlike.length > 0 && along.length >= Math.min(unlike.length, 2)
}

/**
 * The move that puts the shape whose points are `now` back the way it was
 * when they were `then` (both flat `x, y, z` lists, point for point), or null
 * when that cannot be told.
 *
 * A shape only turned, mirrored, evenly scaled or moved goes back exactly. A
 * shape also stretched along the world axes, or along `axes` (the unit
 * directions of its edges and faces as they were `then`), keeps the stretch,
 * as a component's edits reach its copies: the turn is undone and the bottom
 * center goes back. Anything else (another shape, a part of it moved, a
 * shear) is null.
 *
 * `facing` is the way the front of the shape looks, which a flat one needs to
 * tell a mirror image from a turn over.
 */
export function moveBackBetween(
  now: ArrayLike<number>,
  then: ArrayLike<number>,
  axes: ArrayLike<number> = [],
  facing?: { now: V3; then: V3 },
): Affine12 | null {
  if (now.length !== then.length || now.length < 9 || now.length % 3 !== 0) return null
  const p = points(now)
  const q = points(then)
  let far = 1
  for (let i = 0; i < now.length; i++) far = Math.max(far, Math.abs(now[i]), Math.abs(then[i]))
  const tol = Math.max(MAKING, F32_ERROR * far)
  const fits = (m: Affine12, from: V3[], to: V3[]): boolean =>
    from.every((v, i) => {
      const d = sub(apply(m, v), to[i])
      return Math.hypot(d[0], d[1], d[2]) <= tol
    })
  // A flat shape turned over in place has its points where they were.
  const over = facing !== undefined && dot(facing.now, facing.then) < 0 && isFlat(q, tol)
  if (!over && fits(IDENTITY, p, q)) return [...IDENTITY]

  // Turned and evenly scaled: one move takes every point back.
  const back = linearFit(p, q, tol, facing && [facing.now, facing.then])
  const turn = back === null ? null : nearestTurn(back)
  if (back !== null && turn !== null) {
    let size = Math.cbrt(Math.abs(dot(back[0], cross(back[1], back[2]))))
    if (Math.abs(size - 1) < 1e-6) size = 1
    const out = placedAt(turn.map((row) => scale(row, size)), mean(p), mean(q))
    if (fits(out, p, q)) return out
  }

  // Stretched and then turned: `now = turn·S·then`, with `S` symmetric.
  const forward = linearFit(q, p, tol, facing && [facing.then, facing.now])
  if (forward === null || !fits(placedAt(forward, mean(q), mean(p)), q, p)) return null
  const unit = nearestTurn(forward)
  if (unit === null) return null
  const undo = transposed(unit)
  const columns = transposed(forward)
  const stretch = undo.map((row) => columns.map((c) => dot(row, c)) as V3)
  const even = stretch.map((row, r) => row.map((v, c) => (v + stretch[c][r]) / 2) as V3)
  const middle = mean(q)
  if (!alongOwnAxes(even, points(axes), q.map((v) => sub(v, middle)), tol)) return null
  const turned = p.map((v) => undo.map((row) => dot(row, v)) as V3)
  return placedAt(undo, [0, 0, 0], sub(bottomCenter(q), bottomCenter(turned)))
}

/** A part of a solid known by its handle, where it stood `then` and stands
 *  `now` (a point of it that moves with the solid). */
export interface KnownPart {
  now: V3
  then: V3
}

/** `points` by the cell of side `cell` each lies in. */
function cells(points: V3[], cell: number): Map<string, number[]> {
  const out = new Map<string, number[]>()
  points.forEach((p, i) => {
    const key = `${Math.floor(p[0] / cell)},${Math.floor(p[1] / cell)},${Math.floor(p[2] / cell)}`
    const at = out.get(key)
    if (at === undefined) out.set(key, [i])
    else at.push(i)
  })
  return out
}

/**
 * `now` listed in the order of `then`: `known` parts tell the move between
 * the two, and that move tells which point is which. Null when the known
 * parts do not settle one move, or the points are not the same ones moved.
 */
export function pairedPoints(now: ArrayLike<number>, then: ArrayLike<number>, known: KnownPart[]): number[] | null {
  if (now.length !== then.length || known.length < 3) return null
  const p = points(now)
  const q = points(then)
  let far = 1
  for (let i = 0; i < now.length; i++) far = Math.max(far, Math.abs(now[i]), Math.abs(then[i]))
  const tol = Math.max(MAKING, F32_ERROR * far)
  const from = known.map((k) => k.then)
  const to = known.map((k) => k.now)
  // Parts in one plane cannot tell a turn over from a mirror image: enough
  // for a shape that is flat itself, never for a solid.
  if (isFlat(from, tol) && !isFlat(q, tol)) return null
  const linear = linearFit(from, to, tol)
  if (linear === null) return null
  const move = placedAt(linear, mean(from), mean(to))
  const off = (a: V3, b: V3): number => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])
  if (from.some((v, i) => off(apply(move, v), to[i]) > 2 * tol)) return null

  // Each point of `then`, moved, has one point of `now` at it. The parts are
  // a sample, so the fit may be off by a little more at the far points; the
  // caller holds the pairs to the full tolerance.
  const reach = 4 * tol
  // Cells much wider than that, so most points look in one.
  const cell = 32 * reach
  const at = cells(p, cell)
  const out: number[] = []
  for (const v of q) {
    const want = apply(move, v)
    const lo = want.map((c) => Math.floor((c - reach) / cell))
    const hi = want.map((c) => Math.floor((c + reach) / cell))
    let best: { list: number[]; index: number; distance: number } | null = null
    for (let i = lo[0]; i <= hi[0]; i++) {
      for (let j = lo[1]; j <= hi[1]; j++) {
        for (let k = lo[2]; k <= hi[2]; k++) {
          const list = at.get(`${i},${j},${k}`)
          list?.forEach((n, index) => {
            const distance = off(p[n], want)
            if (distance <= reach && (best === null || distance < best.distance)) best = { list, index, distance }
          })
        }
      }
    }
    if (best === null) return null
    const { list, index } = best as { list: number[]; index: number }
    out.push(...p[list.splice(index, 1)[0]])
  }
  return out
}
