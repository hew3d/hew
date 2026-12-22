/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures for the Plugins side of the Library window. */
/**
 * Stands in for the parts of `LibraryDialog` that the Plugins side lives in,
 * for the tests of `PluginsSide`: the sidebar and footer slots, the one search
 * box, and the document key listener that reads `defaultPrevented` and then
 * stops the event, as the dialog's does. Imports no test runner, so it
 * type-checks as app code.
 */

import { useState, type ComponentType } from 'react'
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import type { PluginsSideProps } from '../preview/pluginUiTypes'
import type { LangEnv } from './langEnv'
import type { PaneData } from './paneData'
import { PluginsSide } from './PluginsSide'
import type { PluginInstaller } from './types'

export interface SideOptions {
  installer: PluginInstaller
  data?: PaneData
  langEnv?: LangEnv
  variant?: 'window' | 'modal'
}

type TestSide = ComponentType<PluginsSideProps & { installer?: PluginInstaller; data?: PaneData; langEnv?: LangEnv }>

/** Each value `onLockChange` was called with, since the last mount. */
export const locks: boolean[] = []
/** `defaultPrevented` of each Escape, as the dialog's handler would see it. */
export const escapes: boolean[] = []

const onLockChange = (locked: boolean): void => void locks.push(locked)
export const isLocked = (): boolean => locks[locks.length - 1] ?? false

const dialogKeys = (e: KeyboardEvent): void => {
  if (e.key === 'Escape') escapes.push(e.defaultPrevented)
  e.stopPropagation()
}

/** Call after each test. */
export function releaseKeys(): void {
  document.removeEventListener('keydown', dialogKeys)
}

function Frame({ installer, data, langEnv, variant = 'modal' }: SideOptions) {
  const [sidebar, setSidebar] = useState<HTMLDivElement | null>(null)
  const [footer, setFooter] = useState<HTMLElement | null>(null)
  const [query, setQuery] = useState('')
  const Side = PluginsSide as unknown as TestSide
  return (
    <div>
      <aside data-testid="side-sidebar">
        <input aria-label="Search plugins…" value={query} onChange={(e) => setQuery(e.target.value)} />
        <div ref={setSidebar} />
      </aside>
      <div data-testid="side-center">
        <Side
          installer={installer}
          data={data}
          langEnv={langEnv}
          variant={variant}
          colWidths={{ sidebar: 168, detail: 236 }}
          onResizeSidebar={() => undefined}
          onResizeDetail={() => undefined}
          query={query}
          onLockChange={onLockChange}
          sidebarSlot={sidebar}
          footerSlot={footer}
        />
      </div>
      <footer data-testid="side-footer" ref={setFooter} />
    </div>
  )
}

export function mountSide(options: SideOptions) {
  locks.length = 0
  escapes.length = 0
  releaseKeys()
  document.addEventListener('keydown', dialogKeys)
  return render(<Frame {...options} />)
}

export const sidebar = (): HTMLElement => screen.getByTestId('side-sidebar')
export const center = (): HTMLElement => screen.getByTestId('side-center')
export const footer = (): HTMLElement => screen.getByTestId('side-footer')
export const search = (): HTMLInputElement => screen.getByRole('textbox', { name: 'Search plugins…' }) as HTMLInputElement
export const type = (text: string): void => void fireEvent.change(search(), { target: { value: text } })

/** A sidebar row by its label (its count follows it). */
export const sideRow = (label: string): HTMLElement =>
  within(sidebar()).getByRole('button', { name: new RegExp(`^${label}(\\s|\\d|$)`) })
export const querySideRow = (label: string): HTMLElement | null =>
  within(sidebar()).queryByRole('button', { name: new RegExp(`^${label}(\\s|\\d|$)`) })

export const rowById = (id: string): HTMLElement | null => center().querySelector<HTMLElement>(`[data-plugin-row="${id}"]`)
export const rowIds = (): string[] => Array.from(center().querySelectorAll('[data-plugin-row]'), (el) => el.getAttribute('data-plugin-row') ?? '')

/** The row or tile that shows `text`, once it is there. */
export async function rowOf(text: string): Promise<HTMLElement> {
  return waitFor(() => {
    for (const el of Array.from(center().querySelectorAll<HTMLElement>('[data-plugin-row]'))) {
      if (within(el).queryByText(text) !== null) return el
    }
    throw new Error(`no plugin row shows "${text}"`)
  })
}

/** The detail pane. */
// The name is the active locale's, as the screen words it.
export const pane = (): HTMLElement => screen.getByRole('complementary', { name: i18n._(msg`Selected plugin`) })

/** Clicks the row that shows `text`; answers the detail pane. */
export async function selectPlugin(text: string): Promise<HTMLElement> {
  fireEvent.click(await rowOf(text))
  return pane()
}

/** Selects the plugin and opens its Details page. */
export async function openDetails(name: string): Promise<HTMLElement> {
  const p = await selectPlugin(name)
  const button = within(p).getByRole('button', { name: `Details of ${name}` })
  fireEvent.click(button)
  return screen.getByRole('region', { name: `Details of ${name}` })
}

/** A key pressed with the focus on `target` (the page's body by default). */
export function press(key: string, target: Element = document.activeElement ?? document.body): boolean {
  let went = true
  act(() => {
    went = fireEvent.keyDown(target, { key })
  })
  return went
}
