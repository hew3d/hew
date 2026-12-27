/**
 * Whether a shape a live gesture holds is still the one picked. Loft, Array
 * along Path, Revolve and Shell hold handles; after Undo, Redo or a write
 * from outside, they compare the outline read now with the one picked, then
 * redraw their preview or end.
 */

/** An outline or run of lines as a comparable key: its points, whichever one
 *  it starts at. */
export function shapeKey(points: ArrayLike<number> | readonly (readonly number[])[]): string {
  const flat: number[] = []
  for (let i = 0; i < points.length; i++) {
    const p = points[i]
    if (typeof p === 'number') flat.push(p)
    else flat.push(...p)
  }
  const out: string[] = []
  for (let i = 0; i + 2 < flat.length; i += 3) out.push(`${Math.fround(flat[i])},${Math.fround(flat[i + 1])},${Math.fround(flat[i + 2])}`)
  return out.sort().join(';')
}

/** `shapeKey` of what `read` returns now, or null when it cannot be read. */
export function readShapeKey(read: () => ArrayLike<number> | readonly (readonly number[])[]): string | null {
  try {
    return shapeKey(read())
  } catch {
    return null
  }
}
