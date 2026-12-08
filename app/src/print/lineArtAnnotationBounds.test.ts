import { describe, expect, it } from 'vitest'
import { lineArtSvgDocument, projectAnnotationOverlay, type LineDrawingData } from './lineArt'

/** Top view of a 1 m box centered on the print center: the HLR outline only. */
function boxOutline(): LineDrawingData {
  const h = 0.5
  const coords = new Float64Array([-h, -h, h, -h, h, -h, h, h, h, h, -h, h, -h, h, -h, -h])
  return { coords, kinds: new Uint8Array([0, 0, 0, 0]), sids: new BigUint64Array([1n, 1n, 1n, 1n]), bounds: [-h, -h, h, h] }
}

describe('SVG export with annotations outside the model', () => {
  it('keeps a dimension offset 0.3 m outside the model inside the viewBox', () => {
    const cam = { kind: 'ortho' as const, center: [0, 0, 0] as [number, number, number], dir: [0, 0, -1] as [number, number, number], up: [0, 1, 0] as [number, number, number], rect: { x: -1, y: -1, w: 2, h: 2 }, depth: { min: -2, max: 2 } }
    // The shape SceneRenderer.collectAnnotationDrawing returns for a linear
    // dimension along the bottom edge: two extension lines, the dimension line,
    // and its label.
    const overlay = projectAnnotationOverlay({
      segments: [
        -0.5, -0.5, 1, -0.5, -0.8, 1,
        0.5, -0.5, 1, 0.5, -0.8, 1,
        -0.5, -0.8, 1, 0.5, -0.8, 1,
      ],
      labels: [{ position: [0, -0.8, 1], text: '1 m', detached: false }],
      arrows: [],
    }, cam)
    const svg = lineArtSvgDocument(boxOutline(), 0.1, { hiddenDashed: false, annotations: overlay })
    const [vx, vy, vw, vh] = /viewBox="([^"]+)"/.exec(svg)![1].split(' ').map(Number)
    const d = /class="annotation" [^>]*d="([^"]*)"/.exec(svg)![1]
    const n = d.match(/-?\d+(?:\.\d+)?/g)!.map(Number)
    const label = /class="annotation-label" x="([^"]+)" y="([^"]+)"/.exec(svg)!
    const pts: [number, number][] = [[Number(label[1]), Number(label[2])]]
    for (let i = 0; i < n.length; i += 2) pts.push([n[i], n[i + 1]])
    const outside = pts.filter(([x, y]) => x < vx || x > vx + vw || y < vy || y > vy + vh)
    expect(outside).toEqual([])
  })

  it('ignores a non-finite annotation coordinate when sizing the viewBox', () => {
    const cam = { kind: 'ortho' as const, center: [0, 0, 0] as [number, number, number], dir: [0, 0, -1] as [number, number, number], up: [0, 1, 0] as [number, number, number], rect: { x: -1, y: -1, w: 2, h: 2 }, depth: { min: -2, max: 2 } }
    const overlay = projectAnnotationOverlay({ segments: [-0.5, -0.5, 1, 0.5, Number.NaN, 1], labels: [], arrows: [] }, cam)
    const svg = lineArtSvgDocument(boxOutline(), 0.1, { hiddenDashed: false, annotations: overlay })
    expect(/viewBox="([^"]+)"/.exec(svg)![1]).not.toContain('NaN')
  })
})
