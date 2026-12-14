/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * Window ▸ Plugins in the in-app menu bar (LIBRARY-PLUGINS-SIDE.md D11). The
 * item exists only when `previewWindowItem` is given, with the caller's label;
 * the markup without it is pinned by `preview/sharedUiUnchanged.test.tsx`.
 */
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import type { ComponentProps } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { MenuBar } from './MenuBar'

const noop = () => {}
const base = {
  name: 'Untitled', saveState: '', nativeMenuBar: false,
  onNew: noop, onOpen: noop, onSave: noop, onSaveAs: noop, onImport: noop, onExport: noop,
  onPrint: noop, onUndo: noop, onRedo: noop, canUndo: false, canRedo: false,
}
const open = (extra: Record<string, unknown>) => {
  render(<MenuBar {...({ ...base, ...extra } as ComponentProps<typeof MenuBar>)} />)
  fireEvent.click(within(screen.getByTestId('menu-bar')).getByRole('button', { name: 'Window' }))
  return within(screen.getByTestId('menu-bar'))
}

afterEach(cleanup)

describe('Window ▸ Plugins', () => {
  it('sits under Library and runs once', () => {
    const onSelect = vi.fn()
    const onToggleLibrary = vi.fn()
    const menu = open({ onToggleLibrary, previewWindowItem: { label: 'Plugins', onSelect } })
    const item = menu.getByText('Plugins')
    expect(menu.getByText('Library').compareDocumentPosition(item) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    fireEvent.mouseDown(item)
    expect(onSelect).toHaveBeenCalledTimes(1)
    expect(onToggleLibrary).not.toHaveBeenCalled()
    expect(menu.queryByText('Plugins')).toBeNull()
  })

  it('is absent without the prop', () => {
    expect(open({ onToggleLibrary: noop }).queryByText('Plugins')).toBeNull()
  })
})
