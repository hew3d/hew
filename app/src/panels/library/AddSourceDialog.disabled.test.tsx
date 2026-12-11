/**
 * Add a source: the Look up button is disabled while the address is empty,
 * and it says why before the click (Guiding Light; ledger row ref_empty).
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { SourcesBinding } from '../../library/sourcesDeps'
import { AddSourceDialog } from './AddSourceDialog'

function renderDialog() {
  const peekSource = vi.fn()
  const binding = { sources: { peekSource } } as unknown as SourcesBinding
  render(
    <AddSourceDialog
      binding={binding}
      catalogEnabled={false}
      onDone={vi.fn()}
      onClose={vi.fn()}
      onChanged={vi.fn()}
    />,
  )
  return { peekSource, button: screen.getByRole('button', { name: /look up/i }) as HTMLButtonElement }
}

/** The reason a control gives: its description element's text, or its title. */
function reasonOf(el: HTMLElement): string {
  const ids = (el.getAttribute('aria-describedby') ?? '').split(/\s+/).filter(Boolean)
  const described = ids.map((id) => document.getElementById(id)?.textContent ?? '').join(' ')
  return `${described} ${el.getAttribute('title') ?? ''}`.trim()
}

describe('Add a source: Look up', () => {
  it('is disabled with a reason while the address is empty', () => {
    const { button } = renderDialog()
    expect(button.disabled).toBe(true)
    expect(reasonOf(button)).toMatch(/enter a source/i)
  })

  it('shows the reason as visible text, not only as a tooltip', () => {
    renderDialog()
    const hint = screen.getByText(/enter a source/i)
    expect(hint).toBeVisible()
  })

  it('stays disabled with the reason for a whitespace-only address', () => {
    const { button } = renderDialog()
    fireEvent.change(screen.getByRole('textbox', { name: /address of the source/i }), { target: { value: '   ' } })
    expect(button.disabled).toBe(true)
    expect(reasonOf(button)).toMatch(/enter a source/i)
  })

  it('is enabled, with no reason, once there is text', () => {
    const { button, peekSource } = renderDialog()
    fireEvent.change(screen.getByRole('textbox', { name: /address of the source/i }), {
      target: { value: 'https://example.com/shop' },
    })
    expect(button.disabled).toBe(false)
    expect(reasonOf(button)).not.toMatch(/enter a source/i)
    expect(screen.queryByText(/enter a source/i)).toBeNull()
    peekSource.mockResolvedValue({ ok: false, reason: 'offline' })
    fireEvent.click(button)
    expect(peekSource).toHaveBeenCalledWith('https://example.com/shop')
  })
})
