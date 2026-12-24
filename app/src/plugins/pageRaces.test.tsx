// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// A file install that cannot be made says what is in the way (D20), and a
// change made elsewhere is shown before the click or adapted to (D21).

import { createRef } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, configure, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { activateLocale } from '../i18n/activate'
import { requiresPreview } from '../test/requiresPreview'
import { DevRequestNotice } from './DevRequestNotice'
import { requestGrant } from './grantSheet'
import type { GrantCapable } from './installer'
import { indexView, installedRecord, installedRow, listedPlugin } from './indexViewKit'
import { errorText, PluginError } from './pluginError'
import { mountSide, openDetails, pane, releaseKeys } from './pluginsSideKit'
import { ShopPluginManager } from './ShopPluginManager'
import type { ConsentPayload, IndexView, Installed, Listed, PendingView, PluginInstaller } from './types'
import { recordFingerprint, rollbackFingerprint } from './webPluginStore'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
configure({ asyncUtilTimeout: 5000 })
afterEach(() => {
  releaseKeys()
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

const ONE = 'com.example.one'
const CHANGED = 'This plugin changed while this was open. Choose it again.'

const consent: ConsentPayload = {
  id: ONE,
  name: 'Alpha',
  version: '1.0.0',
  permissions: [],
  optional: [],
  warnings: [],
  on_startup: false,
  activation_reason: null,
  signer: null,
  unsigned: true,
  source: { kind: 'file', name: 'x.hewplugin' },
  replaces: null,
  update: null,
}

const alpha = (over: Partial<Installed> = {}, extra: { previous_version?: string | null; optionalPermissions?: string[] } = {}): Listed =>
  installedRow(ONE, 'Alpha', { source: { kind: 'file', name: 'x.hewplugin' }, ...over }, extra)

function fake(initial: Listed[] = [], { tier = 'web' as 'web' | 'desktop', view = indexView() as IndexView } = {}) {
  let rows = initial
  const listeners = new Set<() => void>()
  let tokens = 0
  const stage = async (): Promise<PendingView> => ({ token: `tok${++tokens}`, consent })
  const inst = {
    tier,
    list: vi.fn(async () => rows),
    stageFile: vi.fn(stage),
    pickAndStage: vi.fn(async (_k: string, _o?: { useRequest?: string }): Promise<PendingView | null> => stage()),
    commit: vi.fn(async (_t: string, accept: boolean): Promise<Installed | null> => (accept ? installedRecord(ONE) : null)),
    holdPending: vi.fn(async (_t: string) => true),
    setEnabled: vi.fn(async (_id: string, _on: boolean, _shown?: string): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    rollback: vi.fn(async (id: string, _shown?: string): Promise<Installed> => installedRecord(id)),
    previous: vi.fn(async (id: string) => ({
      installed: installedRecord(id, { version: '1.0.0' }),
      manifest: { id, name: 'Alpha', version: '1.0.0', permissions: [] as string[] },
    })),
    iconUrl: vi.fn(async (): Promise<string | null> => null),
    onChanged: vi.fn((fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    }),
    indexView: async () => view,
    indexRefresh: async () => view,
    indexIcon: async () => null,
  }
  /** What the store lists from now on, without a notification. */
  const becomes = (next: Listed[]) => {
    rows = next
  }
  const changed = () => act(async () => listeners.forEach((l) => l()))
  return { inst: inst as unknown as PluginInstaller & typeof inst, becomes, changed }
}

const packageFile = (): File => new File([new Uint8Array([1])], 'one.hewplugin')
const choose = (): void => void fireEvent.change(screen.getByLabelText('Plugin package'), { target: { files: [packageFile()] } })

async function mountWeb(f: ReturnType<typeof fake>): Promise<void> {
  mountSide({ installer: f.inst })
  await waitFor(() => expect(f.inst.list).toHaveBeenCalled())
}

const shop = (inst: PluginInstaller) => render(<ShopPluginManager orientation="portrait" containerRef={createRef<HTMLDivElement>()} onClose={() => {}} installer={inst} />)

/** No refusal is on screen, as an error or as a notice. */
function expectQuiet(): void {
  expect(screen.queryByRole('alert')).toBeNull()
  expect(screen.queryByRole('status')).toBeNull()
}

describe('a file install that cannot be made (D20)', () => {
  const missing = new PluginError('dependency_missing', 'This needs other plugins first: com.example.dep, com.example.other.')
  const listed = () => indexView({ plugins: [listedPlugin('com.example.dep', 'Dep Tools')] })

  async function refusedPick(view: IndexView, tier: 'web' | 'desktop' = 'web'): Promise<HTMLElement> {
    const f = fake([], { tier, view })
    f.inst.stageFile.mockRejectedValue(missing)
    f.inst.pickAndStage.mockRejectedValue(missing)
    await mountWeb(f)
    await screen.findByText('No plugins are installed.')
    if (tier === 'web') choose()
    else {
      fireEvent.click(screen.getByRole('button', { name: 'Install…' }))
      fireEvent.click(screen.getByRole('button', { name: 'From file…' }))
    }
    const notice = await screen.findByRole('alert')
    expect(screen.queryByRole('dialog')).toBeNull()
    return notice
  }

  it.each(['web', 'desktop'] as const)('names every missing plugin, and links the listed one to its card (%s)', async (tier) => {
    const notice = await refusedPick(listed(), tier)
    await waitFor(() => expect(notice).toHaveTextContent('Dep Tools'))
    expect(notice).toHaveTextContent('com.example.other')
    expect(notice).toHaveTextContent(/needs/i)
    expect(notice).not.toHaveTextContent(/needed by/i)
    expect(within(notice).getAllByRole('link')).toHaveLength(1)
    fireEvent.click(within(notice).getByRole('link', { name: 'Dep Tools' }))
    await waitFor(() => expect(pane()).toHaveTextContent('Dep Tools'))
  })

  // What the kernel says: each id with its version range (installed.rs
  // check_requires), not a bare id.
  it.each(['en', 'ar', 'ru'] as const)('links a required plugin named with its range, as the kernel words it (%s)', async (locale) => {
    const withRange = new PluginError('dependency_missing', 'This needs other plugins first: com.example.dep ^1.0, com.example.other ^2.0.')
    const f = fake([], { view: listed() })
    f.inst.stageFile.mockRejectedValue(withRange)
    await mountWeb(f)
    await screen.findByText('No plugins are installed.')
    const input = screen.getByLabelText('Plugin package')
    await activateLocale(locale)
    try {
      fireEvent.change(input, { target: { files: [packageFile()] } })
      const notice = await screen.findByRole('alert')
      await waitFor(() => expect(within(notice).getAllByRole('link')).toHaveLength(1))
      fireEvent.click(within(notice).getByRole('link', { name: 'Dep Tools' }))
      await waitFor(() => expect(pane()).toHaveTextContent('Dep Tools'))
    } finally {
      await activateLocale('en')
    }
  })

  // The kernel joins each id and range with ', ', and a plugin id may start
  // with a digit: the second entry is a plugin, not a range continued.
  it('links every missing plugin, one whose id starts with a digit too', async () => {
    const digit = new PluginError('dependency_missing', 'This needs other plugins first: com.example.a ^1.0, 3dtools.example ^1.0.')
    const view = indexView({ plugins: [listedPlugin('com.example.a', 'Alpha Tools'), listedPlugin('3dtools.example', 'Three D Tools')] })
    const f = fake([], { view })
    f.inst.stageFile.mockRejectedValue(digit)
    await mountWeb(f)
    await screen.findByText('No plugins are installed.')
    fireEvent.change(screen.getByLabelText('Plugin package'), { target: { files: [packageFile()] } })
    const notice = await screen.findByRole('alert')
    await waitFor(() => expect(within(notice).getAllByRole('link')).toHaveLength(2))
    expect(within(notice).getByRole('link', { name: 'Three D Tools' })).toBeInTheDocument()
  })

  // A refusal at file pick is worded in the app language, as the other
  // refusals are: the translated sentence, not the kernel's English.
  it.each(['de', 'ar', 'ru'] as const)('shows the translated refusal at file pick, not the raw English (%s)', async (locale) => {
    const refusal = new PluginError(
      'command_name_taken',
      'Another installed plugin already has a command named "com.example.collide.tool.run". Rename this plugin\'s command.',
      { command: 'com.example.collide.tool.run' },
    )
    const f = fake()
    f.inst.stageFile.mockRejectedValue(refusal)
    await mountWeb(f)
    await screen.findByText('No plugins are installed.')
    const input = screen.getByLabelText('Plugin package')
    await activateLocale(locale)
    try {
      const shown = errorText(refusal)
      expect(shown).not.toBe(refusal.message)
      fireEvent.change(input, { target: { files: [packageFile()] } })
      const notice = await screen.findByRole('alert')
      expect(notice).toHaveTextContent(shown)
      expect(notice).not.toHaveTextContent(refusal.message)
    } finally {
      await activateLocale('en')
    }
  })

  it('gives names only while the list is off', async () => {
    const notice = await refusedPick(indexView({ state: 'off', fetchedAt: undefined }))
    expect(notice).toHaveTextContent('com.example.dep')
    expect(notice).toHaveTextContent('com.example.other')
    expect(within(notice).queryByRole('link')).toBeNull()
  })

  it('names the command another plugin has', async () => {
    const f = fake()
    f.inst.stageFile.mockRejectedValue(
      new PluginError('command_name_taken', 'Another installed plugin already has a command named "com.example.collide.tool.run". Rename this plugin\'s command.'),
    )
    await mountWeb(f)
    await screen.findByText('No plugins are installed.')
    choose()
    const notice = await screen.findByRole('alert')
    expect(notice).toHaveTextContent('com.example.collide.tool.run')
    expect(within(notice).queryByRole('link')).toBeNull()
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('names them in Shop Mode', async () => {
    const f = fake([], { view: listed() })
    f.inst.stageFile.mockRejectedValue(missing)
    shop(f.inst)
    await screen.findByText('No plugins are installed.')
    choose()
    const notice = await screen.findByRole('alert')
    await waitFor(() => expect(notice).toHaveTextContent('Dep Tools'))
    expect(notice).toHaveTextContent('com.example.other')
  })
})

/** Each screen that shows the consent sheet: mounted, with the sheet open. */
const sheets = [
  {
    where: 'the Plugins side',
    open: async (f: ReturnType<typeof fake>) => {
      await mountWeb(f)
      await screen.findByText('No plugins are installed.')
      choose()
      return screen.findByRole('dialog', { name: 'Install Alpha?' })
    },
  },
  {
    where: 'Shop Mode',
    open: async (f: ReturnType<typeof fake>) => {
      shop(f.inst)
      await screen.findByText('No plugins are installed.')
      choose()
      return screen.findByRole('dialog', { name: 'Install Alpha?' })
    },
  },
  {
    where: 'the request card',
    open: async (f: ReturnType<typeof fake>) => {
      Object.assign(f.inst, {
        devRequest: vi.fn(async () => ({ id: 'a'.repeat(32), path: '/home/me/asked' })),
        dismissDevRequest: vi.fn(async () => undefined),
        onDevRequest: vi.fn(() => () => undefined),
      })
      render(<DevRequestNotice installer={f.inst} placement="window" />)
      fireEvent.click(await screen.findByRole('button', { name: 'Choose Folder…' }))
      return screen.findByRole('dialog', { name: 'Install Alpha?' })
    },
  },
]

describe.each(sheets)('the consent sheet on $where (D21)', ({ open }) => {
  const install = (sheet: HTMLElement) => within(sheet).getByRole('button', { name: 'Install' })
  const expectDead = async (sheet: HTMLElement) => {
    await waitFor(() => expect(sheet).toHaveTextContent(CHANGED))
    expect(install(sheet)).toBeDisabled()
    expect(within(sheet).getByRole('button', { name: 'Cancel' })).toBeEnabled()
  }

  it('holds its install when it opens and again on each change, and stays usable', async () => {
    const f = fake()
    const sheet = await open(f)
    await waitFor(() => expect(f.inst.holdPending).toHaveBeenCalledWith('tok1'))
    const before = f.inst.holdPending.mock.calls.length
    await f.changed()
    await waitFor(() => expect(f.inst.holdPending.mock.calls.length).toBeGreaterThan(before))
    expect(sheet).not.toHaveTextContent(CHANGED)
    fireEvent.click(install(sheet))
    await waitFor(() => expect(f.inst.commit).toHaveBeenCalledWith('tok1', true))
  })

  it('says the plugin changed and disables Install when the hold is lost', async () => {
    const f = fake()
    const sheet = await open(f)
    await waitFor(() => expect(f.inst.holdPending).toHaveBeenCalled())
    expect(install(sheet)).toBeEnabled()
    f.inst.holdPending.mockResolvedValue(false)
    await f.changed()
    await expectDead(sheet)
    fireEvent.click(install(sheet))
    expect(f.inst.commit).not.toHaveBeenCalledWith('tok1', true)
    fireEvent.click(within(sheet).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Install Alpha?' })).toBeNull())
  })

  it('says so as soon as it opens when nothing can be installed from it', async () => {
    const f = fake()
    f.inst.holdPending.mockResolvedValue(false)
    await expectDead(await open(f))
  })

  it.each(['pending_unknown', 'pending_stale', 'pending_expired'])('says the same when Install is pressed just before it learns (%s)', async (refusal) => {
    const f = fake()
    f.inst.commit.mockRejectedValueOnce(new PluginError(refusal, 'raw text'))
    const sheet = await open(f)
    fireEvent.click(install(sheet))
    await expectDead(sheet)
    expect(sheet).not.toHaveTextContent('raw text')
  })

  it('stays open and says nothing while another question is open', async () => {
    const f = fake()
    f.inst.commit.mockRejectedValueOnce(new PluginError('confirmation_open', 'raw text'))
    const sheet = await open(f)
    fireEvent.click(install(sheet))
    await waitFor(() => expect(f.inst.commit).toHaveBeenCalled())
    await waitFor(() => expect(install(sheet)).toBeEnabled())
    expect(within(sheet).queryByRole('alert')).toBeNull()
    expect(sheet).not.toHaveTextContent(/confirmation|raw text/i)
  })
})

describe('a sheet opened after a lost one', () => {
  it('starts usable', async () => {
    const f = fake()
    f.inst.holdPending.mockResolvedValueOnce(false)
    await mountWeb(f)
    await screen.findByText('No plugins are installed.')
    choose()
    const first = await screen.findByRole('dialog')
    await waitFor(() => expect(first).toHaveTextContent(CHANGED))
    fireEvent.click(within(first).getByRole('button', { name: 'Cancel' }))
    choose()
    const second = await screen.findByRole('dialog')
    await waitFor(() => expect(f.inst.holdPending).toHaveBeenCalledWith('tok2'))
    expect(second).not.toHaveTextContent(CHANGED)
    expect(within(second).getByRole('button', { name: 'Install' })).toBeEnabled()
  })
})

describe('a row control that lost a race redraws the row (D21)', () => {
  const reread = async (f: ReturnType<typeof fake>, before: number) => {
    await waitFor(() => expect(f.inst.list.mock.calls.length).toBeGreaterThan(before))
    await act(async () => new Promise((r) => setTimeout(r, 20)))
  }

  it.each(['not_installed', 'dependency_missing', 'confirmation_open'])('the switch: %s', async (refusal) => {
    const f = fake([alpha({ enabled: false })], { tier: 'desktop' })
    mountSide({ installer: f.inst })
    const toggle = await screen.findByRole('switch', { name: 'Turn Alpha on or off' })
    f.inst.setEnabled.mockImplementation(async () => {
      f.becomes([])
      throw new PluginError(refusal, 'raw text')
    })
    const before = f.inst.list.mock.calls.length
    fireEvent.click(toggle)
    await reread(f, before)
    expectQuiet()
    expect(screen.queryByRole('switch')).toBeNull()
  })

  it.each([
    'not_installed',
    'no_previous_version',
    'dependency_missing',
    'dependency_cycle',
    'command_name_taken',
    'hew_version_unsupported',
    'blocked',
    'confirmation_open',
  ])('Roll back: %s', async (refusal) => {
    const f = fake([alpha({ version: '2.0.0' }, { previous_version: '1.0.0' })], { tier: 'desktop' })
    Object.assign(f.inst, { previous: undefined })
    mountSide({ installer: f.inst })
    await openDetails('Alpha')
    f.inst.rollback.mockImplementation(async () => {
      f.becomes([alpha({ version: '2.0.0' })])
      throw new PluginError(refusal, 'raw text')
    })
    const before = f.inst.list.mock.calls.length
    fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
    await reread(f, before)
    expectQuiet()
    expect(screen.queryByRole('button', { name: /^Roll back/ })).toBeNull()
  })

  it.each(['not_installed', 'confirmation_open'])('an Allow switch: %s', async (refusal) => {
    const f = fake([alpha({}, { optionalPermissions: ['files'] })], { tier: 'desktop' })
    const setGrant = vi.fn(async (): Promise<Installed> => {
      throw new PluginError(refusal, 'raw text')
    })
    Object.assign(f.inst, { setGrant })
    mountSide({ installer: f.inst })
    await openDetails('Alpha')
    const before = f.inst.list.mock.calls.length
    fireEvent.click(screen.getByRole('switch', { name: /^Allow:/ }))
    await waitFor(() => expect(setGrant).toHaveBeenCalled())
    await reread(f, before)
    expectQuiet()
  })

  it('a pick while another question is open says nothing', async () => {
    const f = fake([], { tier: 'desktop' })
    f.inst.pickAndStage.mockRejectedValue(new PluginError('confirmation_open', 'raw text'))
    mountSide({ installer: f.inst })
    await screen.findByText('No plugins are installed.')
    fireEvent.click(screen.getByRole('button', { name: 'Install…' }))
    fireEvent.click(screen.getByRole('button', { name: 'From file…' }))
    await waitFor(() => expect(f.inst.pickAndStage).toHaveBeenCalled())
    await act(async () => new Promise((r) => setTimeout(r, 20)))
    expectQuiet()
  })
})

describe('a web question whose plugin changed is asked again (D21)', () => {
  const askName = 'Turn on this plugin?'

  async function turningOn() {
    const off = alpha({ enabled: false })
    const f = fake([off])
    mountSide({ installer: f.inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn Alpha on or off' }))
    return { f, sheet: await screen.findByRole('dialog', { name: askName }) }
  }

  it('Turn On: with the current facts, and the new answer is the one applied', async () => {
    const { f, sheet } = await turningOn()
    const next = alpha({ enabled: false, version: '2.0.0', installed_at_ms: 2 }) as Extract<Listed, { kind: 'installed' }>
    next.manifest = { ...next.manifest, version: '2.0.0', permissions: ['clipboard'] }
    f.inst.setEnabled.mockImplementationOnce(async () => {
      f.becomes([next])
      throw new PluginError('plugin_changed', 'raw text')
    })
    fireEvent.click(within(sheet).getByRole('button', { name: 'Turn On' }))
    await waitFor(() => expect(screen.getByRole('dialog', { name: askName })).toHaveTextContent('Read and write the clipboard'))
    expectQuiet()
    expect(f.inst.setEnabled).toHaveBeenCalledTimes(1)
    fireEvent.click(within(screen.getByRole('dialog', { name: askName })).getByRole('button', { name: 'Turn On' }))
    await waitFor(() => expect(f.inst.setEnabled).toHaveBeenCalledTimes(2))
    expect(f.inst.setEnabled).toHaveBeenLastCalledWith(ONE, true, recordFingerprint(next.installed))
  })

  it.each([
    ['it is already on', [alpha({ enabled: true })]],
    ['it is gone', []],
  ])('Turn On: nothing is left to ask when %s', async (_why, after) => {
    const { f, sheet } = await turningOn()
    f.inst.setEnabled.mockImplementationOnce(async () => {
      f.becomes(after)
      throw new PluginError('plugin_changed', 'raw text')
    })
    const before = f.inst.list.mock.calls.length
    fireEvent.click(within(sheet).getByRole('button', { name: 'Turn On' }))
    await waitFor(() => expect(f.inst.list.mock.calls.length).toBeGreaterThan(before))
    await act(async () => new Promise((r) => setTimeout(r, 20)))
    expect(screen.queryByRole('dialog')).toBeNull()
    expectQuiet()
  })

  it('Roll back: with the current facts', async () => {
    const now = alpha({ version: '2.0.0' }, { previous_version: '1.0.0' })
    const next = alpha({ version: '3.0.0', installed_at_ms: 3 }, { previous_version: '2.0.0' })
    const f = fake([now])
    mountSide({ installer: f.inst })
    await openDetails('Alpha')
    fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
    const first = await screen.findByRole('group', { name: 'Go back to 1.0.0?' })
    const earlier = installedRecord(ONE, { version: '2.0.0', grant: ['files'] })
    f.inst.rollback.mockImplementationOnce(async () => {
      f.becomes([next])
      f.inst.previous.mockResolvedValue({ installed: earlier, manifest: { id: ONE, name: 'Alpha', version: '2.0.0', permissions: ['clipboard'] } })
      throw new PluginError('plugin_changed', 'raw text')
    })
    fireEvent.click(within(first).getByRole('button', { name: 'Roll back' }))
    const again = await screen.findByRole('group', { name: 'Go back to 2.0.0?' })
    expect(again).toHaveTextContent('Ask you to pick files, and save files you choose')
    expect(again).not.toHaveTextContent('Read and write the clipboard')
    expectQuiet()
    fireEvent.click(within(again).getByRole('button', { name: 'Roll back' }))
    await waitFor(() => expect(f.inst.rollback).toHaveBeenCalledTimes(2))
    const current = (next as Extract<Listed, { kind: 'installed' }>).installed
    expect(f.inst.rollback).toHaveBeenLastCalledWith(ONE, rollbackFingerprint(current, earlier))
  })
})

describe('Allow more whose plugin changed is asked again (D21)', () => {
  const askName = 'Allow more for this plugin?'

  function grantFake() {
    const f = fake([alpha({ grant: ['model.read'] }, { optionalPermissions: ['files'] })])
    const setGrant = vi.fn(async (id: string, grant: string[], optional: string[]) => installedRecord(id, { grant, optional_granted: optional }))
    const grantLines = vi.fn(async () => ({ added: [{ name: 'files', text: 'Ask you to pick files, and save files you choose' }], warnings: [] }))
    Object.assign(f.inst, { setGrant, grantLines })
    return { ...f, inst: f.inst as unknown as PluginInstaller & GrantCapable, setGrant }
  }
  const allow = async () => fireEvent.click(within(await screen.findByRole('dialog', { name: askName })).getByRole('button', { name: 'Allow' }))

  it('shows the current facts and writes only on the new Allow', async () => {
    const f = grantFake()
    const answer = requestGrant(f.inst, ONE, ['files'])
    const settled = answer.catch((e) => (e as PluginError).refusal)
    await screen.findByRole('dialog', { name: askName })
    f.becomes([alpha({ version: '2.0.0', grant: ['model.read', 'view'] }, { optionalPermissions: ['files'] })])
    await allow()
    await waitFor(() => expect(screen.getByRole('dialog', { name: askName })).toHaveTextContent('2.0.0'))
    expect(f.setGrant).not.toHaveBeenCalled()
    await allow()
    expect(await settled).toBe('granted')
    expect(f.setGrant).toHaveBeenCalledTimes(1)
    expect(f.setGrant).toHaveBeenCalledWith(ONE, ['model.read', 'view'], ['files'])
  })

  it('answers granted without a second question when it was allowed elsewhere', async () => {
    const f = grantFake()
    const settled = requestGrant(f.inst, ONE, ['files']).catch((e) => (e as PluginError).refusal)
    await screen.findByRole('dialog', { name: askName })
    f.becomes([alpha({ grant: ['model.read'], optional_granted: ['files'] }, { optionalPermissions: ['files'] })])
    await allow()
    expect(await settled).toBe('granted')
    expect(f.setGrant).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('writes nothing when the plugin is gone', async () => {
    const f = grantFake()
    const settled = requestGrant(f.inst, ONE, ['files']).catch((e) => (e as PluginError).refusal)
    await screen.findByRole('dialog', { name: askName })
    f.becomes([])
    await allow()
    expect(await settled).toBe('not_installed')
    expect(f.setGrant).not.toHaveBeenCalled()
  })
})
