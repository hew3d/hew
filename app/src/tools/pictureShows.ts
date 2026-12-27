/**
 * pictureShows — whether this browser's renderer can show a picture at all,
 * asked before Place Image arms. It takes the viewport's own path (an image
 * element uploaded to a WebGL2 texture), because engines differ on a
 * damaged file: one draws what there is of a picture cut short, another
 * draws none of it. Only a picture that would be blank answers no.
 */

import type { ImageFormatCode } from './imageInfo'

export interface PictureProbe {
  /** The picture as an image element, or null when it will not decode. */
  decode: (blob: Blob) => Promise<HTMLImageElement | null>
  /** Upload as the renderer does; 'unknown' when the answer says nothing
   *  about the picture. */
  upload: (image: HTMLImageElement) => 'uploaded' | 'rejected' | 'unknown'
  /** Whether any pixel of the picture is drawn. */
  anyPixel: (image: HTMLImageElement) => boolean
  /** Release what the probe holds; it is not asked again. */
  dispose?: () => void
}

const MIME: Record<ImageFormatCode, string> = { 0: 'image/png', 1: 'image/jpeg' }

function browserProbe(): PictureProbe | null {
  const gl = document.createElement('canvas').getContext('webgl2')
  if (gl === null) return null
  return {
    decode: (blob) =>
      new Promise((resolve) => {
        const url = URL.createObjectURL(blob)
        const image = new Image()
        const done = (result: HTMLImageElement | null) => {
          URL.revokeObjectURL(url)
          resolve(result)
        }
        image.onload = () => done(image)
        image.onerror = () => done(null)
        image.src = url
      }),
    upload: (image) => {
      const { width, height } = image
      const max = gl.getParameter(gl.MAX_TEXTURE_SIZE) as number
      // The renderer scales a larger picture down before it uploads it.
      if (width > max || height > max) return 'unknown'
      const texture = gl.createTexture()
      gl.bindTexture(gl.TEXTURE_2D, texture)
      gl.texStorage2D(gl.TEXTURE_2D, 1, gl.SRGB8_ALPHA8, width, height)
      // An error here is about the texture, not the picture.
      const ready = gl.getError() === gl.NO_ERROR
      let result: 'uploaded' | 'rejected' | 'unknown' = 'unknown'
      if (ready) {
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, image)
        const error = gl.getError()
        if (error === gl.NO_ERROR) result = 'uploaded'
        else if (error === gl.INVALID_VALUE) result = 'rejected'
      }
      gl.deleteTexture(texture)
      return result
    },
    anyPixel: (image) => {
      const canvas = document.createElement('canvas')
      canvas.width = Math.min(image.width, 256)
      canvas.height = Math.min(image.height, 256)
      const context = canvas.getContext('2d')
      if (context === null) return true
      context.drawImage(image, 0, 0, canvas.width, canvas.height)
      const { data } = context.getImageData(0, 0, canvas.width, canvas.height)
      for (let i = 3; i < data.length; i += 4) if (data[i] !== 0) return true
      return false
    },
    // Browsers keep only so many contexts; this one is finished with.
    dispose: () => gl.getExtension('WEBGL_lose_context')?.loseContext(),
  }
}

export async function pictureShows(
  bytes: Uint8Array,
  format: ImageFormatCode,
  probe: PictureProbe | null = browserProbe(),
): Promise<boolean> {
  if (probe === null) return true
  try {
    return await ask(bytes, format, probe)
  } finally {
    probe.dispose?.()
  }
}

async function ask(bytes: Uint8Array, format: ImageFormatCode, probe: PictureProbe): Promise<boolean> {
  const image = await probe.decode(new Blob([new Uint8Array(bytes)], { type: MIME[format] }))
  if (image === null) return false
  const upload = probe.upload(image)
  if (upload !== 'uploaded') return upload === 'unknown'
  // A JPEG has no transparency, so one with no pixel drawn holds nothing.
  return format === 0 || probe.anyPixel(image)
}
