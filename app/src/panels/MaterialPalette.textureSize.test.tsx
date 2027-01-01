/**
 * The Add texture size fields: pre-filled with 1 m in the current unit and
 * mark, rewritten while unedited when either changes, left alone once edited.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { setDecimalMarkSetting } from '../settings/decimalMark'
import { getLengthUnit, setLengthUnit } from '../settings/units'
import { readTextureSize } from '../tools/typedEntry'
import type { Scene as WasmScene } from '../wasm/loader'
import { MaterialPalette } from './MaterialPalette'

vi.mock('../io/libraryStore', () => ({ libraryStore: () => ({ available: () => true }) }))

afterEach(() => act(() => {
  setLengthUnit('m')
  setDecimalMarkSetting('auto')
}))

function open() {
  const scene = { material_ids: () => new BigUint64Array(), material_info: () => undefined, material_texture_bytes: () => undefined }
  render(
    <MaterialPalette
      scene={scene as unknown as WasmScene}
      docRev={0}
      currentMaterialId={1n}
      onSelectMaterial={vi.fn()}
      onMaterialCreated={vi.fn()}
      onDocumentChanged={vi.fn()}
      onAlphaCommitted={vi.fn()}
    />,
  )
  fireEvent.click(screen.getByText('Add texture'))
}

const width = () => screen.getByRole('textbox', { name: 'Texture width' }) as HTMLInputElement
const height = () => screen.getByRole('textbox', { name: 'Texture height' }) as HTMLInputElement

/** Both fields, as they would be read on Create, are 1 m. */
function expectOneMeter(field: HTMLInputElement): void {
  const r = readTextureSize(field.value, field.value, getLengthUnit())
  if (r.kind !== 'ok') throw new Error(`"${field.value}" is ${r.kind}`)
  expect(r.width).toBeCloseTo(1, 2)
}

describe('texture size fields', () => {
  it.each(['m', 'cm', 'mm', 'dec_in'] as const)('start at 1 m written in %s', (unit) => {
    act(() => setLengthUnit(unit))
    open()
    expectOneMeter(width())
    expectOneMeter(height())
  })

  it('start with the comma mark when that is in effect', () => {
    act(() => {
      setDecimalMarkSetting('comma')
      setLengthUnit('dec_in')
    })
    open()
    expect(width().value).toMatch(/^39,\d+/)
    expect(height().value).toBe(width().value)
  })

  it('an unedited field follows the length unit; an edited one stays', () => {
    open()
    fireEvent.change(width(), { target: { value: '2.5' } })
    act(() => setLengthUnit('mm'))
    expect(width().value).toBe('2.5')
    expect(height().value).toMatch(/^1000/)
    expectOneMeter(height())
  })

  it('an unedited field follows the mark; an edited one stays', () => {
    act(() => setLengthUnit('dec_in'))
    open()
    fireEvent.change(height(), { target: { value: '12.5' } })
    expect(width().value).toMatch(/^39\.\d+/)
    act(() => setDecimalMarkSetting('comma'))
    expect(width().value).toMatch(/^39,\d+/)
    expect(height().value).toBe('12.5')
  })
})
