// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// The Linux app and the plugin-window warning. Its webview closes the route
// only where the shell turned link preconnect off (WebKitGTK 2.42 or newer);
// anywhere else, and until the shell has answered, the soft warning shows.
// No plugin host runs here, as in the Library and Settings windows, so a
// sheet has to get the answer on its own. `resetPluginWindowsGate` must
// forget whatever was asked.

import { act, cleanup, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'

const shell = vi.hoisted(() => {
  const state = { answer: (async () => true) as () => Promise<unknown> }
  // Its presence is what makes this the desktop app (io/fileHost.ts).
  ;(window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
    invoke: (command: string) => (command === 'plugin_link_preconnect_off' ? state.answer() : Promise.reject(new Error(command))),
    transformCallback: () => 0,
  }
  return state
})

import { RollbackConfirm, TurnOnSheet } from './confirmSheets'
import { checkLinuxPreconnect, resetPluginWindowsGate } from './windowsGate'
import { currentWindowWarning } from './windowWarning'
import { ANY_WARNING, SOFT } from './windowWarningTestKit'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => resetPluginWindowsGate())
afterEach(() => {
  cleanup()
  resetPluginWindowsGate()
})

const open: [string, () => Promise<unknown>][] = [
  ['says preconnect is not off', async () => false],
  ['answers something else', async () => 'yes'],
  ['has no such command', async () => Promise.reject(new Error('not found'))],
]

const turnOn = () => render(<TurnOnSheet id="com.example.x" name="Parts Lister" lines={[]} showsWindows onAccept={() => {}} onCancel={() => {}} />)
const rollBack = () => render(<RollbackConfirm id="com.example.x" version="1.0.0" lines={[]} showsWindows onKeep={() => {}} onRollBack={() => {}} />)

/** Lets the shell's answer arrive and the sheet redraw. */
const settle = () => act(() => new Promise<void>((r) => setTimeout(r, 20)))

describe('the running Linux app', () => {
  it('warns while the shell has not answered', () => {
    expect(currentWindowWarning()).toBe('soft')
  })

  it('says nothing once the shell says preconnect is off', async () => {
    await checkLinuxPreconnect(async () => true)
    expect(currentWindowWarning()).toBe('none')
  })

  it.each(open)('warns when the shell %s', async (_name, answer) => {
    await checkLinuxPreconnect(answer)
    expect(currentWindowWarning()).toBe('soft')
  })

  it('has nothing to warn about in Shop Mode', () => {
    expect(currentWindowWarning(true)).toBe('none')
  })
})

describe.each([
  ['"Turn on this plugin?"', turnOn],
  ['the roll back confirmation', rollBack],
])('%s in the Linux app', (_name, show) => {
  it('shows no warning where preconnect is off, having asked the shell itself', async () => {
    shell.answer = async () => true
    show()
    await waitFor(() => expect(document.body.textContent).not.toMatch(ANY_WARNING))
  })

  it.each(open)('keeps the soft warning when the shell %s', async (_n, answer) => {
    shell.answer = answer
    show()
    await settle()
    expect(screen.getByText(SOFT)).toBeInTheDocument()
  })

  it('shows the warning until an answer arrives, then takes it away', async () => {
    let answer: (off: boolean) => void = () => {}
    shell.answer = () => new Promise<boolean>((r) => (answer = r))
    show()
    await settle()
    expect(screen.getByText(SOFT)).toBeInTheDocument()
    await act(async () => answer(true))
    await waitFor(() => expect(document.body.textContent).not.toMatch(ANY_WARNING))
  })
})
