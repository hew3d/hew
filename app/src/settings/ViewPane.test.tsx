// The Mac's View tab (design D37).
import { render, screen, fireEvent, act } from '@testing-library/react'
import { describe, expect, it, beforeEach } from 'vitest'
import { SettingsWindow } from './SettingsWindow'
import { renderTab } from './macKit'
import {
  getZoomWheelStop, setZoomWheelStop, getSmoothCamera, setSmoothCamera,
  getShowToolHints, setShowToolHints, getShowToolPointer, setShowToolPointer,
  getMeasurementsPosition, setMeasurementsPosition,
  getRightButtonPan, setRightButtonPan,
} from './view'

beforeEach(() => {
  setZoomWheelStop(2)
  setSmoothCamera(true)
  setRightButtonPan(true)
  setShowToolHints(true)
  setShowToolPointer(true)
  setMeasurementsPosition('top-right')
})

describe('the View tab', () => {
  it('sits right after Units in the Settings window', () => {
    render(<SettingsWindow />)
    expect(screen.getAllByRole('tab').map((t) => t.textContent).slice(0, 5)).toEqual(['General', 'Units', 'View', 'Editing', 'Keyboard shortcuts'])
    fireEvent.click(screen.getByRole('tab', { name: 'View' }))
    expect(screen.getByText('Zoom wheel speed')).toBeInTheDocument()
  })

  it('shows today\'s behavior by default', () => {
    renderTab('View')
    expect(screen.getByRole('slider')).toHaveValue('2')
    expect(screen.getByRole('switch', { name: 'Smooth camera moves' })).toBeChecked()
    expect(screen.getByRole('switch', { name: 'Show tool hints' })).toBeChecked()
    expect(screen.getByRole('switch', { name: 'Show tool pointer' })).toBeChecked()
    expect(screen.getByRole('radio', { name: 'Top right' })).toBeChecked()
  })

  it('draws each setting on a card, the radio buttons among them', () => {
    renderTab('View')
    for (const id of ['view-zoom-speed', 'view-smooth-camera', 'view-right-button-pan', 'view-tool-hints', 'view-tool-pointer', 'view-measurements-position']) {
      expect(document.querySelector(`[data-settings-item="${id}"] .hws-card #settings-${id}`), id).not.toBeNull()
    }
  })

  it('the slider sets the wheel-speed stop', () => {
    renderTab('View')
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4' } })
    expect(getZoomWheelStop()).toBe(4)
    expect(localStorage.getItem('hew.settings.zoomWheelSpeed')).toBe('4')
  })

  it('the switches set their settings', () => {
    renderTab('View')
    fireEvent.click(screen.getByRole('switch', { name: 'Smooth camera moves' }))
    fireEvent.click(screen.getByRole('switch', { name: 'Show tool hints' }))
    fireEvent.click(screen.getByRole('switch', { name: 'Show tool pointer' }))
    expect(getSmoothCamera()).toBe(false)
    expect(getShowToolHints()).toBe(false)
    expect(getShowToolPointer()).toBe(false)
  })

  it('allows switching right-button pan off and persists it', () => {
    renderTab('View')
    const toggle = screen.getByRole('switch', { name: 'Pan with the right mouse button' })
    expect(toggle).toBeChecked()
    fireEvent.click(toggle)
    expect(getRightButtonPan()).toBe(false)
    expect(localStorage.getItem('hew.settings.rightButtonPan')).toBe('false')
  })

  it('the radio sets the Measurements box position', () => {
    renderTab('View')
    fireEvent.click(screen.getByRole('radio', { name: 'Bottom right' }))
    expect(getMeasurementsPosition()).toBe('bottom-right')
    expect(screen.getByRole('radio', { name: 'Bottom right' })).toBeChecked()
  })

  it('follows a change made in another window', () => {
    renderTab('View')
    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.showToolHints', newValue: 'false' }))
    })
    expect(screen.getByRole('switch', { name: 'Show tool hints' })).not.toBeChecked()
  })
})
