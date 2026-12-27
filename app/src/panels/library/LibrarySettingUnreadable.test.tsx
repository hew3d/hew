import { render, screen, fireEvent, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { SaveToLibraryPopover } from '../SaveToLibraryPopover'

const store = vi.hoisted(() => ({
  unreadable: true,
  listeners: new Set<() => void>(),
  chooseFolder: vi.fn(),
}))
vi.mock('../../io/libraryStore', () => ({
  libraryStore: () => ({
    available: () => true,
    folderInfo: async () => (store.unreadable ? { path: null, unreadable: true } : { path: '/lib' }),
    chooseFolder: store.chooseFolder,
    subscribe: (l: () => void) => {
      store.listeners.add(l)
      return () => store.listeners.delete(l)
    },
  }),
}))

beforeEach(() => {
  store.unreadable = true
  store.listeners.clear()
  store.chooseFolder.mockReset().mockImplementation(async () => {
    store.unreadable = false
    store.listeners.forEach((l) => l())
    return '/lib'
  })
})

describe('Save to Library while the Library setting cannot be read', () => {
  it('says so, saves nothing, and saves once a folder is chosen', async () => {
    const onSave = vi.fn()
    render(<SaveToLibraryPopover savesToLibrary defaultName="Box" onSave={onSave} onClose={vi.fn()} />)
    await screen.findByText('Hew could not read the Library setting')
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()
    fireEvent.keyDown(screen.getByLabelText('Item name'), { key: 'Enter' })
    expect(onSave).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'Choose Folder…' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled())
    expect(screen.queryByTestId('library-setting-unreadable')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    expect(onSave).toHaveBeenCalledWith('Box')
  })

  it('does not hold up a prompt that saves nothing to the Library', async () => {
    const onSave = vi.fn()
    render(<SaveToLibraryPopover defaultName="Box" onSave={onSave} onClose={vi.fn()} />)
    await new Promise((r) => setTimeout(r, 0))
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    expect(onSave).toHaveBeenCalledWith('Box')
  })
})
