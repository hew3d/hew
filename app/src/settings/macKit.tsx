/** Renders the Mac's Settings window on one of its tabs (D37). */
import { fireEvent, render, screen } from '@testing-library/react'
import { SettingsWindow } from './SettingsWindow'

export function renderTab(name: string) {
  const view = render(<SettingsWindow />)
  fireEvent.click(screen.getByRole('tab', { name }))
  return view
}
