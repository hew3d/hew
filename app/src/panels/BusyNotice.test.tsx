import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { pulseBusy, setBusy, type BusyState } from '../api/busyState'
import { BusyNotice } from './BusyNotice'

const ID = 'com.example.parts'
const busyState = (over: Partial<BusyState> = {}): BusyState => ({
  plugin: ID,
  pluginName: null,
  label: null,
  startedAt: performance.now(),
  cancel: () => {},
  ...over,
})

const hold = (over: Partial<BusyState> = {}): void => act(() => setBusy(busyState(over)))
const notice = (): HTMLElement => screen.getByTestId('busy-notice')

describe('BusyNotice', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    act(() => setBusy(null))
    vi.useRealTimers()
  })

  it('appears at once, with no timer, and goes when the command ends (D8)', () => {
    render(<BusyNotice />)
    hold({ label: 'Cut list' })
    expect(screen.getByRole('status')).toHaveTextContent('Cut list is working…')
    expect(vi.getTimerCount()).toBe(0)
    act(() => setBusy(null))
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('names the command by its label over the plugin name', () => {
    render(<BusyNotice />)
    hold({ label: 'Cut list', pluginName: 'Parts Lists' })
    expect(screen.getByRole('status')).toHaveTextContent('Cut list is working…')
    expect(screen.getByRole('status')).not.toHaveTextContent('Parts Lists')
  })

  it('names the plugin when the command has no label', () => {
    render(<BusyNotice />)
    hold({ pluginName: 'Parts Lists' })
    expect(screen.getByRole('status')).toHaveTextContent('Parts Lists is working…')
  })

  it('says "A plugin" when it has neither, never the id', () => {
    render(<BusyNotice />)
    hold()
    expect(screen.getByRole('status')).toHaveTextContent('A plugin is working…')
    expect(screen.getByRole('status')).not.toHaveTextContent(ID)
  })

  it('cancels through its button', () => {
    const cancel = vi.fn()
    render(<BusyNotice />)
    hold({ label: 'Cut list', cancel })
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(cancel).toHaveBeenCalledTimes(1)
  })

  describe('pulse (D9)', () => {
    const emphasized = (): boolean => notice().classList.contains('busy-notice-pulse')

    it('is not emphasized until pulsed, then takes one emphasis per pulse', () => {
      render(<BusyNotice />)
      hold()
      expect(notice().getAttribute('data-pulse')).toBe('0')
      expect(emphasized()).toBe(false)
      act(() => pulseBusy())
      expect(notice().getAttribute('data-pulse')).toBe('1')
      expect(emphasized()).toBe(true)
      act(() => pulseBusy())
      expect(notice().getAttribute('data-pulse')).toBe('2')
      expect(emphasized()).toBe(true)
    })

    it('keeps its Cancel button working after a pulse', () => {
      const cancel = vi.fn()
      render(<BusyNotice />)
      hold({ cancel })
      act(() => pulseBusy())
      fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
      expect(cancel).toHaveBeenCalledTimes(1)
    })

    it('does nothing when no notice is showing: the next one starts plain', () => {
      render(<BusyNotice />)
      act(() => pulseBusy())
      expect(screen.queryByRole('status')).toBeNull()
      hold()
      expect(notice().getAttribute('data-pulse')).toBe('0')
      expect(emphasized()).toBe(false)
    })

    it('does not carry a pulse over to the next run', () => {
      render(<BusyNotice />)
      hold()
      act(() => pulseBusy())
      act(() => setBusy(null))
      hold()
      expect(notice().getAttribute('data-pulse')).toBe('0')
      expect(emphasized()).toBe(false)
    })
  })
})
