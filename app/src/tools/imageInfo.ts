/**
 * imageInfo — a picture's format and shown size in pixels, read from its
 * header alone (Place Image).
 *
 * Mirrors `crates/image-import`'s `read_info` exactly (PNG `IHDR`, the
 * first JPEG frame header, a JPEG's EXIF orientation turning a picture
 * stored on its side, the 64-megapixel limit), so the placement ghost has
 * the same proportions the kernel gives the placed face, and an unreadable
 * or oversized picture is refused before anything is decoded. Pure — no
 * DOM, no three.js.
 */

/** The largest picture Hew places, in pixels (`image_import::MAX_PIXELS`). */
export const MAX_IMAGE_PIXELS = 64_000_000

/** `Scene.place_image`'s format codes. */
export type ImageFormatCode = 0 | 1

export interface ImageInfo {
  /** 0 = PNG, 1 = JPEG. */
  format: ImageFormatCode
  /** Shown width in pixels (EXIF orientation applied). */
  width: number
  /** Shown height in pixels. */
  height: number
}

/** Why a picture can't be placed — the kernel's codes for the same refusals. */
export type ImageRefusal = 'ImageUnreadable' | 'ImageTooLarge'

export type ImageInfoResult = { ok: true; info: ImageInfo } | { ok: false; code: ImageRefusal }

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]

function be16(b: Uint8Array, at: number): number | null {
  if (at + 2 > b.length) return null
  return (b[at] << 8) | b[at + 1]
}

function be32(b: Uint8Array, at: number): number | null {
  if (at + 4 > b.length) return null
  return ((b[at] << 24) >>> 0) + (b[at + 1] << 16) + (b[at + 2] << 8) + b[at + 3]
}

function pngInfo(b: Uint8Array): ImageInfo | null {
  if (b.length < 16 || String.fromCharCode(b[12], b[13], b[14], b[15]) !== 'IHDR') return null
  const w = be32(b, 16)
  const h = be32(b, 20)
  if (w === null || h === null) return null
  return { format: 0, width: w, height: h }
}

/** The orientation tag (0x0112) of an Exif block's first directory. */
function exifOrientation(t: Uint8Array): number | null {
  if (t.length < 8) return null
  const le = t[0] === 0x49 && t[1] === 0x49
  const be = t[0] === 0x4d && t[1] === 0x4d
  if (!le && !be) return null
  const u16 = (at: number): number | null => {
    if (at + 2 > t.length) return null
    return le ? t[at] | (t[at + 1] << 8) : (t[at] << 8) | t[at + 1]
  }
  const u32 = (at: number): number | null => {
    if (at + 4 > t.length) return null
    return le
      ? (t[at] | (t[at + 1] << 8) | (t[at + 2] << 16)) + ((t[at + 3] << 24) >>> 0)
      : ((t[at] << 24) >>> 0) + (t[at + 1] << 16) + (t[at + 2] << 8) + t[at + 3]
  }
  if (u16(2) !== 42) return null
  const ifd = u32(4)
  if (ifd === null) return null
  const count = u16(ifd)
  if (count === null) return null
  // A directory that runs past the block's end is damaged: stop at what the
  // block can hold rather than walk a count it cannot (as the Rust reader does).
  const entries = ifd + 2
  const room = Math.floor(Math.max(0, t.length - entries) / 12)
  for (let k = 0; k < Math.min(count, room); k++) {
    const e = entries + 12 * k
    if (u16(e) === 0x0112 && u16(e + 2) === 3) return u16(e + 8)
  }
  return null
}

function jpegInfo(b: Uint8Array): ImageInfo | null {
  let i = 2
  let turned = false
  for (;;) {
    // A stray byte between segments is skipped to the next marker, as browsers do.
    while (i < b.length && b[i] !== 0xff) i++
    while (i < b.length && b[i] === 0xff) i++
    if (i >= b.length) return null
    const marker = b[i]
    i++
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) continue
    if (marker === 0xd9 || marker === 0xda) return null
    const len = be16(b, i)
    if (len === null || len < 2 || i + len > b.length) return null
    const seg = b.subarray(i + 2, i + len)
    if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
      const h = be16(seg, 1)
      const w = be16(seg, 3)
      if (h === null || w === null) return null
      return turned ? { format: 1, width: h, height: w } : { format: 1, width: w, height: h }
    }
    if (
      marker === 0xe1 && seg.length >= 6 &&
      seg[0] === 0x45 && seg[1] === 0x78 && seg[2] === 0x69 && seg[3] === 0x66 && seg[4] === 0 && seg[5] === 0
    ) {
      const o = exifOrientation(seg.subarray(6))
      turned = o !== null && o >= 5 && o <= 8
    }
    i += len
  }
}

/** The picture's format and shown size from its header, whatever its size;
 *  null when the bytes are not a readable PNG or JPEG. */
function sniffImageInfo(bytes: Uint8Array): ImageInfo | null {
  let info: ImageInfo | null = null
  if (bytes.length >= 8 && PNG_SIGNATURE.every((v, k) => bytes[k] === v)) info = pngInfo(bytes)
  else if (bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xd8) info = jpegInfo(bytes)
  if (info === null || info.width === 0 || info.height === 0) return null
  return info
}

/** The picture's format and shown size, or why it can't be placed. */
export function readImageInfo(bytes: Uint8Array): ImageInfoResult {
  const info = sniffImageInfo(bytes)
  if (info === null) return { ok: false, code: 'ImageUnreadable' }
  if (info.width * info.height > MAX_IMAGE_PIXELS) return { ok: false, code: 'ImageTooLarge' }
  return { ok: true, info }
}

/** The longest side a browser canvas can hold. */
const MAX_CANVAS_SIDE = 32767

/** The size a picture of `width` x `height` pixels is downscaled to: the
 *  same shape, at or under `MAX_IMAGE_PIXELS`, within about 2% of it. */
export function downscaleTarget(width: number, height: number): { width: number; height: number } {
  // A canvas side can be no longer than MAX_CANVAS_SIDE, so one scale is
  // chosen for both sides that respects the cap and the side limit: the
  // shape stays true even for an extreme aspect ratio.
  const scale = Math.min(
    Math.sqrt(MAX_IMAGE_PIXELS / (width * height)),
    MAX_CANVAS_SIDE / Math.max(width, height),
  )
  let w = Math.max(1, Math.floor(width * scale))
  let h = Math.max(1, Math.floor(height * scale))
  // Rounding can leave the product a hair over the cap; shave the longer side.
  while (w * h > MAX_IMAGE_PIXELS) {
    if (w >= h) w--
    else h--
  }
  return { width: w, height: h }
}

/** Encodes `bytes` (a picture in `format`) again at `width` x `height`,
 *  returning the new picture's bytes in the same format. */
export type ImageResizer = (
  bytes: Uint8Array,
  format: ImageFormatCode,
  width: number,
  height: number,
) => Promise<Uint8Array>

/** A picture ready to place: its bytes (smaller when it was downscaled), its
 *  shown size, and the size it was before if it was downscaled. */
export type PreparedImage =
  | { ok: true; bytes: Uint8Array; info: ImageInfo; downscaledFrom: { width: number; height: number } | null }
  | { ok: false; code: 'ImageUnreadable' }

/** Readies a picture for Place Image. A picture over `MAX_IMAGE_PIXELS` is
 *  downscaled through `resize` rather than refused, so it always places. */
export async function prepareImageForPlacement(bytes: Uint8Array, resize: ImageResizer): Promise<PreparedImage> {
  const info = sniffImageInfo(bytes)
  if (info === null) return { ok: false, code: 'ImageUnreadable' }
  if (info.width * info.height <= MAX_IMAGE_PIXELS) {
    return { ok: true, bytes, info, downscaledFrom: null }
  }
  const target = downscaleTarget(info.width, info.height)
  const smaller = await resize(bytes, info.format, target.width, target.height)
  const read = readImageInfo(smaller)
  if (!read.ok) return { ok: false, code: 'ImageUnreadable' }
  return {
    ok: true,
    bytes: smaller,
    info: read.info,
    downscaledFrom: { width: info.width, height: info.height },
  }
}

/** Whether a file name is a picture Place Image takes (`.png`/`.jpg`/`.jpeg`). */
export function isPictureFileName(name: string): boolean {
  return /\.(png|jpe?g)$/i.test(name)
}

/** The definition name a picture gets from its file name
 *  (`image_import::picture_name`): the base name without its extension,
 *  or "Image" for none. */
export function pictureName(fileName: string): string {
  const base = (fileName.split(/[/\\]/).pop() ?? fileName).trim()
  const stem = base.replace(/\.(png|jpe?g)$/i, '').trim()
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- stored default name, matches the Rust side
  return stem === '' ? 'Image' : stem
}
