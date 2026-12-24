/**
 * SHA-256 in plain TypeScript (FIPS 180-4), for pages where the browser
 * offers no `crypto.subtle`: anything served over plain http from another
 * machine. `itemFiles.ts`'s `sha256Hex` is the entry point; it uses the
 * browser's own digest wherever there is one.
 */

const primes: number[] = []
for (let n = 2; primes.length < 64; n++) {
  if (primes.every((p) => n % p !== 0)) primes.push(n)
}
/** The first 32 bits of the fractional part of `x`. */
const fraction = (x: number): number => ((x - Math.floor(x)) * 2 ** 32) | 0
const K = Int32Array.from(primes, (p) => fraction(Math.cbrt(p)))
const H0 = Int32Array.from(primes.slice(0, 8), (p) => fraction(Math.sqrt(p)))

const rotr = (x: number, n: number): number => (x >>> n) | (x << (32 - n))

export function sha256(bytes: Uint8Array): Uint8Array {
  const h = Int32Array.from(H0)
  const w = new Int32Array(64)

  const block = (view: DataView, at: number): void => {
    for (let i = 0; i < 16; i++) w[i] = view.getInt32(at + i * 4)
    for (let i = 16; i < 64; i++) {
      const x = w[i - 15]
      const y = w[i - 2]
      const s0 = rotr(x, 7) ^ rotr(x, 18) ^ (x >>> 3)
      const s1 = rotr(y, 17) ^ rotr(y, 19) ^ (y >>> 10)
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0
    }
    let [a, b, c, d, e, f, g, k] = h
    for (let i = 0; i < 64; i++) {
      const s1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)
      const t1 = (k + s1 + ((e & f) ^ (~e & g)) + K[i] + w[i]) | 0
      const s0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)
      const t2 = (s0 + ((a & b) ^ (a & c) ^ (b & c))) | 0
      k = g
      g = f
      f = e
      e = (d + t1) | 0
      d = c
      c = b
      b = a
      a = (t1 + t2) | 0
    }
    ;[a, b, c, d, e, f, g, k].forEach((v, i) => { h[i] += v })
  }

  const whole = bytes.length - (bytes.length % 64)
  const body = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  for (let at = 0; at < whole; at += 64) block(body, at)

  // The rest, a 1 bit, zeros, and the length in bits as 64 bits.
  const rest = bytes.length - whole
  const tail = new Uint8Array(rest + 9 <= 64 ? 64 : 128)
  tail.set(bytes.subarray(whole))
  tail[rest] = 0x80
  const end = new DataView(tail.buffer)
  end.setUint32(tail.length - 8, Math.floor(bytes.length / 2 ** 29))
  end.setUint32(tail.length - 4, (bytes.length * 8) >>> 0)
  for (let at = 0; at < tail.length; at += 64) block(end, at)

  const out = new Uint8Array(32)
  const view = new DataView(out.buffer)
  h.forEach((v, i) => view.setInt32(i * 4, v))
  return out
}
