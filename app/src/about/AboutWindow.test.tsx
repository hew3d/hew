// The macOS About window (M29 to M32).
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RELEASE_NOTES_URL, USER_GUIDE_URL, WEBSITE_URL } from '../appLinks'
import { appVersionString } from '../buildInfo'
import { AboutWindow } from './AboutWindow'

const m = vi.hoisted(() => ({
  unread: 0,
  calls: [] as [string, unknown][],
  opened: [] as string[],
  handlers: new Map<string, () => void>(),
}))

vi.mock('@tauri-apps/api/core', () => ({
  invoke: async (cmd: string, args?: unknown) => {
    m.calls.push([cmd, args])
    if (cmd === 'follow_unread_count') return m.unread
    if (cmd === 'open_in_document') return true
    return undefined
  },
}))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: () => void) => {
    m.handlers.set(name, handler)
    return () => void m.handlers.delete(name)
  },
}))
vi.mock('../appLinks', async (actual) => ({
  ...(await actual<typeof import('../appLinks')>()),
  openExternal: (url: string) => void m.opened.push(url),
}))

const link = (id: string) => document.querySelector<HTMLElement>(`[data-about-link="${id}"]`)!
const badge = () => document.querySelector('[data-about-badge]')
const commands = () => m.calls.filter(([c]) => c === 'open_in_document')

beforeEach(() => {
  m.unread = 0
  m.calls = []
  m.opened = []
  m.handlers.clear()
})

describe('the About window', () => {
  it('is drawn in the Mac skin, with the icon, the name and the version', () => {
    render(<AboutWindow />)
    const root = document.querySelector('[data-settings-skin="mac"]')!
    expect(root.classList.contains('hws')).toBe(true)
    expect(root.querySelector('img')!.getAttribute('src')).toContain('hew-appicon-terracotta')
    expect(screen.getByText('Hew')).toBeTruthy()
    expect(screen.getByText(`Version ${appVersionString()}`)).toBeTruthy()
  })

  it('lists the five links in order, and nothing else to press', () => {
    render(<AboutWindow />)
    const links = [...document.querySelectorAll('[data-about-link]')]
    expect(links.map((l) => l.getAttribute('data-about-link'))).toEqual([
      'help',
      'release-notes',
      'website',
      'report-bug',
      'sent-reports',
    ])
    expect(links.map((l) => l.textContent)).toEqual([
      'Hew Help',
      'Release notes',
      'Website',
      'Report Bug',
      'Sent Reports',
    ])
    expect(document.querySelectorAll('button')).toHaveLength(5)
  })

  it('draws the five as link buttons, like the About card', () => {
    render(<AboutWindow />)
    for (const l of document.querySelectorAll('[data-about-link]')) expect(l.classList.contains('hws-btn-link')).toBe(true)
  })

  it.each([
    ['help', USER_GUIDE_URL],
    ['release-notes', RELEASE_NOTES_URL],
    ['website', WEBSITE_URL],
  ])('opens %s outside Hew', (id, url) => {
    render(<AboutWindow />)
    fireEvent.click(link(id))
    expect(m.opened).toEqual([url])
    expect(commands()).toEqual([])
  })

  it.each(['report-bug', 'sent-reports'])('sends %s to the document window', async (id) => {
    render(<AboutWindow />)
    fireEvent.click(link(id))
    await waitFor(() => expect(commands()).toEqual([['open_in_document', { action: id }]]))
    expect(m.opened).toEqual([])
  })

  it('shows no badge when no report has news', async () => {
    render(<AboutWindow />)
    await waitFor(() => expect(m.calls.some(([c]) => c === 'follow_unread_count')).toBe(true))
    expect(badge()).toBeNull()
    expect(screen.getByRole('button', { name: 'Sent Reports' })).toBeTruthy()
  })

  it('shows the count after Sent Reports and says it in the name', async () => {
    m.unread = 3
    render(<AboutWindow />)
    await waitFor(() => expect(badge()?.textContent).toBe('3'))
    expect(screen.getByRole('button', { name: 'Sent Reports (3 new)…' })).toBeTruthy()
  })

  it('reads the count again on follow-changed', async () => {
    render(<AboutWindow />)
    await waitFor(() => expect(m.handlers.has('follow-changed')).toBe(true))
    expect(badge()).toBeNull()
    m.unread = 2
    act(() => m.handlers.get('follow-changed')!())
    await waitFor(() => expect(badge()?.textContent).toBe('2'))
    m.unread = 0
    act(() => m.handlers.get('follow-changed')!())
    await waitFor(() => expect(badge()).toBeNull())
  })
})
