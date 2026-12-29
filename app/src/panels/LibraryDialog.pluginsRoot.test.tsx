/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * The real `pluginsSide` loader root (LIBRARY-PLUGINS-SIDE.md D3, D5, 4.5):
 * present in every build and mounted by `LibraryDialog`. Only its frame hook
 * is asserted.
 */
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { LibraryDialog } from './LibraryDialog'
import * as loaderRoots from '../plugins/loaderRoots'


const root = () => (loaderRoots as unknown as { pluginsSide?: { label: string; searchPlaceholder: string } | null }).pluginsSide

describe('the pluginsSide loader root', () => {
  it('carries the words the frame shows, in every build', () => {
    expect(root()).toMatchObject({ label: 'Plugins', searchPlaceholder: 'Search plugins…' })
  })

  it('is what the Plugins segment mounts', async () => {
    const noop = () => {}
    render(<LibraryDialog open onClose={noop} placements={{}} onInsert={noop} onOpenAsDocument={noop} onPaintWith={noop} onAddToPalette={noop} />)
    fireEvent.click(within(screen.getByTestId('library-side-switch')).getByRole('button', { name: 'Plugins' }))
    await waitFor(() => expect(document.querySelector('[data-plugins-side]')).not.toBeNull(), { timeout: 5000 })
  })
})
