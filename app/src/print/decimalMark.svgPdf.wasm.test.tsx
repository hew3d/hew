// @vitest-environment jsdom
/**
 * With the comma as the decimal mark, label text carries it and nothing
 * else does: SVG attributes, path data and PDF operators read exactly as
 * they do with the period. The PDF is written by the real wasm writer.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { inflateSync } from 'node:zlib'
import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import init from '../wasm/pkg/wasm_api.js'
import { setDecimalMarkSetting, type DecimalMarkSetting } from '../settings/decimalMark'
import { formatLengthIn } from '../settings/units'
import { cutListPageFurniture } from './cutList'
import { pageFurniture } from './furniture'
import { layoutPrint } from './layout'
import { lineArtSvgDocument, lineArtSvgForTile, type AnnotationOverlay, type LineDrawingData } from './lineArt'
import { PAPER_SIZES, paperLabel } from './paper'
import { buildPrintPdf } from './pdf'
import { FurnitureSvg } from './PrintDocument'
import { fitScale, scaleDisplay } from './scale'

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(import.meta.dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

afterEach(() => setDecimalMarkSetting('auto'))

/** A slanted segment with coordinates that need decimals. */
const drawing: LineDrawingData = {
  coords: new Float64Array([-0.05125, -0.05, 0.05, 0.0375]),
  kinds: new Uint8Array([0]),
  sids: new BigUint64Array([1n]),
  bounds: [-0.05125, -0.05, 0.05, 0.0375],
}

/** Everything one job writes, built under `setting`. */
async function job(setting: DecimalMarkSetting) {
  setDecimalMarkSetting(setting)
  const ratio = 1 / 3.27
  const layout = layoutPrint({ mode: 'scaled', paper: PAPER_SIZES.letter, orientation: 'portrait', marginMm: 12.7, titleBlockMm: 10, overlapMm: 10, dpi: 300, ratio, extent: { x: -0.05, y: -0.05, w: 0.1, h: 0.1 }, scaleBarSystem: 'metric' })
  const tile = layout.tiles[0]
  const scaleText = scaleDisplay(fitScale(ratio, 'metric'))
  const length = formatLengthIn(0.0125, 'cm')
  const custom = paperLabel({ w_mm: 200.5, h_mm: 300 })
  const furniture = pageFurniture(layout, tile, { documentName: custom, subtitle: length, scaleText, dateText: '', marks: true, titleBlock: true, scaleBar: true })
  const table = cutListPageFurniture(layout, [{ label: 'Leg', qty: 2, l: length, w: length, h: length }], 0, { documentName: 'Table', dateText: '', pageNumber: 2, totalPages: 2 })
  const annotations: AnnotationOverlay = { segments: [0, 0, 0.0125, 0.0015], labels: [{ x: 0.0105, y: 0.0025, text: length, detached: false }], arrows: [{ x: 0, y: 0, dx: 1, dy: 0, maxLen: 0.0125 }] }
  const art = { hiddenDashed: true, annotations }
  const svg = [
    renderToStaticMarkup(<FurnitureSvg layout={layout} items={furniture} />),
    renderToStaticMarkup(<FurnitureSvg layout={layout} items={table} />),
    lineArtSvgForTile(drawing, tile, layout, ratio, art),
    lineArtSvgDocument(drawing, ratio, art),
  ]
  const pdf = await buildPrintPdf({
    title: 't',
    pages: [
      { tile, layout, furniture, raster: null, vector: { drawing, ratio, ...art } },
      { tile, layout, furniture: table, raster: null, vector: null, blank: true },
    ],
  })
  return { svg, pdf, labels: { scaleText, length, custom, bar: layout.scaleBar!.paperLabel } }
}

/** Every attribute of every element, and every text node, of an SVG. */
function split(svg: string): { attributes: string[]; text: string } {
  const root = new DOMParser().parseFromString(svg, 'text/html').body
  const attributes = [...root.querySelectorAll('*')].flatMap((el) => [...el.attributes].map((a) => `${el.tagName} ${a.name}=${a.value}`))
  return { attributes, text: root.textContent ?? '' }
}

/** The page content streams of a PDF, operators and strings apart. */
function content(pdf: Uint8Array): { operators: string; strings: string } {
  const bytes = Buffer.from(pdf)
  let operators = ''
  let strings = ''
  for (let at = bytes.indexOf('stream\n'); at !== -1; at = bytes.indexOf('stream\n', at + 1)) {
    const end = bytes.indexOf('endstream', at)
    if (end === -1) break
    let stream: string
    try {
      stream = inflateSync(bytes.subarray(at + 'stream\n'.length, end)).toString('latin1')
    } catch {
      continue
    }
    if (!/ (re|Tj|m)\b/.test(stream)) continue
    operators += stream.replace(/\((?:\\.|[^\\)])*\)|<[0-9A-Fa-f]*>/g, (s) => {
      strings += `${s}\n`
      return '()'
    })
    at = end
  }
  return { operators, strings }
}

describe('the comma reaches label text and nothing else', () => {
  it('in SVG attributes and path data', async () => {
    const period = (await job('period')).svg.map(split)
    const comma = (await job('comma')).svg.map(split)
    comma.forEach((c, i) => {
      expect(c.attributes).toEqual(period[i].attributes)
      for (const a of c.attributes) {
        // A color's own list commas are not decimals.
        expect(a.replace(/rgb\(\d+,\d+,\d+\)/g, '')).not.toMatch(/\d,\d/)
      }
    })
  })

  it('in PDF operators', async () => {
    const period = content((await job('period')).pdf)
    const comma = content((await job('comma')).pdf)
    expect(comma.operators).toMatch(/\d\.\d/)
    expect(comma.operators).not.toMatch(/\d,\d/)
    expect(comma.operators).toEqual(period.operators)
    expect(comma.strings).toContain('1,25 cm')
  })

  it('in every label', async () => {
    const { svg, labels } = await job('comma')
    expect(labels.length).toBe('1,25 cm')
    expect(labels.scaleText).toContain('1:3,27')
    expect(labels.custom).toContain('200,5')
    expect(labels.bar).toMatch(/^\d+,\d mm$/)
    const text = svg.map((s) => split(s).text).join('\n')
    expect(text).toContain('1,25 cm')
    expect(text).toContain('1:3,27')
    expect(text).not.toMatch(/\d\.\d/)
  })
})
