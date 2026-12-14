/**
 * The measurement box with a typed value that will not apply
 * (docs/design/lost-actions.md D32, D34).
 */
import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { MeasurementBox } from './MeasurementBox'

const BLOCKED = { code: 'RetypeEnded' as const, reason: 'Push/Pull already finished. Click to start again.' }

describe.each(['editor', 'shop'] as const)('MeasurementBox blocked, %s', (variant) => {
  const mount = () => render(<MeasurementBox toolName="Push/Pull" value="50" variant={variant} blocked={BLOCKED} />)

  it('shows the value in the error color, marked invalid, with the reason under it', () => {
    const { container } = mount()
    const value = container.querySelector<HTMLElement>('[aria-invalid="true"]')
    expect(value, 'no element is marked aria-invalid').not.toBeNull()
    expect(value!.textContent).toContain('50')
    expect(value!.style.color).toContain('--danger')
    const reason = screen.getByText(BLOCKED.reason)
    expect(reason).toBeInTheDocument()
    // Under the value, not inside it.
    expect(value!.contains(reason)).toBe(false)
    expect(value!.compareDocumentPosition(reason) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0)
  })

  it('describes the value by the reason', () => {
    const { container } = mount()
    const value = container.querySelector('[aria-invalid="true"]')
    const ids = value?.getAttribute('aria-describedby')?.split(/\s+/) ?? []
    const described = ids.map((id) => document.getElementById(id)?.textContent ?? '').join(' ')
    expect(described).toContain(BLOCKED.reason)
  })

  it('keeps the caret', () => {
    const { container } = mount()
    expect(container.querySelector('.hew-vcb-caret')).not.toBeNull()
  })

  it('without blocked, nothing is marked invalid and no reason shows', () => {
    const { container } = render(<MeasurementBox toolName="Push/Pull" value="50" variant={variant} />)
    expect(container.querySelector('[aria-invalid="true"]')).toBeNull()
    expect(container.querySelector('[aria-describedby]')).toBeNull()
    expect(screen.queryByText(BLOCKED.reason)).toBeNull()
  })

  it('renders nothing for an empty value', () => {
    const { container } = render(<MeasurementBox toolName="Push/Pull" value="" variant={variant} blocked={BLOCKED} />)
    expect(container.firstChild).toBeNull()
  })
})

it('two boxes do not share a reason id', () => {
  const { container } = render(
    <>
      <MeasurementBox toolName="Push/Pull" value="1" blocked={BLOCKED} />
      <MeasurementBox toolName="Push/Pull" value="2" blocked={BLOCKED} />
    </>,
  )
  const ids = [...container.querySelectorAll('[aria-describedby]')].map((e) => e.getAttribute('aria-describedby'))
  expect(ids).toHaveLength(2)
  expect(new Set(ids).size).toBe(2)
})
