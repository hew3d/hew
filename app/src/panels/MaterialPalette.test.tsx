/**
 * The material preset row (reflective materials, D21 to D23): Mirror, Glass,
 * Water, Polished metal and Matte above the sliders. One click sets opacity,
 * metallic and roughness through the one `set_material_look` call, then runs
 * the same viewport resync the sliders run.
 */
import { useState } from 'react'
import { act, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { expectOff, hold } from '../test/busyKit'
import { MATERIAL_SENTINEL } from '../tools/PaintTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { MaterialPalette } from './MaterialPalette'

vi.mock('../io/libraryStore', () => ({ libraryStore: () => ({ available: () => true }) }))

afterEach(() => act(() => setBusy(null)))

const NAMES = ['Mirror', 'Glass', 'Water', 'Polished metal', 'Matte'] as const
type Preset = (typeof NAMES)[number]

/** D21: alpha (0 to 255), metallic, roughness, and what the sliders then read
 *  as [opacity %, metallic, roughness]. */
const TABLE: [Preset, number, number, number, [string, string, string]][] = [
  ['Mirror', 255, 1.0, 0.0, ['100%', '100', '0']],
  ['Glass', 64, 0.0, 0.0, ['25%', '0', '0']],
  ['Water', 178, 0.5, 0.05, ['70%', '50', '5']],
  ['Polished metal', 255, 1.0, 0.25, ['100%', '100', '25']],
  ['Matte', 255, 0.0, 1.0, ['100%', '0', '100']],
]

interface Look {
  name: string
  a: number
  metallic: number
  roughness: number
  textured?: boolean
}

function setup(opts: { selected?: bigint; looks?: Record<string, Look> } = {}) {
  const looks: Record<string, Look> = opts.looks ?? {
    '1': { name: 'Paint', a: 200, metallic: 0.4, roughness: 0.6 },
    '2': { name: 'Trim', a: 200, metallic: 0.4, roughness: 0.6 },
  }
  const log: string[] = []
  const scene = {
    material_ids: () => new BigUint64Array(Object.keys(looks).map((k) => BigInt(k))),
    material_info: (id: bigint) => {
      const look = looks[id.toString()]
      if (look === undefined) return undefined
      return {
        name: () => look.name,
        r: () => 200,
        g: () => 100,
        b: () => 50,
        a: () => look.a,
        metallic: () => look.metallic,
        roughness: () => look.roughness,
        has_texture: () => look.textured === true,
        has_pbr: () => look.metallic !== 0 || look.roughness !== 1,
      }
    },
    material_texture_bytes: () => undefined,
    set_material_look: vi.fn((id: bigint, a: number, metallic: number, roughness: number) => {
      log.push('look')
      Object.assign(looks[id.toString()], { a, metallic, roughness })
    }),
    set_material_alpha: vi.fn(() => {
      log.push('alpha')
    }),
    set_material_pbr: vi.fn(() => {
      log.push('pbr')
    }),
  }
  const onAlphaCommitted = vi.fn(() => {
    log.push('resync')
  })
  const onDocumentChanged = vi.fn()
  const onSelectMaterial = vi.fn()

  /** As the app does it: the resync bumps the document revision. */
  function Host() {
    const [docRev, setDocRev] = useState(0)
    return (
      <MaterialPalette
        scene={scene as unknown as WasmScene}
        docRev={docRev}
        currentMaterialId={opts.selected ?? 1n}
        onSelectMaterial={onSelectMaterial}
        onMaterialCreated={vi.fn()}
        onDocumentChanged={onDocumentChanged}
        onAlphaCommitted={() => {
          onAlphaCommitted()
          setDocRev((r) => r + 1)
        }}
      />
    )
  }
  const view = render(<Host />)
  return { scene, log, onAlphaCommitted, onDocumentChanged, onSelectMaterial, view }
}

/** The percentage written beside the Opacity slider. */
const opacityReadout = () => opacity().nextElementSibling?.textContent
const preset = (name: Preset) => screen.getByRole('button', { name })
const opacity = () => screen.getByRole('slider', { name: /^Opacity/ }) as HTMLInputElement
const metallic = () => screen.getByRole('slider', { name: /^Metallic/ }) as HTMLInputElement
const roughness = () => screen.getByRole('slider', { name: /^Roughness/ }) as HTMLInputElement

describe('material presets: the row (D21)', () => {
  it('has the five buttons in order, above the Opacity slider', () => {
    setup()
    const found = screen
      .getAllByRole('button')
      .filter((b) => (NAMES as readonly string[]).includes(b.textContent?.trim() ?? ''))
    expect(found.map((b) => b.textContent?.trim())).toEqual([...NAMES])
    for (const button of found) {
      expect(button.compareDocumentPosition(opacity()) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0)
    }
  })

  it.each(TABLE)('%s sends alpha %i, metallic %f, roughness %f once, then resyncs (D22)', (name, a, m, r) => {
    const h = setup()
    fireEvent.click(preset(name))
    expect(h.scene.set_material_look).toHaveBeenCalledTimes(1)
    expect(h.scene.set_material_look).toHaveBeenCalledWith(1n, a, m, r)
    // One call, so one undo entry: neither slider call is made beside it.
    expect(h.scene.set_material_alpha).not.toHaveBeenCalled()
    expect(h.scene.set_material_pbr).not.toHaveBeenCalled()
    expect(h.onAlphaCommitted).toHaveBeenCalledTimes(1)
    expect(h.log).toEqual(['look', 'resync'])
    // The resync does the document bookkeeping, as for the sliders.
    expect(h.onDocumentChanged).not.toHaveBeenCalled()
  })

  it('acts on the selected material, and on nothing else about it', () => {
    const h = setup({ selected: 2n })
    fireEvent.click(preset('Glass'))
    expect(h.scene.set_material_look).toHaveBeenCalledWith(2n, 64, 0, 0)
    expect(h.onSelectMaterial).not.toHaveBeenCalled()
    expect(h.scene.material_info(2n)?.name()).toBe('Trim')
    expect(h.scene.material_info(1n)?.a()).toBe(200)
  })

  it.each(TABLE)('after %s the sliders show the new values (D23)', (name, _a, _m, _r, shown) => {
    setup()
    fireEvent.click(preset(name))
    expect(opacityReadout()).toBe(shown[0])
    expect(metallic().value).toBe(shown[1])
    expect(roughness().value).toBe(shown[2])
  })
})

describe('material presets: availability (D23, D33)', () => {
  it('are disabled with the sliders tooltip when the Default swatch is selected', () => {
    const h = setup({ selected: MATERIAL_SENTINEL })
    expect(metallic().disabled).toBe(true)
    for (const name of NAMES) {
      const button = preset(name)
      expect(button).toBeDisabled()
      expect(button.getAttribute('title')).toBe(metallic().getAttribute('title'))
      fireEvent.click(button)
    }
    expect(h.scene.set_material_look).not.toHaveBeenCalled()
  })

  it('are disabled with the busy reason while a plugin holds the document', () => {
    const h = setup()
    for (const name of NAMES) expect(preset(name)).toBeEnabled()
    hold()
    for (const name of NAMES) {
      const button = preset(name)
      expectOff(button)
      expect(button.getAttribute('title')).toBe(metallic().getAttribute('title'))
      expect(button.getAttribute('title')).toBe(roughness().getAttribute('title'))
      fireEvent.click(button)
    }
    expect(h.scene.set_material_look).not.toHaveBeenCalled()
  })

  it('are enabled for a textured material and send the same values', () => {
    const h = setup({ looks: { '1': { name: 'Wood', a: 255, metallic: 0, roughness: 1, textured: true } } })
    expect(preset('Polished metal')).toBeEnabled()
    fireEvent.click(preset('Polished metal'))
    expect(h.scene.set_material_look).toHaveBeenCalledWith(1n, 255, 1, 0.25)
  })

  it('have no pressed state, even when the material already matches one', () => {
    setup({ looks: { '1': { name: 'Chrome', a: 255, metallic: 1, roughness: 0 } } })
    const check = () => {
      for (const name of NAMES) {
        const button = preset(name)
        expect(button).not.toHaveAttribute('aria-pressed')
        expect(button).not.toHaveAttribute('aria-checked')
        expect(button).toBeEnabled()
      }
    }
    check()
    fireEvent.click(preset('Mirror'))
    check()
  })

  it('a click that changes nothing stays harmless: no slider calls, values unchanged', () => {
    const h = setup({ looks: { '1': { name: 'Chrome', a: 255, metallic: 1, roughness: 0 } } })
    fireEvent.click(preset('Mirror'))
    // Whether the panel calls the kernel is its business (the kernel records
    // no entry for no change); if it does, it is the one preset call.
    for (const call of h.scene.set_material_look.mock.calls) expect(call).toEqual([1n, 255, 1, 0])
    expect(h.scene.set_material_look.mock.calls.length).toBeLessThanOrEqual(1)
    expect(h.scene.set_material_alpha).not.toHaveBeenCalled()
    expect(h.scene.set_material_pbr).not.toHaveBeenCalled()
    expect(metallic().value).toBe('100')
    expect(roughness().value).toBe('0')
  })
})

describe('material presets: a slider drag still pending (D23)', () => {
  it.each([
    ['Opacity', opacity, '90'],
    ['Metallic', metallic, '30'],
    ['Roughness', roughness, '80'],
  ] as const)('a pending %s drag is dropped by the click, not committed', async (_label, slider, value) => {
    const user = userEvent.setup()
    const h = setup()
    act(() => slider().focus())
    fireEvent.change(slider(), { target: { value } })
    // A real click: it moves focus off the slider as a browser would.
    await user.click(preset('Water'))
    expect(h.scene.set_material_alpha).not.toHaveBeenCalled()
    expect(h.scene.set_material_pbr).not.toHaveBeenCalled()
    expect(h.scene.set_material_look).toHaveBeenCalledTimes(1)
    expect(h.scene.set_material_look).toHaveBeenCalledWith(1n, 178, 0.5, 0.05)
    expect(h.log).toEqual(['look', 'resync'])
    expect(opacityReadout()).toBe('70%')
    expect(metallic().value).toBe('50')
    expect(roughness().value).toBe('5')
    // Nothing is left to commit later, by a late release or by closing.
    fireEvent.pointerUp(slider())
    fireEvent.blur(slider())
    h.view.unmount()
    expect(h.log).toEqual(['look', 'resync'])
  })
})
