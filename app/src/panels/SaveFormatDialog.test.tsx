import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { SaveFormatDialog } from './SaveFormatDialog'

const VERSIONS = [
  'skp2027', 'skp2026', 'skp2025', 'skp2024', 'skp2023', 'skp2022', 'skp2021', 'skp2020',
  'skp2019', 'skp2018', 'skp2017', 'skp2016', 'skp2015', 'skp2014', 'skp2013',
  'skp8', 'skp7', 'skp6', 'skp5', 'skp4', 'skp3',
]

describe('SaveFormatDialog', () => {
  it('lists Hew and one SketchUp entry with the 21 versions, newest first', () => {
    render(<SaveFormatDialog initial="hew" onChoose={vi.fn()} onCancel={vi.fn()} />)
    const radios = screen.getAllByRole('radio').map((r) => (r as HTMLInputElement).value)
    expect(radios).toEqual(['hew', 'skp'])
    const list = screen.getByTestId('save-skp-version') as HTMLSelectElement
    expect([...list.options].map((o) => o.value)).toEqual(VERSIONS)
    expect(list.options[0].textContent).toBe('SketchUp 2027')
    expect(list.options[20].textContent).toBe('SketchUp 3')
    expect(screen.getByText('SketchUp (.skp)')).toBeInTheDocument()
    expect(screen.getByText('Opens in the SketchUp version you pick and later.')).toBeInTheDocument()
    // The version list carries a visible caption inside the SketchUp radio's label.
    expect(screen.getByText('Version')).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: /SketchUp \(\.skp\)/ }).closest('label')).toContainElement(screen.getByText('Version'))
    expect(screen.getByLabelText('SketchUp version')).toBe(list)
    expect(screen.queryByText(/older sketchup/i)).not.toBeInTheDocument()
    expect(screen.queryByTestId('save-skp-compat')).not.toBeInTheDocument()
  })

  it('starts on Hew for a hew document and on 2027 for the version list', () => {
    const onChoose = vi.fn()
    render(<SaveFormatDialog initial="hew" onChoose={onChoose} onCancel={vi.fn()} />)
    expect(screen.getByRole('radio', { name: /Hew document/ })).toBeChecked()
    expect((screen.getByTestId('save-skp-version') as HTMLSelectElement).value).toBe('skp2027')
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(onChoose).toHaveBeenCalledWith({ format: 'hew' })
  })

  it('preselects the file\'s own version when saving back', () => {
    const onChoose = vi.fn()
    render(<SaveFormatDialog initial="skp2023" onChoose={onChoose} onCancel={vi.fn()} />)
    expect(screen.getByRole('radio', { name: /SketchUp \(\.skp\)/ })).toBeChecked()
    expect((screen.getByTestId('save-skp-version') as HTMLSelectElement).value).toBe('skp2023')
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(onChoose).toHaveBeenCalledWith({ format: 'skp2023' })
  })

  it('a by-content document starts on SketchUp 2027, and never answers bare skp', () => {
    const onChoose = vi.fn()
    render(<SaveFormatDialog initial="skp" onChoose={onChoose} onCancel={vi.fn()} />)
    expect(screen.getByRole('radio', { name: /SketchUp \(\.skp\)/ })).toBeChecked()
    expect((screen.getByTestId('save-skp-version') as HTMLSelectElement).value).toBe('skp2027')
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(onChoose).toHaveBeenCalledWith({ format: 'skp2027' })
  })

  it('picking a version chooses it and selects the SketchUp radio', () => {
    const onChoose = vi.fn()
    render(<SaveFormatDialog initial="hew" onChoose={onChoose} onCancel={vi.fn()} />)
    fireEvent.change(screen.getByTestId('save-skp-version'), { target: { value: 'skp8' } })
    expect(screen.getByRole('radio', { name: /SketchUp \(\.skp\)/ })).toBeChecked()
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(onChoose).toHaveBeenCalledWith({ format: 'skp8' })
  })

  it('keeps the chosen version when switching to Hew and back', () => {
    const onChoose = vi.fn()
    render(<SaveFormatDialog initial="hew" onChoose={onChoose} onCancel={vi.fn()} />)
    fireEvent.change(screen.getByTestId('save-skp-version'), { target: { value: 'skp2022' } })
    fireEvent.click(screen.getByRole('radio', { name: /Hew document/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(onChoose).toHaveBeenLastCalledWith({ format: 'hew' })
    fireEvent.click(screen.getByRole('radio', { name: /SketchUp \(\.skp\)/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }))
    expect(onChoose).toHaveBeenLastCalledWith({ format: 'skp2022' })
  })

  it('Enter continues with the choice and Escape cancels', () => {
    const onChoose = vi.fn()
    const onCancel = vi.fn()
    render(<SaveFormatDialog initial="skp2017" onChoose={onChoose} onCancel={onCancel} />)
    fireEvent.keyDown(document, { key: 'Enter' })
    expect(onChoose).toHaveBeenCalledWith({ format: 'skp2017' })
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onCancel).toHaveBeenCalledOnce()
  })

  it('Enter in the version list does not confirm the dialog and keeps the picked version', () => {
    const onChoose = vi.fn()
    const onCancel = vi.fn()
    render(<SaveFormatDialog initial="hew" onChoose={onChoose} onCancel={onCancel} />)
    const list = screen.getByTestId('save-skp-version') as HTMLSelectElement
    fireEvent.change(list, { target: { value: 'skp2022' } })
    list.focus()
    fireEvent.keyDown(list, { key: 'Enter' })
    expect(onChoose).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(list.value).toBe('skp2022')
    expect(screen.getByRole('radio', { name: /SketchUp \(\.skp\)/ })).toBeChecked()
  })
})
