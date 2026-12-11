/**
 * imageResizer — the browser's own encoder for Place Image's downscale
 * (`prepareImageForPlacement`). Decodes the picture at the smaller size and
 * encodes it again in the same format (PNG stays PNG, JPEG stays JPEG).
 * Kept apart from imageInfo.ts, which has no DOM.
 */

import type { ImageFormatCode, ImageResizer } from './imageInfo'

const MIME: Record<ImageFormatCode, string> = { 0: 'image/png', 1: 'image/jpeg' }

export const browserImageResizer: ImageResizer = async (bytes, format, width, height) => {
  const blob = new Blob([bytes as BlobPart], { type: MIME[format] })
  const bitmap = await createImageBitmap(blob, { resizeWidth: width, resizeHeight: height, resizeQuality: 'high' })
  try {
    const canvas = new OffscreenCanvas(width, height)
    const ctx = canvas.getContext('2d')
    if (ctx === null) throw new Error('no 2d canvas for the downscale')
    ctx.drawImage(bitmap, 0, 0, width, height)
    const out = await canvas.convertToBlob({ type: MIME[format] })
    return new Uint8Array(await out.arrayBuffer())
  } finally {
    bitmap.close()
  }
}
