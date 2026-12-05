// @vitest-environment jsdom
/**
 * The length field over the real units of a window's page, where
 * `sdkKit.test.ts` gives the kit a stand-in: the text the field shows, typed
 * back into it, is read as the length it showed, in English and in German
 * with its decimal comma. And that `hew.units` in both realms is the app's
 * `formatUnits` and `parseUnits` over what the host pushed there.
 */

import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { createRuntime } from '../../../sdk/plugin/src/core'
import { defineKit } from '../../../sdk/plugin/src/kit'
import { createSurfaceRuntime, type SurfaceRuntime } from '../../../sdk/plugin/src/surfaceRuntime'
import type { UnitsMessage } from '../../../sdk/plugin/src/protocol'
import { PRECISION_OPTIONS, type LengthFormat, type Precision } from '../units/lengthFormat'
import { formatUnits, parseUnits } from '../units/unitsApi'

vi.mock('../units/unitsApi', async (importOriginal) => {
  const real = await importOriginal<typeof import('../units/unitsApi')>()
  return { formatUnits: vi.fn(real.formatUnits), parseUnits: vi.fn(real.parseUnits) }
})

function pageRuntime(): SurfaceRuntime {
  return createSurfaceRuntime({
    plugin: { id: 'com.example.win', version: '0.1.0' },
    window: { id: 'main', params: '{}' },
    port: new MessageChannel().port2,
    reportError: () => {},
  })
}

const FORMATS: LengthFormat[] = ['m', 'cm', 'mm', 'arch', 'frac_in', 'dec_in']
const INCH = 0.0254
const SEED = 0x48657755

/** mulberry32: the same sequence on every run. */
function rng(seed: number): () => number {
  let a = seed >>> 0
  return () => {
    a = (a + 0x6d2b79f5) >>> 0
    let t = a
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}

function lengths(seed: number, count: number): number[] {
  const next = rng(seed)
  const out = [0, 1, -1, 0.5, 1234.5, -12345.678, 11.97 * INCH, 12.75 * INCH, -0.5 * INCH, 0.000001]
  for (let i = 0; i < count; i++) out.push((next() < 0.25 ? -1 : 1) * next() * 10 ** (Math.floor(next() * 7) - 2))
  return out
}

/** How far a readout at `precision` may be from the length it shows. */
function tolerance(format: LengthFormat, precision: Precision): number {
  const slack = 1e-9
  if (precision === 'exact') return 1e-6 + slack
  if (precision === 'foot') return 6 * INCH + slack
  if (format === 'm' || format === 'cm' || format === 'mm') {
    const unit = format === 'm' ? 1 : format === 'cm' ? 0.01 : 0.001
    return unit / 10 ** precision / 2 + slack
  }
  if (format === 'dec_in') return INCH / 10 ** precision / 2 + slack
  return INCH / precision / 2 + slack
}

type Field = HTMLElement & { meters: number | null; value: string; invalid: boolean }

describe('<hew-length-field> over the real units', () => {
  let page: SurfaceRuntime
  beforeAll(() => {
    page = pageRuntime()
    defineKit(page.hew.units)
  })
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('keeps the length left to right in a right-to-left page, and only the length field does', () => {
    document.documentElement.dir = 'rtl'
    try {
      const length = document.body.appendChild(document.createElement('hew-length-field'))
      const text = document.body.appendChild(document.createElement('hew-field'))
      expect(length.shadowRoot!.querySelector('input')!.getAttribute('dir')).toBe('ltr')
      // A text field takes the page's own direction.
      expect(text.shadowRoot!.querySelector('input')!.getAttribute('dir')).toBeNull()
    } finally {
      document.documentElement.dir = ''
      document.body.innerHTML = ''
    }
  })

  for (const locale of ['en', 'de']) {
    for (const format of FORMATS) {
      it(`reads back the text it shows: ${format}, ${locale}`, () => {
        const field = document.body.appendChild(document.createElement('hew-length-field')) as Field
        const box = field.shadowRoot!.querySelector('input') as HTMLInputElement
        const enter = () => box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, composed: true, cancelable: true }))
        const failures: string[] = []
        for (const precision of PRECISION_OPTIONS[format]) {
          page.receive({ t: 'units', format, precision, locale })
          for (const x of lengths(SEED + FORMATS.indexOf(format), 40)) {
            field.meters = x
            const shown = field.value
            const where = `precision ${precision}: ${x} shows ${JSON.stringify(shown)}`
            // Unedited, the exact value stays.
            field.focus()
            enter()
            box.blur()
            if (!Object.is(field.meters, x)) failures.push(`${where}; leaving it gave ${field.meters}`)
            // Typed into a field that holds nothing, so it has to be read.
            field.meters = null
            field.focus()
            box.value = shown
            box.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true }))
            enter()
            box.blur()
            const back = field.meters as number | null
            if (field.invalid || back === null || !(Math.abs(back - x) <= tolerance(format, precision))) {
              failures.push(`${where}; typed back gave ${back}${field.invalid ? ' (invalid)' : ''}`)
            }
          }
        }
        field.remove()
        expect(failures.slice(0, 10), `seed ${SEED}`).toEqual([])
      })
    }
  }

  it('shows German text with a decimal comma', () => {
    page.receive({ t: 'units', format: 'm', precision: 3, locale: 'de' })
    const field = document.body.appendChild(document.createElement('hew-length-field')) as Field
    field.meters = 1.5
    expect(field.value).toBe('1,5 m')
    field.remove()
  })
})

describe("hew.units is the app's formatUnits and parseUnits", () => {
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    vi.mocked(formatUnits).mockClear()
    vi.mocked(parseUnits).mockClear()
  })

  const PUSHED: UnitsMessage = { t: 'units', format: 'mm', precision: 1, locale: 'de' }
  const STATE = { format: 'mm', precision: 1, locale: 'de' }

  const realms = {
    'the background': () => {
      const rt = createRuntime({ post: () => {}, console: { log: () => {}, info: () => {}, warn: () => {}, error: () => {} }, now: () => 0 })
      rt.receive(PUSHED)
      return rt.hew.units
    },
    'a window page': () => {
      const rt = pageRuntime()
      rt.receive(PUSHED)
      return rt.hew.units
    },
  }

  for (const [name, make] of Object.entries(realms)) {
    it(`in ${name}, over the pushed units and with the call's options`, () => {
      const units = make()
      expect(units.format(0.0125)).toBe('12,5 mm')
      expect(formatUnits).toHaveBeenLastCalledWith(0.0125, STATE, {})
      const options = { kind: 'area', precision: 3, plain: true } as const
      expect(units.format(0.5, options)).toBe('5000 cm²')
      expect(formatUnits).toHaveBeenLastCalledWith(0.5, STATE, options)
      expect(units.parse('2,5')).toBe(0.0025)
      expect(parseUnits).toHaveBeenLastCalledWith('2,5', STATE)
    })
  }
})
