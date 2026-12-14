/**
 * Fable's rulings on lost actions, batch 1, Q4f: "Update from source"
 * refreshes the Library item alone (`library/sources.ts` `takeItem` writes
 * only the Library file through `store.write`; nothing in `updateItem`,
 * `useSourceActions.updateItem` or `LibraryDialog.handleUpdateFromSource`
 * reads or writes the open document), so it is live while a plugin command
 * holds the document. "Remove Source Info", "Unlink" and the other Library
 * file actions are live too; the entries that put the item into the model
 * (Edit, Open as document) stay off.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { hold, release } from '../../test/busyKit'
import { LibraryMenu } from './LibraryMenu'

afterEach(() => release())

function props() {
  return {
    itemName: 'Hinge',
    anchor: { top: 10, left: 10, bottom: 20 },
    canReveal: false,
    canDownload: false,
    hasSourceInfo: false,
    canEdit: true,
    onClose: vi.fn(),
    onEdit: vi.fn(),
    onOpenAsDocument: vi.fn(),
    onAddToCollection: vi.fn(),
    onRename: vi.fn(),
    onRerenderThumbnail: vi.fn(),
    onRemoveSourceInfo: vi.fn(),
    onReveal: vi.fn(),
    onDownload: vi.fn(),
    onDeleteRequest: vi.fn(),
  }
}

describe('Q4f: Update from source is Library-only, so it stays live while busy', () => {
  it('the item menu offers it enabled, with no busy reason, and it runs', () => {
    const p = props()
    const onUpdateFromSource = vi.fn()
    render(
      <LibraryMenu {...p} fromSource={{ name: 'Hinges', canUpdate: true }} onUpdateFromSource={onUpdateFromSource} onUnlinkFromSource={vi.fn()} />,
    )
    hold()
    const update = screen.getByRole('button', { name: 'Update from source' })
    expect(update).not.toBeDisabled()
    expect(update.getAttribute('title') ?? '').toBe('')
    // The rows that write the model are the ones that grey.
    expect(screen.getByRole('button', { name: 'Edit' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Open as document' })).toBeDisabled()
    act(() => void fireEvent.click(update))
    expect(onUpdateFromSource).toHaveBeenCalledTimes(1)
  })

  it('Unlink from the source stays live too', () => {
    const p = props()
    const onUnlinkFromSource = vi.fn()
    render(
      <LibraryMenu {...p} fromSource={{ name: 'Hinges', canUpdate: true }} onUpdateFromSource={vi.fn()} onUnlinkFromSource={onUnlinkFromSource} />,
    )
    hold()
    const unlink = screen.getByRole('button', { name: /Unlink from Hinges/ })
    expect(unlink).not.toBeDisabled()
    fireEvent.click(unlink)
    expect(onUnlinkFromSource).toHaveBeenCalledTimes(1)
  })
})
