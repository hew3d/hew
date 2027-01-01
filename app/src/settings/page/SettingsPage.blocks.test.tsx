// @vitest-environment jsdom
/**
 * The new layout's block renderers (design 4.1 and its notes, D4, D7, D13 to
 * D16). Disabled and absent states are asserted where the notes name them.
 */
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { appVersionString } from '../../buildInfo'
import { previewSwitches } from '../../preview/switches'
import { previewBuild } from '../../preview'
import { PREVIEW_SETTINGS } from '../../preview/copy'
import { requiresPreview } from '../../test/requiresPreview'
import { RelayError } from '../../io/relayClient'
import { libraryStore, type LibraryStore } from '../../io/libraryStore'
import { setLengthUnit, setPrecision } from '../units'
import { all, choose, control, goTo, must, renderPage, valueOf } from './pageKit'

const env = vi.hoisted(() => ({ desktop: false, updater: false }))
const shell = vi.hoisted(() => ({
  setting: { mode: 'cloud' as 'cloud' | 'self-hosted', origin: 'https://app.hew3d.com', uploadKey: '' },
  set: vi.fn(async (next: { mode: string; origin: string; uploadKey: string }) => next),
  checks: vi.fn(),
}))
const relay = vi.hoisted(() => ({ identity: vi.fn() }))
vi.mock('../../io/fileHost', async (original) => ({
  ...(await original<typeof import('../../io/fileHost')>()),
  get isTauri() {
    return env.desktop
  },
}))
vi.mock('../../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../../updater/updateIpc')>()),
  updaterAvailable: () => Promise.resolve(env.updater),
  updateAutoGet: () => Promise.resolve({ supported: false, enabled: false }),
}))
vi.mock('@tauri-apps/api/core', async (original) => ({
  ...(await original<typeof import('@tauri-apps/api/core')>()),
  invoke: async (cmd: string) => {
    if (cmd === 'check_for_updates') shell.checks()
    return undefined
  },
}))
vi.mock('../server', async (original) => ({
  ...(await original<typeof import('../server')>()),
  serverSettingAvailable: () => env.desktop,
  getServerSetting: () => Promise.resolve(shell.setting),
  setServerSetting: (next: { mode: string; origin: string; uploadKey: string }) => shell.set(next),
  subscribe: () => () => {},
}))
vi.mock('../../io/relayClient', async (original) => ({
  ...(await original<typeof import('../../io/relayClient')>()),
  relayIdentity: () => relay.identity(),
}))
vi.mock('../../io/libraryStore', async (original) => ({
  ...(await original<typeof import('../../io/libraryStore')>()),
  libraryStore: vi.fn(),
}))
vi.mock('../../log/diagnosticLog', async (original) => ({
  ...(await original<typeof import('../../log/diagnosticLog')>()),
  downloadDiagnosticLog: vi.fn(),
}))
import { downloadDiagnosticLog } from '../../log/diagnosticLog'

function store(overrides: Partial<LibraryStore> = {}): LibraryStore {
  return {
    available: () => true,
    folderInfo: () => Promise.resolve({ path: '/home/me/Hew Library' }),
    chooseFolder: vi.fn(() => Promise.resolve('/home/me/Elsewhere')),
    list: () => Promise.resolve([]),
    read: () => Promise.resolve(new Uint8Array()),
    write: () => Promise.resolve(),
    remove: () => Promise.resolve(),
    readThumbnail: () => Promise.resolve(null),
    writeThumbnail: () => Promise.resolve(),
    reveal: () => Promise.resolve(),
    itemPath: () => Promise.resolve(null),
    nameForPath: () => Promise.resolve(null),
    capabilities: () => ({ canReveal: true, canChooseFolder: true, canDownload: false }),
    readSources: () => Promise.resolve(null),
    writeSources: () => Promise.resolve(),
    readSourceCache: () => Promise.resolve(null),
    writeSourceCache: () => Promise.resolve(),
    removeSourceCache: () => Promise.resolve(),
    subscribeSources: () => () => {},
    editingNames: () => Promise.resolve([]),
    subscribe: () => () => {},
    ...overrides,
  }
}

beforeEach(() => {
  localStorage.clear()
  Object.assign(env, { desktop: false, updater: false })
  Object.assign(shell.setting, { mode: 'cloud', origin: 'https://app.hew3d.com', uploadKey: '' })
  shell.set.mockClear()
  shell.checks.mockClear()
  relay.identity.mockReset()
  vi.mocked(libraryStore).mockReturnValue(store())
  setLengthUnit('m')
})
afterEach(() => {
  previewSwitches?.set({ off: [], on: [] })
  vi.restoreAllMocks()
})

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 20))))

describe('How lengths read', () => {
  const samples = () => all('[data-settings-sample]', control('units-preview')).map((e) => e.textContent!)

  it('shows three lengths that follow the format and the precision', () => {
    renderPage()
    goTo('units')
    expect(samples()).toHaveLength(3)
    const meters = samples()
    choose(control('units-format'), 'mm')
    expect(samples()).not.toEqual(meters)
  })

  it('marks a rounded sample with ~, and shows none with Exact', () => {
    try {
      setPrecision(0, 'm')
      renderPage()
      goTo('units')
      expect(samples().join(' ')).toContain('~')
      choose(control('units-precision'), 'exact')
      expect(samples().join(' ')).not.toContain('~')
    } finally {
      setPrecision(3, 'm')
    }
  })
})

describe('the update check card', () => {
  it('is absent without an updater', async () => {
    renderPage()
    goTo('general')
    await settle()
    expect(document.getElementById('settings-update-check')).toBeNull()
  })

  it('shows the version and an always enabled button that asks the shell, staying open', async () => {
    Object.assign(env, { desktop: true, updater: true })
    const { onClose } = renderPage()
    goTo('general')
    await waitFor(() => expect(control('update-check')).toBeInTheDocument())
    expect(control('update-check').textContent).toContain(appVersionString())
    const button = within(control('update-check')).getByRole('button')
    expect(button).toBeEnabled()
    fireEvent.click(button)
    await waitFor(() => expect(shell.checks).toHaveBeenCalledTimes(1))
    expect(button).toBeEnabled()
    expect(onClose).not.toHaveBeenCalled()
  })
})

describe('the library folder', () => {
  const block = () => control('library-folder')
  const path = () => must<HTMLInputElement>('#settings-library-folder-path')
  const browserButton = () => within(block()).queryByRole('button', { name: 'Use browser storage' })

  it('shows the path, and Change… chooses another', async () => {
    const chosen = store()
    vi.mocked(libraryStore).mockReturnValue(chosen)
    renderPage()
    goTo('library')
    await waitFor(() => expect(path().value).toBe('/home/me/Hew Library'))
    expect(path()).toHaveAttribute('readonly')
    fireEvent.click(within(block()).getByRole('button', { name: 'Change…' }))
    await waitFor(() => expect(path().value).toBe('/home/me/Elsewhere'))
    // The desktop store has no browser storage to go back to.
    expect(browserButton()).toBeNull()
  })

  it('disables Change… where the store cannot choose a folder', async () => {
    vi.mocked(libraryStore).mockReturnValue(
      store({ capabilities: () => ({ canReveal: false, canChooseFolder: false, canDownload: false }) }),
    )
    renderPage()
    goTo('library')
    await settle()
    expect(within(block()).getByRole('button', { name: 'Change…' })).toBeDisabled()
  })

  it('hides Use browser storage until the mode is known, and disables it in that mode', async () => {
    let answer: (v: { mode: 'browser' | 'folder'; needsReconnect: boolean }) => void = () => {}
    vi.mocked(libraryStore).mockReturnValue(
      store({
        webStorage: () => new Promise((r) => void (answer = r)),
        useBrowserStorage: vi.fn(async () => {}),
      }),
    )
    renderPage()
    goTo('library')
    await settle()
    expect(browserButton()).toBeNull()
    await act(async () => answer({ mode: 'browser', needsReconnect: false }))
    expect(browserButton()).toBeDisabled()
  })

  it('offers browser storage back from a chosen folder', async () => {
    const use = vi.fn(async () => {})
    vi.mocked(libraryStore).mockReturnValue(
      store({ webStorage: () => Promise.resolve({ mode: 'folder', needsReconnect: false }), useBrowserStorage: use }),
    )
    renderPage()
    goTo('library')
    await settle()
    fireEvent.click(browserButton()!)
    expect(use).toHaveBeenCalled()
  })

  it('keeps the note about an unavailable library (D4)', async () => {
    vi.mocked(libraryStore).mockReturnValue(store({ available: () => false }))
    renderPage()
    goTo('library')
    await settle()
    expect(block().textContent).toContain('The library is not available in this browser.')
  })
})

describe('Sources', () => {
  it('closes Settings and then opens the Library', () => {
    const { onClose, actions } = renderPage()
    goTo('library')
    fireEvent.click(control('library-sources'))
    expect(actions.openLibrary).toHaveBeenCalledTimes(1)
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(onClose.mock.invocationCallOrder[0]).toBeLessThan(actions.openLibrary.mock.invocationCallOrder[0])
  })
})

describe('Server', () => {
  const block = () => control('server')
  const address = () => block().querySelector<HTMLInputElement>('input[type="url"]')
  const key = () => block().querySelector<HTMLInputElement>('input[type="password"]')
  const mode = () => must<HTMLElement>('select, [role="combobox"]', block())
  const test = () => within(block()).getByRole('button', { name: /^Test/ })

  it('is a read-only note on the web', async () => {
    renderPage()
    goTo('server')
    await settle()
    expect(screen.getByTestId('settings-server-readonly')).toHaveTextContent(window.location.origin)
    expect(address()).toBeNull()
    expect(block().querySelector('select, [role="combobox"], button')).toBeNull()
  })

  it('in Hew cloud has the mode and Test connection, and no fields', async () => {
    env.desktop = true
    renderPage()
    goTo('server')
    await settle()
    expect(valueOf(mode())).toBe('cloud')
    expect(address()).toBeNull()
    expect(key()).toBeNull()
    expect(test()).toBeEnabled()
  })

  it('in Self-hosted shows the fields open, and disables Test connection until the address is good', async () => {
    env.desktop = true
    shell.set.mockRejectedValueOnce({ kind: 'invalidOrigin', message: 'not an address' })
    renderPage()
    goTo('server')
    await settle()
    choose(mode(), 'self-hosted')
    expect(address()).not.toBeNull()
    expect(key()).not.toBeNull()
    expect(test()).toBeDisabled()
    fireEvent.change(address()!, { target: { value: 'not a url' } })
    fireEvent.keyDown(address()!, { key: 'Enter' })
    await waitFor(() => expect(screen.getByTestId('settings-server-error')).toBeInTheDocument())
    expect(test()).toBeDisabled()
    fireEvent.change(address()!, { target: { value: 'https://hew.example.org' } })
    fireEvent.blur(address()!)
    await waitFor(() => expect(test()).toBeEnabled())
  })

  it('disables Test connection while a test runs, and words the answer under it', async () => {
    env.desktop = true
    let fail: (e: unknown) => void = () => {}
    relay.identity.mockImplementation(() => new Promise((_r, reject) => void (fail = reject)))
    renderPage()
    goTo('server')
    await settle()
    fireEvent.click(test())
    await waitFor(() => expect(relay.identity).toHaveBeenCalled())
    expect(test()).toBeDisabled()
    await act(async () => fail(new RelayError('unreachable', 'x')))
    expect(screen.getByTestId('settings-server-test-fail')).toBeInTheDocument()
    expect(test()).toBeEnabled()
  })

  it.each([
    ['address', 'url', 'https://hew.example.org'],
    ['upload key', 'password', 'k3y'],
  ])('commits an uncommitted %s when Settings closes (D23)', async (_n, type, typed) => {
    env.desktop = true
    Object.assign(shell.setting, { mode: 'self-hosted', origin: 'https://old.example.org' })
    const view = renderPage()
    goTo('server')
    await settle()
    fireEvent.change(block().querySelector(`input[type="${type}"]`)!, { target: { value: typed } })
    view.unmount()
    await waitFor(() => expect(shell.set).toHaveBeenCalledTimes(1))
    expect(Object.values(shell.set.mock.calls[0][0])).toContain(typed)
  })

  it('discards an invalid address on close', async () => {
    env.desktop = true
    Object.assign(shell.setting, { mode: 'self-hosted', origin: 'https://old.example.org' })
    shell.set.mockRejectedValueOnce({ kind: 'invalidOrigin', message: 'bad' })
    const view = renderPage()
    goTo('server')
    await settle()
    fireEvent.change(address()!, { target: { value: 'not a url' } })
    view.unmount()
    await settle()
    expect(shell.set).toHaveBeenCalledTimes(1)
  })
})

describe('Advanced', () => {
  it('has the Download button on the web', () => {
    renderPage()
    goTo('advanced')
    fireEvent.click(within(control('diagnostic-log')).getByRole('button'))
    expect(downloadDiagnosticLog).toHaveBeenCalled()
  })

  it('says where the log is written on the desktop, with no button', () => {
    env.desktop = true
    renderPage()
    goTo('advanced')
    expect(control('diagnostic-log').textContent).toContain('diagnostic.log')
    expect(within(control('diagnostic-log')).queryByRole('button')).toBeNull()
  })

  it('has a switch per preview feature, and says when one takes effect', (ctx) => {
    requiresPreview(ctx)
    renderPage()
    goTo('advanced')
    const block = control('preview-features')
    expect(block.textContent).toContain(PREVIEW_SETTINGS.intro)
    const first = must('[data-preview-switch]', block)
    expect(within(block).getByRole('switch', { name: new RegExp(PREVIEW_SETTINGS.loftUseUp.label) })).toBeInTheDocument()
    fireEvent.click(first)
    expect(block.textContent).toContain(PREVIEW_SETTINGS.pending(false))
    fireEvent.click(first)
  })

  it('has no preview features in a production build', () => {
    renderPage()
    goTo('advanced')
    expect(document.getElementById('settings-preview-features') !== null).toBe(previewBuild)
  })
})

describe('Plugins', () => {
  it('is one block with Manage plugins…, which closes Settings first, and no check switch', async () => {
    await import('../../plugins/PluginsSettingsPage')
    const { onClose, actions } = renderPage()
    goTo('plugins')
    const manage = await screen.findByRole('button', { name: 'Manage plugins…' }, { timeout: 15_000 })
    expect(control('plugins')).toContainElement(manage)
    expect(must('[data-plugins-settings]')).toBeInTheDocument()
    expect(screen.queryByRole('switch', { name: 'Check for new and changed items' })).toBeNull()
    fireEvent.click(manage)
    expect(actions.managePlugins).toHaveBeenCalledTimes(1)
    expect(onClose.mock.invocationCallOrder[0]).toBeLessThan(actions.managePlugins.mock.invocationCallOrder[0])
  })
})

describe('About', () => {
  const link = (part: string) => must(`[data-settings-about="${part}"]`, control('about'))

  it('shows the terracotta icon, the version and five buttons', () => {
    renderPage()
    goTo('about')
    expect(must<HTMLImageElement>('img', control('about')).getAttribute('src')).toContain('terracotta')
    expect(control('about').textContent).toContain(appVersionString())
    expect(all('[data-settings-about]').map((e) => e.getAttribute('data-settings-about'))).toEqual([
      'help', 'release-notes', 'website', 'report-bug', 'sent-reports',
    ])
    for (const e of all('[data-settings-about]')) expect(e).toHaveAccessibleName()
  })

  it('keeps Settings open for Hew Help, Release notes and Website', () => {
    const open = vi.spyOn(window, 'open').mockReturnValue(null)
    const { onClose, actions } = renderPage()
    goTo('about')
    fireEvent.click(link('help'))
    fireEvent.click(link('release-notes'))
    fireEvent.click(link('website'))
    expect(actions.openHelp).toHaveBeenCalledTimes(1)
    expect(open.mock.calls.map((c) => String(c[0]))).toEqual([
      'https://github.com/hew3d/hew/releases',
      expect.stringMatching(/^https:\/\/hew3d\.com/),
    ])
    expect(onClose).not.toHaveBeenCalled()
  })

  it.each([
    ['report-bug', 'reportBug'],
    ['sent-reports', 'sentReports'],
  ] as const)('%s closes Settings and then opens', (part, action) => {
    const { onClose, actions } = renderPage()
    goTo('about')
    fireEvent.click(link(part))
    expect(actions[action]).toHaveBeenCalledTimes(1)
    expect(onClose.mock.invocationCallOrder[0]).toBeLessThan(actions[action].mock.invocationCallOrder[0])
  })
})
