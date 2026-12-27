/**
 * Add a source: the Look up is busy until everything it asks has answered.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { SourcesBinding } from '../../library/sourcesDeps'
import { AddSourceDialog } from './AddSourceDialog'

describe('Add a source: Look up', () => {
  it('stays busy while the sources list is being checked', async () => {
    let release: (damaged: boolean) => void = () => {}
    const peekSource = vi.fn().mockResolvedValue({
      ok: true,
      source: 'https://example.com/shop',
      host: 'example.com',
      existing: false,
      listing: 'listed',
      summary: { name: 'Shop', itemCount: 1 },
    })
    const sourcesDamaged = () => new Promise<boolean>((res) => { release = res })
    const binding = { sources: { peekSource, sourcesDamaged } } as unknown as SourcesBinding
    render(<AddSourceDialog binding={binding} catalogEnabled={false} onDone={vi.fn()} onClose={vi.fn()} onChanged={vi.fn()} />)
    const input = screen.getByRole('textbox', { name: /address of the source/i })
    fireEvent.change(input, { target: { value: 'https://example.com/shop' } })
    const button = screen.getByRole('button', { name: /look up/i }) as HTMLButtonElement
    await act(async () => { fireEvent.click(button) })

    expect(screen.getByText('Looking…')).toBeInTheDocument()
    expect(button.disabled).toBe(true)
    await act(async () => { fireEvent.keyDown(input, { key: 'Enter' }) })
    expect(peekSource).toHaveBeenCalledTimes(1)

    await act(async () => { release(false) })
    expect(screen.queryByText('Looking…')).not.toBeInTheDocument()
    expect(screen.getByTestId('add-source-facts')).toBeInTheDocument()
  })
})
