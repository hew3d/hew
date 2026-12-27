/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { NotCopied } from '../../io/libraryStore'
import { LibraryNotCopied } from './LibraryNotCopied'

const fx = vi.hoisted(() => ({
  record: null as unknown,
  retry: vi.fn(),
  listeners: new Set<() => void>(),
}))
vi.mock('../../io/libraryStore', () => ({
  libraryStore: () => ({
    available: () => true,
    notCopied: async () => fx.record,
    retryCopy: fx.retry,
    dismissNotCopied: async () => {},
    subscribe: (l: () => void) => {
      fx.listeners.add(l)
      return () => fx.listeners.delete(l)
    },
  }),
}))

const set = (r: NotCopied): void => {
  fx.record = r
  fx.listeners.forEach((l) => l())
}
const retry = async (): Promise<void> => {
  fireEvent.click(await screen.findByRole('button', { name: 'Try again' }))
}

beforeEach(() => {
  fx.listeners.clear()
  fx.record = { from: null, names: ['Models/shelf.hew'] }
  fx.retry.mockReset().mockResolvedValue(undefined)
})

describe('items not copied to the new folder', () => {
  it('says so when Try again changes nothing', async () => {
    render(<LibraryNotCopied />)
    await retry()
    expect(await screen.findByText('Nothing more could be copied.')).toBeInTheDocument()
  })

  it('says why when Try again fails', async () => {
    fx.retry.mockRejectedValue(new Error('The library folder needs permission again'))
    render(<LibraryNotCopied />)
    await retry()
    expect(await screen.findByText('The library folder needs permission again')).toBeInTheDocument()
  })

  it('says nothing of the sort when Try again copies something', async () => {
    fx.record = { from: null, names: ['a.hew', 'b.hew'] }
    fx.retry.mockImplementation(async () => set({ from: null, names: ['b.hew'] }))
    render(<LibraryNotCopied />)
    await retry()
    await waitFor(() => expect(screen.queryByText('a')).not.toBeInTheDocument())
    await waitFor(() => expect(screen.getByRole('button', { name: 'Try again' })).toBeEnabled())
    expect(screen.queryByText('Nothing more could be copied.')).not.toBeInTheDocument()
  })

  it('names the items left behind by an earlier change too', async () => {
    fx.record = { from: 'B', names: ['y.hew'], earlier: [{ from: null, names: ['x.hew'] }] }
    render(<LibraryNotCopied />)
    expect(await screen.findByText('x')).toBeInTheDocument()
    expect(screen.getByText('y')).toBeInTheDocument()
    expect(screen.getByText(/still in “B”/)).toBeInTheDocument()
    expect(screen.getByText(/still in “Browser storage”/)).toBeInTheDocument()
  })

  it('draws its buttons as the Library draws the others', async () => {
    render(<LibraryNotCopied />)
    expect(await screen.findByRole('button', { name: 'Try again' })).toHaveClass('hwlib__btn-secondary')
    expect(screen.getByRole('button', { name: 'Dismiss' })).toHaveClass('hwlib__btn-secondary')
  })
})
