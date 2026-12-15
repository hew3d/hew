/** The MediaBox of every page in saved PDF bytes, as width and height in PDF points. */
export function mediaBoxes(bytes: Buffer): { w: number; h: number }[] {
  const re = /\/MediaBox\s*\[\s*([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s*\]/g
  return [...bytes.toString('latin1').matchAll(re)].map((m) => ({ w: Number(m[3]) - Number(m[1]), h: Number(m[4]) - Number(m[2]) }))
}
