// The behavior oracles of `PluginsPane.test.tsx`, moved to the Plugins side of
// the Library window (LIBRARY-PLUGINS-SIDE.md D7, D7a). What changed is where a
// control lives: the switch and status are on the row; permissions, the source,
// Review and Uninstall are in the detail pane; Roll back is on the Details page.
// The Developer mode switch stays in Settings (D20), so its own tests are not
// here.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react'
import * as LogStore from '../log/LogStore'
import { center, mountSide, openDetails, pane, releaseKeys, rowOf, selectPlugin, sidebar } from './pluginsSideKit'
import { requiresPreview } from '../test/requiresPreview'
import type { ActivityEntry, ConsoleLine, HostEntry, PaneData } from './paneData'
import { PluginError } from './pluginError'
import { requestGrant } from './grantSheet'
import type { ConsentPayload, Installed, Listed, PendingView, PluginInstaller } from './types'
import { recordFingerprint, rollbackFingerprint } from './webPluginStore'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => {
  LogStore.clear()
  localStorage.clear()
})
afterEach(() => {
  releaseKeys()
  vi.restoreAllMocks()
})
const pluginLines = () => LogStore.getEntries().filter((e) => e.source === 'plugins').map((e) => e.message)

function installed(id: string, over: Partial<Installed> = {}): Installed {
  return {
    schema: 1,
    id,
    version: '1.0.0',
    source: { kind: 'file', name: 'x.hewplugin' },
    installed_at_ms: 1,
    grant: [],
    optional_granted: [],
    enabled: true,
    startup_allowed: false,
    data_version: 1,
    signer: null,
    ...over,
  }
}

function row(id: string, name: unknown, over: Partial<Installed> = {}, extra: Partial<Extract<Listed, { kind: 'installed' }>> = {}): Listed {
  return {
    kind: 'installed',
    installed: installed(id, over),
    manifest: { id, name: name as string, version: over.version ?? '1.0.0', permissions: ['model.read', 'network:api.example.com'], optionalPermissions: ['files'] },
    previous_version: null,
    ...extra,
  }
}

const consent: ConsentPayload = {
  id: 'com.example.one',
  name: 'One',
  version: '1.0.0',
  permissions: [{ name: 'model.read', text: '' }],
  optional: [],
  warnings: [],
  on_startup: false,
  activation_reason: null,
  signer: null,
  unsigned: true,
  source: { kind: 'file', name: 'one.hewplugin' },
  replaces: null,
  update: null,
}

function fake(initial: Listed[], tier: 'desktop' | 'web' = 'web') {
  let rows = initial
  const listeners = new Set<() => void>()
  const inst = {
    tier,
    list: vi.fn(async () => rows),
    pickAndStage: vi.fn(async (): Promise<PendingView | null> => ({ token: 'tok', consent })),
    stageFile: vi.fn(async (): Promise<PendingView> => ({ token: 'tok', consent })),
    commit: vi.fn(async (_t: string, accept: boolean): Promise<Installed | null> => (accept ? installed('com.example.one') : null)),
    setEnabled: vi.fn(async (_id: string, _on: boolean): Promise<string[]> => []),
    uninstall: vi.fn(async (_id: string) => undefined),
    rollback: vi.fn(async (id: string) => installed(id)),
    iconUrl: vi.fn(async (): Promise<string | null> => null),
    onChanged: vi.fn((fn: () => void) => {
      listeners.add(fn)
      return () => void listeners.delete(fn)
    }),
  }
  return {
    inst: inst as unknown as PluginInstaller & typeof inst,
    set: (next: Listed[]) => {
      rows = next
      listeners.forEach((l) => l())
    },
    listeners,
  }
}

describe('PluginsSide', () => {
  it('says a plugin runs in a sandbox once turned on, and lists nothing when nothing is installed', async () => {
    const { inst } = fake([])
    mountSide({ installer: inst })
    expect(screen.getByText(/runs in a sandbox, and can do only what you allowed/)).toBeInTheDocument()
    expect(screen.queryByText(/do not run yet/)).toBeNull()
    expect(await screen.findByText('No plugins are installed.')).toBeInTheDocument()
  })

  it('renders a row and its detail pane: name, version, source line, switch, permissions, uninstall', async () => {
    const { inst } = fake([
      row('com.example.one', 'One', {}, {}),
      row('com.example.two', 'Two', { version: '2.0.0', source: { kind: 'dir', path: '/home/me/two' }, enabled: false }),
    ])
    mountSide({ installer: inst })
    const one = await rowOf('One')
    expect(within(one).getByText('1.0.0')).toBeInTheDocument()
    expect(within(one).getByText('From file')).toBeInTheDocument()
    expect(within(one).getByRole('switch', { name: 'Turn One on or off' })).toBeChecked()
    const onePane = await selectPlugin('One')
    expect(within(onePane).getByText('Read the model: every object, component, material, tag, and attribute')).toBeInTheDocument()
    // An earlier build's install may still declare one; the pane ignores it.
    expect(within(onePane).queryByText(/api\.example\.com/)).toBeNull()
    expect(within(onePane).getByText('Ask you to pick files, and save files you choose')).toBeInTheDocument()
    expect(within(onePane).getByRole('button', { name: 'Uninstall' })).toBeInTheDocument()
    expect(within(center()).queryByText(/Roll back/)).toBeNull()
    const two = await rowOf('Two')
    expect(within(two).getByText('Developer folder')).toBeInTheDocument()
    expect(within(two).getByRole('switch', { name: 'Turn Two on or off' })).not.toBeChecked()
    const twoPane = await selectPlugin('Two')
    expect(within(twoPane).getByText('Folder')).toBeInTheDocument()
    expect(within(twoPane).getByText('/home/me/two')).toBeInTheDocument()
  })

  it('shows plugin-written text cleaned, as text', async () => {
    const { inst } = fake([row('com.example.one', 'Evil‮<img src=x onerror=alert(1)>')])
    const { container } = mountSide({ installer: inst })
    expect(await screen.findByText('Evil<img src=x onerror=alert(1)>')).toBeInTheDocument()
    expect(container.querySelector('img')).toBeNull()
  })

  it('uses a generic glyph without an icon, and an <img> with a blob URL when there is one', async () => {
    const { inst } = fake([
      row('com.example.one', 'One'),
      {
        kind: 'installed',
        installed: installed('com.example.two'),
        manifest: { id: 'com.example.two', name: 'Two', version: '1.0.0', icon: 'icon.png' },
        previous_version: null,
      },
    ])
    inst.iconUrl.mockResolvedValue('blob:http://localhost/abc')
    const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
    const { unmount } = mountSide({ installer: inst })
    const two = await rowOf('Two')
    await waitFor(() => expect(two.querySelector('img')?.getAttribute('src')).toBe('blob:http://localhost/abc'))
    expect(inst.iconUrl).toHaveBeenCalledWith('com.example.two', 'icon.png')
    expect(inst.iconUrl).toHaveBeenCalledTimes(1)
    const one = await rowOf('One')
    expect(one.querySelector('img')).toBeNull()
    expect(one.querySelector('svg')).not.toBeNull()
    unmount()
    expect(revoke).toHaveBeenCalledWith('blob:http://localhost/abc')
  })

  it('turns a plugin off and on through the installer', async () => {
    const { inst } = fake([row('com.example.one', 'One')])
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn One on or off' }))
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith('com.example.one', false))
  })

  it('names the plugins that were turned off along with it', async () => {
    const { inst } = fake([row('com.example.base', 'Base'), row('com.example.top', 'Top')])
    inst.setEnabled.mockResolvedValue(['com.example.top'])
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn Base on or off' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Turning off Base also turned off Top, because they need it.')
  })

  it('offers Roll back only with a previous version, on the Details page, and rolls back', async () => {
    const { inst } = fake([row('com.example.one', 'One', { version: '2.0.0' }, { previous_version: '1.0.0' })])
    mountSide({ installer: inst })
    await openDetails('One')
    fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
    await waitFor(() => expect(inst.rollback).toHaveBeenCalledWith('com.example.one'))
  })

  it('asks before uninstalling, and Keep it changes nothing', async () => {
    const { inst } = fake([row('com.example.one', 'One')])
    mountSide({ installer: inst })
    await selectPlugin('One')
    fireEvent.click(screen.getByRole('button', { name: 'Uninstall' }))
    expect(inst.uninstall).not.toHaveBeenCalled()
    expect(screen.getByText('Remove One and its settings?')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Keep it' }))
    expect(inst.uninstall).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Uninstall' }))
    fireEvent.click(within(screen.getByRole('group', { name: 'Uninstall One?' })).getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(inst.uninstall).toHaveBeenCalledWith('com.example.one'))
  })

  it('the web uninstall question has the sheet keys: Keep it has focus, Enter does nothing, Escape keeps the plugin and focus returns', async () => {
    const { inst } = fake([row('com.example.one', 'One')])
    mountSide({ installer: inst })
    await selectPlugin('One')
    const trigger = screen.getByRole('button', { name: 'Uninstall' })
    trigger.focus()
    fireEvent.click(trigger)
    const group = screen.getByRole('group', { name: 'Uninstall One?' })
    const keep = within(group).getByRole('button', { name: 'Keep it' })
    await waitFor(() => expect(keep).toHaveFocus())
    const enter = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })
    keep.dispatchEvent(enter)
    expect(enter.defaultPrevented).toBe(true)
    const confirm = within(group).getByRole('button', { name: 'Uninstall' })
    confirm.focus()
    const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true })
    confirm.dispatchEvent(tab)
    expect(tab.defaultPrevented).toBe(true)
    expect(keep).toHaveFocus()
    fireEvent.keyDown(document.activeElement as Element, { key: 'Escape' })
    expect(screen.queryByRole('group', { name: 'Uninstall One?' })).toBeNull()
    expect(inst.uninstall).not.toHaveBeenCalled()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Uninstall' })).toHaveFocus())
  })

  it('Escape does not cancel an install that is being written', async () => {
    const { inst } = fake([], 'web')
    let finish: (r: Installed) => void = () => undefined
    inst.commit.mockImplementation(() => new Promise<Installed | null>((resolve) => (finish = resolve)))
    mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    const file = new File(['x'], 'one.hewplugin')
    fireEvent.change(screen.getByLabelText('Plugin package'), { target: { files: [file] } })
    const dialog = await screen.findByRole('dialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalledTimes(1))
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(inst.commit).toHaveBeenCalledTimes(1)
    finish(installed('com.example.one'))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(inst.commit).toHaveBeenCalledTimes(1)
  })

  it('applies only the answer to the latest list request, even when an earlier one answers last', async () => {
    const { inst, set } = fake([row('com.example.one', 'One')])
    const answers: ((l: Listed[]) => void)[] = []
    inst.list.mockImplementation(() => new Promise<Listed[]>((resolve) => answers.push(resolve)))
    mountSide({ installer: inst })
    await waitFor(() => expect(answers).toHaveLength(1))
    set([])
    await waitFor(() => expect(answers).toHaveLength(2))
    // The newer request answers first; the older, wrong one answers after.
    answers[1]([row('com.example.two', 'Two')])
    expect(await screen.findByText('Two')).toBeInTheDocument()
    answers[0]([{ kind: 'unreadable', id: 'com.example.one', reason: 'half way through a change' }])
    await new Promise((r) => setTimeout(r, 20))
    expect(screen.getByText('Two')).toBeInTheDocument()
    expect(screen.queryByText('com.example.one')).toBeNull()
  })

  it('shows an unreadable record as such and offers only removal', async () => {
    const { inst } = fake([{ kind: 'unreadable', id: 'com.example.new', reason: 'record format 2' }])
    mountSide({ installer: inst })
    const li = await rowOf('com.example.new')
    expect(li).toHaveTextContent('Hew cannot read this plugin (record format 2)')
    expect(within(li).queryByRole('switch')).toBeNull()
    const p = await selectPlugin('com.example.new')
    expect(p).toHaveTextContent('Hew cannot read this plugin (record format 2)')
    expect(within(p).queryByRole('switch')).toBeNull()
    expect(within(p).getAllByRole('button').map((b) => b.textContent)).toEqual(['Uninstall'])
  })

  it('shows an install error as its text, without the name prefix', async () => {
    const { inst } = fake([row('com.example.one', 'One')])
    inst.uninstall.mockRejectedValue(new PluginError('dependency_missing', 'Other plugins still need it: com.example.top.'))
    mountSide({ installer: inst })
    const p = await selectPlugin('One')
    fireEvent.click(within(p).getByRole('button', { name: 'Uninstall' }))
    fireEvent.click(within(screen.getByRole('group', { name: 'Uninstall One?' })).getByRole('button', { name: 'Uninstall' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Other plugins still need it: com.example.top.')
    expect(screen.getByRole('alert').textContent).not.toMatch(/dependency_missing/)
  })

  it('refreshes when the store changes elsewhere, and stops listening on unmount', async () => {
    const { inst, set, listeners } = fake([])
    const { unmount } = mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    set([row('com.example.one', 'One')])
    expect(await screen.findByText('One')).toBeInTheDocument()
    unmount()
    expect(listeners.size).toBe(0)
  })

  describe('installing on the web', () => {
    it('stages the chosen file, shows the sheet, and commits only on Install', async () => {
      const { inst } = fake([])
      const { container } = mountSide({ installer: inst })
      await screen.findByText('No plugins are installed.')
      const input = container.querySelector('input[type=file]') as HTMLInputElement
      expect(input.accept).toBe('.hewplugin')
      const file = new File([new Uint8Array([1])], 'one.hewplugin')
      fireEvent.change(input, { target: { files: [file] } })
      const dialog = await screen.findByRole('dialog')
      expect(inst.stageFile).toHaveBeenCalledWith(file)
      expect(inst.commit).not.toHaveBeenCalled()
      await waitFor(() => expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus())
      fireEvent.click(within(dialog).getByRole('button', { name: 'Install' }))
      await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('tok', true))
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    })

    it('Cancel drops the pending install', async () => {
      const { inst } = fake([])
      const { container } = mountSide({ installer: inst })
      await screen.findByText('No plugins are installed.')
      fireEvent.change(container.querySelector('input[type=file]') as HTMLInputElement, {
        target: { files: [new File([new Uint8Array([1])], 'one.hewplugin')] },
      })
      fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }))
      await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('tok', false))
      expect(screen.queryByRole('dialog')).toBeNull()
    })

    it('shows a refused package as an error and no sheet', async () => {
      const { inst } = fake([])
      inst.stageFile.mockRejectedValue(new PluginError('package_not_store_only', 'This package is compressed.'))
      const { container } = mountSide({ installer: inst })
      await screen.findByText('No plugins are installed.')
      fireEvent.change(container.querySelector('input[type=file]') as HTMLInputElement, {
        target: { files: [new File([new Uint8Array([1])], 'one.hewplugin')] },
      })
      expect(await screen.findByRole('alert')).toHaveTextContent('This package is compressed.')
      expect(screen.queryByRole('dialog')).toBeNull()
    })

    it('keeps the sheet open with the refusal when the commit fails', async () => {
      const { inst } = fake([])
      inst.commit.mockRejectedValueOnce(new PluginError('store_full', 'This install waited too long.'))
      const { container } = mountSide({ installer: inst })
      await screen.findByText('No plugins are installed.')
      fireEvent.change(container.querySelector('input[type=file]') as HTMLInputElement, {
        target: { files: [new File([new Uint8Array([1])], 'one.hewplugin')] },
      })
      fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Install' }))
      expect(await within(screen.getByRole('dialog')).findByRole('alert')).toHaveTextContent('This install waited too long.')
    })
  })

  describe('installing on the desktop', () => {
    it('offers From file and (in developer mode) Developer folder under Install…, and a cancelled pick shows nothing', async () => {
      const { inst } = fake([], 'desktop')
      Object.assign(inst, { devMode: vi.fn(async () => true) })
      const { container } = mountSide({ installer: inst })
      await waitFor(() => expect(within(sidebar()).getByRole('button', { name: /^Developer folders/ })).toBeInTheDocument())
      await screen.findByText('No plugins are installed.')
      expect(container.querySelector('input[type=file]')).toBeNull()
      expect(screen.queryByRole('button', { name: 'From file…' })).toBeNull()
      fireEvent.click(screen.getByRole('button', { name: 'Install…' }))
      inst.pickAndStage.mockResolvedValueOnce(null)
      fireEvent.click(screen.getByRole('button', { name: 'From file…' }))
      await waitFor(() => expect(inst.pickAndStage).toHaveBeenCalledWith('file'))
      expect(screen.queryByRole('dialog')).toBeNull()
      fireEvent.click(screen.getByRole('button', { name: 'Install…' }))
      fireEvent.click(screen.getByRole('button', { name: 'Developer folder…' }))
      expect(await screen.findByRole('dialog')).toBeInTheDocument()
      expect(inst.pickAndStage).toHaveBeenLastCalledWith('dir')
    })
  })

  describe('rolling back', () => {
    const withPrevious = () => {
      const f = fake([row('com.example.one', 'One', { version: '2.0.0' }, { previous_version: '1.0.0' })])
      f.inst.previous = vi.fn(async () => ({
        installed: installed('com.example.one', { version: '1.0.0', grant: ['clipboard'] }),
        manifest: { id: 'com.example.one', name: 'One', version: '1.0.0', permissions: ['clipboard'] },
      }))
      return f
    }

    it('on the web asks first, listing what the earlier version can do', async () => {
      const { inst } = withPrevious()
      mountSide({ installer: inst })
      await openDetails('One')
      fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
      const ask = await screen.findByRole('group', { name: 'Go back to 1.0.0?' })
      expect(within(ask).getByText('Read and write the clipboard')).toBeInTheDocument()
      expect(inst.rollback).not.toHaveBeenCalled()
      fireEvent.click(within(ask).getByRole('button', { name: 'Keep this version' }))
      expect(screen.queryByRole('group', { name: 'Go back to 1.0.0?' })).toBeNull()
      expect(inst.rollback).not.toHaveBeenCalled()
      fireEvent.click(screen.getByRole('button', { name: 'Roll back to 1.0.0' }))
      fireEvent.click(within(await screen.findByRole('group', { name: 'Go back to 1.0.0?' })).getByRole('button', { name: 'Roll back' }))
      // The call carries what the sheet showed, so a change since is refused.
      await waitFor(() => expect(inst.rollback).toHaveBeenCalledWith('com.example.one', rollbackFingerprint(installed('com.example.one', { version: '2.0.0' }), installed('com.example.one', { version: '1.0.0', grant: ['clipboard'] }))))
    })

    it('a rollback refused and shown writes one log line, with the plugin id', async () => {
      const { inst } = withPrevious()
      inst.rollback.mockRejectedValue(new PluginError('installed_unreadable', 'raw text'))
      mountSide({ installer: inst })
      await openDetails('One')
      fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
      fireEvent.click(within(await screen.findByRole('group', { name: 'Go back to 1.0.0?' })).getByRole('button', { name: 'Roll back' }))
      expect(await screen.findByRole('alert')).toHaveTextContent('raw text')
      expect(pluginLines()).toEqual(['[installed_unreadable] com.example.one'])
    })

    it('the web confirmation has the sheet keys: Keep has focus, Enter does nothing, Escape keeps the version, focus stays inside', async () => {
      const { inst } = withPrevious()
      mountSide({ installer: inst })
      await openDetails('One')
      const trigger = await screen.findByRole('button', { name: 'Roll back to 1.0.0' })
      trigger.focus()
      fireEvent.click(trigger)
      const ask = await screen.findByRole('group', { name: 'Go back to 1.0.0?' })
      const keep = within(ask).getByRole('button', { name: 'Keep this version' })
      const roll = within(ask).getByRole('button', { name: 'Roll back' })
      await waitFor(() => expect(keep).toHaveFocus())
      const enter = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })
      keep.dispatchEvent(enter)
      expect(enter.defaultPrevented).toBe(true)
      expect(inst.rollback).not.toHaveBeenCalled()
      roll.focus()
      const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true })
      roll.dispatchEvent(tab)
      expect(tab.defaultPrevented).toBe(true)
      expect(keep).toHaveFocus()
      fireEvent.keyDown(document.activeElement as Element, { key: 'Escape' })
      expect(screen.queryByRole('group', { name: 'Go back to 1.0.0?' })).toBeNull()
      expect(inst.rollback).not.toHaveBeenCalled()
      expect(screen.getByRole('button', { name: 'Roll back to 1.0.0' })).toHaveFocus()
      // The question's Escape did not leave the Details page behind it.
      expect(screen.getByRole('region', { name: 'Details of One' })).toBeInTheDocument()
    })

    it('on the web focus returns to Roll back when the earlier version is slow to read', async () => {
      const { inst } = withPrevious()
      const read = inst.previous!
      // Long enough for the disabled button to lose focus before the question opens.
      inst.previous = vi.fn(async (id: string) => {
        await new Promise((resolve) => setTimeout(resolve, 100))
        return read(id)
      })
      mountSide({ installer: inst })
      await openDetails('One')
      const trigger = await screen.findByRole('button', { name: 'Roll back to 1.0.0' })
      trigger.focus()
      fireEvent.click(trigger)
      const ask = await screen.findByRole('group', { name: 'Go back to 1.0.0?' })
      await waitFor(() => expect(within(ask).getByRole('button', { name: 'Keep this version' })).toHaveFocus())
      await waitFor(() => expect(trigger).toBeEnabled())
      fireEvent.keyDown(document.activeElement as Element, { key: 'Escape' })
      expect(trigger).toHaveFocus()
    })

    it('on the desktop a declined native confirmation is a quiet no-op', async () => {
      const { inst } = fake([row('com.example.one', 'One', { version: '2.0.0' }, { previous_version: '1.0.0' })], 'desktop')
      inst.rollback.mockRejectedValue(new PluginError('rollback_declined', 'The plugin was left as it is.'))
      mountSide({ installer: inst })
      await openDetails('One')
      fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
      await waitFor(() => expect(inst.rollback).toHaveBeenCalled())
      await waitFor(() => expect(inst.list.mock.calls.length).toBeGreaterThan(1))
      expect(screen.queryByRole('alert')).toBeNull()
    })
  })

  it('says nothing was installed when the native confirmation answered no', async () => {
    const { inst } = fake([], 'desktop')
    inst.commit.mockResolvedValueOnce(null)
    mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    fireEvent.click(screen.getByRole('button', { name: 'Install…' }))
    fireEvent.click(screen.getByRole('button', { name: 'From file…' }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Install' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Nothing was installed.')
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
  })
})

describe('one question per change', () => {
  const off = (tier: 'desktop' | 'web') => fake([row('com.example.one', 'One', { enabled: false })], tier)

  it('on the desktop, Uninstall goes straight through: the shell asks', async () => {
    const { inst } = fake([row('com.example.one', 'One'), { kind: 'unreadable', id: 'com.example.bad', reason: 'x' }], 'desktop')
    mountSide({ installer: inst })
    const one = await selectPlugin('One')
    fireEvent.click(within(one).getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(inst.uninstall).toHaveBeenCalledWith('com.example.one'))
    expect(screen.queryByRole('group', { name: /Uninstall/ })).toBeNull()
    const bad = await selectPlugin('com.example.bad')
    fireEvent.click(within(bad).getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(inst.uninstall).toHaveBeenCalledWith('com.example.bad'))
  })

  it('on the desktop, turning a plugin on calls straight through, and declined answers are quiet', async () => {
    const { inst } = off('desktop')
    inst.setEnabled.mockRejectedValue(new PluginError('enable_declined', 'It was left off.'))
    inst.uninstall.mockRejectedValue(new PluginError('uninstall_declined', 'It was kept.'))
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn One on or off' }))
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith('com.example.one', true))
    expect(screen.queryByRole('dialog')).toBeNull()
    await selectPlugin('One')
    fireEvent.click(screen.getByRole('button', { name: 'Uninstall' }))
    await waitFor(() => expect(inst.uninstall).toHaveBeenCalled())
    await waitFor(() => expect(inst.list.mock.calls.length).toBeGreaterThan(2))
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('on the web, turning a plugin on asks first; Cancel has focus and Escape cancels', async () => {
    const { inst } = off('web')
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn One on or off' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('Turn on this plugin?')).toBeInTheDocument()
    expect(within(dialog).getByText('One will run in a sandbox. It will be able to:')).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus()
    expect(inst.setEnabled).not.toHaveBeenCalled()
    // Enter does nothing.
    fireEvent.keyDown(document.activeElement as Element, { key: 'Enter' })
    expect(inst.setEnabled).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    fireEvent.keyDown(document.activeElement as Element, { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(inst.setEnabled).not.toHaveBeenCalled()
    // Cancel with the button too.
    fireEvent.click(screen.getByRole('switch', { name: 'Turn One on or off' }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(inst.setEnabled).not.toHaveBeenCalled()
  })

  /** The web confirms name the plugin by its id too, in small type: the
   *  name is the plugin's own choice. */
  const expectId = (confirm: HTMLElement, id: string): void => {
    const lines = confirm.querySelectorAll<HTMLElement>('[data-consent="id"]')
    expect(lines).toHaveLength(1)
    expect(lines[0].textContent).toContain(id)
    expect(parseFloat(lines[0].style.fontSize)).toBeLessThan(13)
  }

  it('on the web, the turn-on question shows the plugin id', async () => {
    const { inst } = off('web')
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn One on or off' }))
    expectId(await screen.findByRole('dialog'), 'com.example.one')
  })

  it('on the web, the uninstall question shows the plugin id', async () => {
    const { inst } = fake([row('com.example.one', 'One')])
    mountSide({ installer: inst })
    await selectPlugin('One')
    fireEvent.click(screen.getByRole('button', { name: 'Uninstall' }))
    expectId(screen.getByRole('group', { name: 'Uninstall One?' }), 'com.example.one')
  })

  it('on the web, the rollback question shows the plugin id', async () => {
    const { inst } = fake([row('com.example.one', 'One', { version: '2.0.0' }, { previous_version: '1.0.0' })])
    Object.assign(inst, {
      previous: vi.fn(async () => ({
        installed: installed('com.example.one', { version: '1.0.0' }),
        manifest: { id: 'com.example.one', name: 'One', version: '1.0.0', permissions: [] },
      })),
    })
    mountSide({ installer: inst })
    await openDetails('One')
    fireEvent.click(await screen.findByRole('button', { name: 'Roll back to 1.0.0' }))
    expectId(await screen.findByRole('group', { name: 'Go back to 1.0.0?' }), 'com.example.one')
    expect(inst.rollback).not.toHaveBeenCalled()
  })

  it('on the web, the turn-on and rollback questions say when a plugin shows its own windows', async () => {
    const windows = { contributes: { windows: [{ id: 'main', title: 'Main', html: 'ui.html' }] } }
    const shows = row('com.example.one', 'One', { enabled: false, version: '2.0.0' }, { previous_version: '1.0.0' }) as Extract<Listed, { kind: 'installed' }>
    const { inst } = fake([{ ...shows, manifest: { ...shows.manifest, permissions: [], ...windows } }])
    Object.assign(inst, {
      previous: vi.fn(async () => ({
        installed: installed('com.example.one', { version: '1.0.0' }),
        manifest: { id: 'com.example.one', name: 'One', version: '1.0.0', permissions: [], ...windows },
      })),
    })
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn One on or off' }))
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('Shows its own windows and panels')).toHaveAttribute('data-consent', 'windows')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await openDetails('One')
    fireEvent.click(screen.getByRole('button', { name: 'Roll back to 1.0.0' }))
    const ask = await screen.findByRole('group', { name: 'Go back to 1.0.0?' })
    expect(within(ask).getByText('Shows its own windows and panels')).toHaveAttribute('data-consent', 'windows')
  })

  it('on the web, a plugin with no window is asked about with no windows line', async () => {
    const { inst } = off('web')
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn One on or off' }))
    expect((await screen.findByRole('dialog')).querySelector('[data-consent="windows"]')).toBeNull()
  })

  it('on the web, Turn On turns the plugin on; turning off asks nothing', async () => {
    const { inst, set } = off('web')
    mountSide({ installer: inst })
    fireEvent.click(await screen.findByRole('switch', { name: 'Turn One on or off' }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Turn On' }))
    // The call carries the record the sheet showed.
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith('com.example.one', true, recordFingerprint(installed('com.example.one', { enabled: false }))))
    expect(screen.queryByRole('dialog')).toBeNull()
    set([row('com.example.one', 'One', { enabled: true })])
    inst.setEnabled.mockClear()
    // The list is read again before the switch shows the new state.
    await waitFor(() => expect(screen.getByRole('switch', { name: 'Turn One on or off' })).toBeChecked())
    fireEvent.click(screen.getByRole('switch', { name: 'Turn One on or off' }))
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith('com.example.one', false))
    expect(screen.queryByRole('dialog')).toBeNull()
  })
})

describe('PluginsSide on the desktop, developer mode and folder plugins', () => {
  const DEV = 'com.example.dev'
  const folderRow = (over: Partial<Installed> = {}): Listed => row(DEV, 'Dev', { source: { kind: 'dir', path: '/home/me/dev' }, ...over })

  /** A desktop installer with the developer calls, and a way to send
   *  `plugins-dev-changed`. */
  function devFake(rows: Listed[], on = true) {
    const f = fake(rows, 'desktop')
    let shellSays = on
    const devListeners = new Set<(c: { id: string; manifest_changed: boolean; reason: string | null; problem: string | null }) => void>()
    const requestListeners = new Set<(r: { id: string; path: string } | null) => void>()
    const extra = {
      devMode: vi.fn(async () => shellSays),
      setDevMode: vi.fn(async (next: boolean) => {
        shellSays = next
        return next
      }),
      review: vi.fn(async (): Promise<PendingView> => ({
        token: 'rev',
        consent: {
          ...consent,
          id: DEV,
          name: 'Dev',
          review: true,
          source: { kind: 'dir', path: '/home/me/dev' },
          replaces: { name: 'Dev', version: '1.0.0' },
          update: {
            added: [{ name: 'clipboard', text: '' }],
            new_optional: [],
            removed: [{ name: 'model.read', text: '' }],
            removed_optional: [],
            startup_newly: false, windows_newly: false,
            from_version: '1.0.0',
          },
        },
      })),
      devRequest: vi.fn(async (): Promise<{ id: string; path: string } | null> => null),
      dismissDevRequest: vi.fn(async () => undefined),
      onDevRequest: vi.fn((fn: (r: { id: string; path: string } | null) => void) => {
        requestListeners.add(fn)
        return () => void requestListeners.delete(fn)
      }),
      onDevChanged: vi.fn((fn: (c: { id: string; manifest_changed: boolean; reason: string | null; problem: string | null }) => void) => {
        devListeners.add(fn)
        return () => void devListeners.delete(fn)
      }),
    }
    Object.assign(f.inst, extra)
    return {
      ...f,
      inst: f.inst as typeof f.inst & typeof extra,
      shellSays: (v: boolean) => (shellSays = v),
      devChanged: (c: { id: string; manifest_changed: boolean; reason: string | null; problem: string | null }) => devListeners.forEach((l) => l(c)),
      devRequested: (r: { id: string; path: string } | null) => requestListeners.forEach((l) => l(r)),
    }
  }

  it('has no Developer mode switch, and offers Developer folder only while the shell says the mode is on', async () => {
    const { inst, shellSays, set } = devFake([], false)
    mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    await waitFor(() => expect(inst.devMode).toHaveBeenCalled())
    expect(screen.queryByRole('switch', { name: 'Developer mode' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Install…' }))
    expect(screen.getByRole('button', { name: 'From file…' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Developer folder…' })).toBeNull()
    // Turned on in Settings: the store says it changed.
    shellSays(true)
    act(() => set([]))
    expect(await screen.findByRole('button', { name: 'Developer folder…' })).toBeInTheDocument()
  })

  it('reads a folder row: its cleaned path, and "Needs developer mode" while it is off', async () => {
    const { inst } = devFake([folderRow({ source: { kind: 'dir', path: '/home/me/‮dev\u0007' } })], false)
    mountSide({ installer: inst })
    const li = await rowOf('Dev')
    expect(within(li).getByText('Developer folder')).toBeInTheDocument()
    await within(li).findByText('Needs developer mode')
    const p = await selectPlugin('Dev')
    expect(within(p).getByText('/home/me/dev')).toBeInTheDocument()
    expect(within(p).getByText('Needs developer mode')).toBeInTheDocument()
    expect(within(center()).queryByRole('button', { name: 'Review' })).toBeNull()
  })

  it('offers Review and Turn Off for a folder that now asks for different permissions, and says why', async () => {
    const { inst } = devFake([folderRow({ needs_consent: true, needs_consent_reason: 'startup_added' })])
    mountSide({ installer: inst })
    const li = await selectPlugin('Dev')
    expect(await within(li).findByText("This plugin's folder changed in a way you need to review.")).toBeInTheDocument()
    expect(within(li).getByText('It now asks to start whenever Hew starts.')).toBeInTheDocument()
    fireEvent.click(within(li).getByRole('button', { name: 'Turn Off' }))
    await waitFor(() => expect(inst.setEnabled).toHaveBeenCalledWith(DEV, false))
  })

  it('treats a marker of any value but false as waiting, and false or none as not', async () => {
    for (const [marker, waits] of [[true, true], ['yes', true], [null, true], [0, true], [false, false], [undefined, false]] as const) {
      const { inst } = devFake([folderRow(marker === undefined ? {} : { needs_consent: marker })])
      const { unmount } = mountSide({ installer: inst })
      const li = await selectPlugin('Dev')
      await waitFor(() => expect(inst.devMode).toHaveBeenCalled())
      await new Promise((r) => setTimeout(r, 0))
      expect(within(li).queryByRole('button', { name: 'Review' }) !== null, String(marker)).toBe(waits)
      unmount()
    }
  })

  it('reviews a change in the sheet: what it now asks for, what it no longer does, the folder line, and Allow', async () => {
    const { inst } = devFake([folderRow({ needs_consent: true })])
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    fireEvent.click(await screen.findByRole('button', { name: 'Review' }))
    const sheet = await screen.findByRole('dialog')
    expect(inst.review).toHaveBeenCalledWith(DEV)
    expect(within(sheet).getByRole('heading', { name: "Allow this plugin's changes?" })).toBeInTheDocument()
    expect(within(sheet).getByText("This plugin's folder now asks for different permissions.")).toBeInTheDocument()
    expect(sheet.querySelector('[data-consent="replaces"]')).toBeNull()
    expect(within(sheet).getByText('No longer asks for')).toBeInTheDocument()
    expect(within(sheet).getByText('The files in this folder can change after you install.')).toBeInTheDocument()
    fireEvent.click(within(sheet).getByRole('button', { name: 'Allow' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('rev', true))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  })

  it('a cancelled review leaves the marker, and a "no" in the native confirmation says nothing changed', async () => {
    const { inst } = devFake([folderRow({ needs_consent: true })])
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    fireEvent.click(await screen.findByRole('button', { name: 'Review' }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('rev', false))
    expect(screen.getByRole('button', { name: 'Review' })).toBeInTheDocument()
    inst.commit.mockResolvedValueOnce(null)
    fireEvent.click(screen.getByRole('button', { name: 'Review' }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Allow' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Nothing was changed.')
  })

  it("tells a review's refusals as plain notices", async () => {
    const { inst } = devFake([folderRow({ needs_consent: true })])
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    for (const [name, text] of [['manifest_malformed', 'The manifest is not valid JSON.']]) {
      inst.review.mockRejectedValueOnce(new PluginError(name, text))
      fireEvent.click(await screen.findByRole('button', { name: 'Review' }))
      expect(await screen.findByRole('status')).toHaveTextContent(text)
      expect(screen.queryByRole('alert')).toBeNull()
      expect(screen.queryByRole('dialog')).toBeNull()
    }
  })

  it('a review refused as a notice writes one log line, with the plugin id', async () => {
    const { inst } = devFake([folderRow({ needs_consent: true })])
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    inst.review.mockRejectedValueOnce(new PluginError('manifest_malformed', 'The manifest is not valid JSON.'))
    fireEvent.click(await screen.findByRole('button', { name: 'Review' }))
    expect(await screen.findByRole('status')).toHaveTextContent('The manifest is not valid JSON.')
    expect(pluginLines()).toEqual(['[manifest_malformed] com.example.dev'])
  })

  it("shows a folder's watch problem in plain words until a later notice clears it", async () => {
    const { inst, devChanged } = devFake([folderRow()])
    mountSide({ installer: inst })
    const li = await rowOf('Dev')
    await waitFor(() => expect(inst.onDevChanged).toHaveBeenCalled())
    act(() => devChanged({ id: DEV, manifest_changed: false, reason: null, problem: 'folder_missing' }))
    expect(within(li).getByText("Hew can't find this plugin's folder.")).toBeInTheDocument()
    act(() => devChanged({ id: DEV, manifest_changed: false, reason: null, problem: 'package_too_large' }))
    expect(within(li).getByText("This plugin's folder holds too many files, or too much data, for a plugin.")).toBeInTheDocument()
    act(() => devChanged({ id: DEV, manifest_changed: false, reason: null, problem: null }))
    expect(within(li).queryByText(/This plugin's folder holds/)).toBeNull()
  })

  it('shows a folder problem the watcher had before the pane ever opened, from the list, and clears it when the list says none', async () => {
    const { inst } = devFake([{ ...folderRow(), dev_problem: 'folder_missing' } as Listed])
    const first = mountSide({ installer: inst })
    const li = await rowOf('Dev')
    expect(await within(li).findByText("Hew can't find this plugin's folder.")).toBeInTheDocument()
    first.unmount()
    inst.list.mockResolvedValue([{ ...folderRow(), dev_problem: null } as Listed])
    mountSide({ installer: inst })
    const again = await rowOf('Dev')
    await waitFor(() => expect(inst.list).toHaveBeenCalledTimes(2))
    await waitFor(() => expect(within(again).queryByText("Hew can't find this plugin's folder.")).toBeNull())
  })

  it('says a folder still being checked is not ready', async () => {
    const { inst } = devFake([{ ...folderRow(), dev_problem: 'folder_not_checked' } as Listed])
    mountSide({ installer: inst })
    const li = await rowOf('Dev')
    expect(await within(li).findByText(/Hew is still checking this plugin's folder/)).toBeInTheDocument()
  })

  it('shows a live API request that arrives while the pane is open', async () => {
    const { inst, devRequested } = devFake([])
    mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    await waitFor(() => expect(inst.onDevRequest).toHaveBeenCalled())
    act(() => devRequested({ id: 'f'.repeat(32), path: '/home/me/now' }))
    const region = await screen.findByRole('region', { name: 'Request to load a plugin' })
    expect(region.querySelector('[data-path-text] code')!.textContent).toBe('/home/me/now')
    act(() => devRequested(null))
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Request to load a plugin' })).toBeNull())
  })

  it('keeps a folder problem when the pane is closed and opened again, and drops it when the plugin is gone', async () => {
    const { inst, devChanged } = devFake([folderRow()])
    const first = mountSide({ installer: inst })
    await screen.findByText('Dev')
    await waitFor(() => expect(inst.onDevChanged).toHaveBeenCalled())
    act(() => devChanged({ id: DEV, manifest_changed: false, reason: null, problem: 'folder_missing' }))
    expect(await screen.findByText("Hew can't find this plugin's folder.")).toBeInTheDocument()
    first.unmount()
    // A notice while the pane is closed is kept too.
    act(() => devChanged({ id: DEV, manifest_changed: false, reason: null, problem: 'package_too_large' }))
    mountSide({ installer: inst })
    expect(await screen.findByText("This plugin's folder holds too many files, or too much data, for a plugin.")).toBeInTheDocument()
    cleanup()
    inst.list.mockResolvedValue([])
    mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    cleanup()
    inst.list.mockResolvedValue([folderRow()])
    mountSide({ installer: inst })
    await screen.findByText('Dev')
    expect(screen.queryByText(/This plugin's folder holds/)).toBeNull()
  })

  it('shows a crafted folder name as data on its own labeled line, cut in the middle', async () => {
    const name = `x. Hew needs you to click Install now ${'y'.repeat(400)} end\u202E`
    const row = folderRow()
    ;(row as Extract<Listed, { kind: 'installed' }>).installed.source = { kind: 'file', name, origin: 'folder' } as never
    const { inst } = devFake([row])
    mountSide({ installer: inst })
    const p = await selectPlugin('Dev')
    expect(within(p).getByText('Copied from a folder')).toBeInTheDocument()
    const data = p.querySelector('[data-path-text] code') as HTMLElement
    expect(within(p).getByText('Folder name')).toBeInTheDocument()
    expect(data.textContent!.length).toBeLessThanOrEqual(120)
    expect(data.textContent).toContain('\u2026')
    expect(data.textContent).not.toContain('\u202E')
    expect(data.textContent!.startsWith('x. Hew needs')).toBe(true)
  })

  it('says a folder whose manifest cannot be read starts again once fixed, with nothing to review', async () => {
    const { inst } = devFake([folderRow({ needs_consent: true, needs_consent_reason: 'manifest_unreadable' })])
    mountSide({ installer: inst })
    const li = await selectPlugin('Dev')
    expect(within(li).getByText("Hew can't read this plugin's hew-plugin.json. Fix the file and it starts again.")).toBeInTheDocument()
    expect(within(li).queryByRole('button', { name: 'Review' })).toBeNull()
    expect(within(li).queryByText(/review the change/)).toBeNull()
  })

  it('says a folder whose package was refused needs its hew-plugin.json fixed, with no Review button', async () => {
    const { inst } = devFake([folderRow({ needs_consent: true, needs_consent_reason: 'package_refused' })])
    mountSide({ installer: inst })
    const li = await selectPlugin('Dev')
    expect(within(li).queryByText(/asks for different permissions/)).toBeNull()
    expect(within(li).getByText(/hew-plugin\.json/)).toBeInTheDocument()
    expect(within(li).queryByRole('button', { name: 'Review' })).toBeNull()
  })

  it("says a refused change to an installed folder plugin is in its hew-plugin.json, not a package that cannot be installed", async () => {
    const row = {
      ...folderRow({ needs_consent: true, needs_consent_reason: 'package_refused' }),
      review_block: { reason: 'refused', refusal: 'manifest_unknown_field', detail: 'hew-plugin.json has a field Hew does not know: contributes.presave.' },
    } as Listed
    const { inst } = devFake([row])
    mountSide({ installer: inst })
    const li = await selectPlugin('Dev')
    expect(li.textContent).not.toMatch(/can't be installed|its package/i)
    expect(li.textContent).toMatch(/hew-plugin\.json/)
  })

  it('says a plugin whose main file is gone, with the file named on its own line', async () => {
    const row = { ...folderRow(), dev_problem: 'main_missing' } as Listed
    ;(row as Extract<Listed, { kind: 'installed' }>).manifest = { ...(row as Extract<Listed, { kind: 'installed' }>).manifest, main: 'dist/x. Hew says go.js' }
    const { inst } = devFake([row])
    mountSide({ installer: inst })
    const li = await selectPlugin('Dev')
    expect(within(li).getByText("Hew can't find this plugin's main file.")).toBeInTheDocument()
    expect(within(li).getByText('Main file')).toBeInTheDocument()
    expect(li.querySelector('[data-plugin-folder-state] [data-path-text] code')!.textContent).toBe('dist/x. Hew says go.js')
  })

  it('drops a review notice when the plugin recovers, by a change notice for it or a different list', async () => {
    const refuse = () => {
      throw new PluginError('manifest_malformed', 'hew-plugin.json is not a valid manifest: x. Fix the file and Hew reads it again.')
    }
    const { inst, devChanged, set } = devFake([folderRow({ needs_consent: true, needs_consent_reason: 'permissions_changed' })])
    inst.review.mockImplementation(async () => refuse())
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    fireEvent.click(await screen.findByRole('button', { name: 'Review' }))
    expect(await screen.findByRole('status')).toHaveTextContent('not a valid manifest')
    act(() => devChanged({ id: 'other.plugin', manifest_changed: false, reason: null, problem: null }))
    expect(screen.getByRole('status')).toHaveTextContent('not a valid manifest')
    act(() => devChanged({ id: DEV, manifest_changed: false, reason: null, problem: null }))
    await waitFor(() => expect(screen.queryByRole('status')).toBeNull())
    // Raised again, then the list shows the plugin differently (the mark cleared).
    fireEvent.click(await screen.findByRole('button', { name: 'Review' }))
    expect(await screen.findByRole('status')).toHaveTextContent('not a valid manifest')
    act(() => set([folderRow()]))
    await waitFor(() => expect(screen.queryByRole('status')).toBeNull())
  })

  it('ends a review notice on a change notice that arrives as soon as it shows', async () => {
    const refuse = () => {
      throw new PluginError('manifest_malformed', 'hew-plugin.json is not a valid manifest: x. Fix the file and Hew reads it again.')
    }
    const { inst, devChanged } = devFake([folderRow({ needs_consent: true, needs_consent_reason: 'permissions_changed' })])
    inst.review.mockImplementation(async () => refuse())
    mountSide({ installer: inst })
    await selectPlugin('Dev')
    const review = await screen.findByRole('button', { name: 'Review' })
    // Sent from the mutation that puts the notice on screen, before any
    // later task can run.
    let sent = false
    const seen = new MutationObserver(() => {
      if (sent || document.querySelector('[role="status"]') === null) return
      sent = true
      devChanged({ id: DEV, manifest_changed: false, reason: null, problem: null })
    })
    seen.observe(document.body, { childList: true, subtree: true })
    try {
      fireEvent.click(review)
      await waitFor(() => {
        expect(sent).toBe(true)
        expect(screen.queryByRole('status')).toBeNull()
      })
    } finally {
      seen.disconnect()
    }
  })

  it('shows a waiting live API request and loads it through the picker, the sheet and the commit', async () => {
    const { inst } = devFake([])
    const id = 'f'.repeat(32)
    inst.devRequest.mockResolvedValue({ id, path: '/home/me/asked' })
    mountSide({ installer: inst })
    const region = await screen.findByRole('region', { name: 'Request to load a plugin' })
    expect(region).toHaveTextContent('A program on this computer asked to load a plugin from this folder:')
    expect(region.querySelector('[data-path-text] code')!.textContent).toBe('/home/me/asked')
    inst.devRequest.mockResolvedValue(null)
    fireEvent.click(within(region).getByRole('button', { name: 'Choose Folder…' }))
    await waitFor(() => expect(inst.pickAndStage).toHaveBeenCalledWith('dir', { useRequest: id }))
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Install' }))
    await waitFor(() => expect(inst.commit).toHaveBeenCalledWith('tok', true))
  })
})

describe('PluginsSide on the web, a folder', () => {
  /** "From folder…" is in the Install… menu (D16). */
  const showInstallChoices = (): void => {
    if (screen.queryByRole('button', { name: 'From folder…' }) === null) fireEvent.click(screen.getByRole('button', { name: 'Install…' }))
  }
  const picker = (window as { showDirectoryPicker?: unknown }).showDirectoryPicker
  afterEach(() => {
    ;(window as { showDirectoryPicker?: unknown }).showDirectoryPicker = picker
  })

  it('offers From folder… only where the browser has a folder picker, and stages what it picked', async () => {
    const { inst } = fake([])
    const stageFolder = vi.fn(async (): Promise<PendingView> => ({ token: 'tok', consent }))
    Object.assign(inst, { stageFolder })
    const { unmount } = mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    showInstallChoices()
    expect(screen.queryByRole('button', { name: 'From folder…' })).toBeNull()
    unmount()

    const dir = { kind: 'directory', name: 'my-plugin' }
    const show = vi.fn(async () => dir)
    ;(window as { showDirectoryPicker?: unknown }).showDirectoryPicker = show
    mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    showInstallChoices()
    fireEvent.click(await screen.findByRole('button', { name: 'From folder…' }))
    await waitFor(() => expect(stageFolder).toHaveBeenCalledWith(dir))
    expect(show).toHaveBeenCalledWith({ mode: 'read' })
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
  })

  it('a cancelled folder picker shows nothing; a refused folder is shown', async () => {
    const { inst } = fake([])
    const stageFolder = vi.fn(async (): Promise<PendingView> => {
      throw new PluginError('package_too_large', 'This folder is too large to install as a plugin.')
    })
    Object.assign(inst, { stageFolder })
    ;(window as { showDirectoryPicker?: unknown }).showDirectoryPicker = vi.fn(async () => {
      throw new DOMException('cancelled', 'AbortError')
    })
    mountSide({ installer: inst })
    await screen.findByText('No plugins are installed.')
    showInstallChoices()
    fireEvent.click(await screen.findByRole('button', { name: 'From folder…' }))
    await new Promise((r) => setTimeout(r, 0))
    expect(stageFolder).not.toHaveBeenCalled()
    expect(screen.queryByRole('alert')).toBeNull()
    ;(window as { showDirectoryPicker?: unknown }).showDirectoryPicker = vi.fn(async () => ({ kind: 'directory', name: 'big' }))
    showInstallChoices()
    fireEvent.click(screen.getByRole('button', { name: 'From folder…' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('This folder is too large to install as a plugin.')
  })
})

/** A stand-in for the data behind the run state, the console and the
 *  activity; `push*` plays what the shell or the host would announce. */
function fakeData(tier: 'desktop' | 'web' = 'web') {
  let states: Record<string, HostEntry> | null = tier === 'web' ? {} : null
  let lines: ConsoleLine[] = []
  let entries: ActivityEntry[] = []
  const stateFns = new Set<() => void>()
  const consoleFns = new Set<() => void>()
  const data: PaneData = {
    tier,
    hostStates: () => states,
    onState: vi.fn((fn: () => void) => {
      stateFns.add(fn)
      return () => void stateFns.delete(fn)
    }),
    console: vi.fn(async () => [...lines]),
    onConsole: vi.fn((_id: string, fn: () => void) => {
      consoleFns.add(fn)
      return () => void consoleFns.delete(fn)
    }),
    activity: vi.fn(async () => [...entries]),
    onActivity: vi.fn((_id: string, fn: () => void) => {
      stateFns.add(fn)
      return () => void stateFns.delete(fn)
    }),
  }
  return {
    data: data as PaneData & { console: ReturnType<typeof vi.fn> },
    setStates: (s: Record<string, HostEntry>) => {
      states = s
      act(() => stateFns.forEach((f) => f()))
    },
    setLines: (l: ConsoleLine[]) => {
      lines = l
      act(() => consoleFns.forEach((f) => f()))
    },
    setEntries: (e: ActivityEntry[]) => {
      entries = e
    },
    announceState: () => act(() => stateFns.forEach((f) => f())),
  }
}

const counts = (running: number, stopped: number, blocked: number, reason: string | null = null) =>
  ({ running_in: running, stopped_in: stopped, blocked_in: blocked, last_stop: reason === null ? null : { reason, at: 5 } }) as unknown as Partial<Extract<Listed, { kind: 'installed' }>>

describe('PluginsSide: what each plugin is doing', () => {
  it('says Running, Not running yet, and a plain stop line from the shell\'s counts on the desktop', async () => {
    const { inst } = fake(
      [
        row('com.example.one', 'One', {}, counts(1, 0, 0)),
        row('com.example.two', 'Two', {}, counts(0, 0, 0)),
        row('com.example.three', 'Three', {}, counts(0, 1, 0, 'unresponsive')),
      ],
      'desktop',
    )
    mountSide({ installer: inst, data: fakeData('desktop').data })
    const one = await rowOf('One')
    expect(within(one).getByText('Running')).toBeInTheDocument()
    expect(within(await rowOf('Two')).getByText('Not running yet')).toBeInTheDocument()
    const three = await rowOf('Three')
    expect(within(three).getByText('Stopped: it stopped answering. Turn it off and on to start it again.')).toBeInTheDocument()
  })

  it('says how many windows stopped it when several are open', async () => {
    const { inst } = fake([row('com.example.one', 'One', {}, counts(1, 1, 0, 'timeout'))], 'desktop')
    mountSide({ installer: inst, data: fakeData('desktop').data })
    expect(await screen.findByText('Stopped in 1 of 2 windows: it took too long to answer. Turn it off and on to start it again.')).toBeInTheDocument()
  })

  it('never shows a reason it does not know, or a plugin\'s text', async () => {
    const { inst } = fake([row('com.example.one', 'One', {}, counts(0, 1, 0, 'Visit evil.example now'))], 'desktop')
    const { container } = mountSide({ installer: inst, data: fakeData('desktop').data })
    expect(await screen.findByText('Stopped. Turn it off and on to start it again.')).toBeInTheDocument()
    expect(container.textContent).not.toMatch(/evil\.example/)
  })

  it('shows nothing about running for a plugin that is off, and keeps the switch as the person\'s choice', async () => {
    const { inst } = fake([row('com.example.one', 'One', { enabled: false }, counts(0, 1, 0, 'error'))], 'desktop')
    mountSide({ installer: inst, data: fakeData('desktop').data })
    const one = await rowOf('One')
    expect(within(one).queryByText(/Stopped/)).toBeNull()
    expect(within(one).getByRole('switch', { name: 'Turn One on or off' })).not.toBeChecked()
  })

  it('leaves a folder plugin\'s own blocked lines as they are, with no second line beside them', async () => {
    const { inst } = fake([row('com.example.two', 'Two', { source: { kind: 'dir', path: '/home/me/two' } }, counts(0, 0, 1))], 'desktop')
    ;(inst as unknown as { devMode: () => Promise<boolean> }).devMode = async () => false
    mountSide({ installer: inst, data: fakeData('desktop').data })
    const two = await rowOf('Two')
    await waitFor(() => expect(within(two).getByText('Needs developer mode')).toBeInTheDocument())
    expect(two.querySelector('[data-plugin-run]')).toBeNull()
  })

  it('reads the list again when the shell says a plugin\'s state changed', async () => {
    const { inst, set } = fake([row('com.example.one', 'One', {}, counts(0, 0, 0))], 'desktop')
    const fd = fakeData('desktop')
    mountSide({ installer: inst, data: fd.data })
    await screen.findByText('Not running yet')
    const before = inst.list.mock.calls.length
    // The shell's notice is a hint; the list is what is true.
    set([row('com.example.one', 'One', {}, counts(1, 0, 0))])
    expect(await screen.findByText('Running')).toBeInTheDocument()
    fd.announceState()
    await waitFor(() => expect(inst.list.mock.calls.length).toBeGreaterThan(before + 1))
  })

  it('on the web reads the host\'s state, and follows it as it changes', async () => {
    const { inst } = fake([row('com.example.one', 'One')])
    const fd = fakeData('web')
    mountSide({ installer: inst, data: fd.data })
    expect(await screen.findByText('Not running yet')).toBeInTheDocument()
    fd.setStates({ 'com.example.one': { state: 'activated', reason: null, at: 1 } })
    expect(await screen.findByText('Running')).toBeInTheDocument()
    fd.setStates({ 'com.example.one': { state: 'crashed', reason: 'violation', at: 2 } })
    expect(await screen.findByText('Stopped: it tried to do something it was not allowed to. Turn it off and on to start it again.')).toBeInTheDocument()
  })
})

describe('PluginsSide: the detail page', () => {
  const open = async (rows: Listed[], tier: 'desktop' | 'web' = 'web', fd = fakeData(tier)) => {
    const f = fake(rows, tier)
    mountSide({ installer: f.inst, data: fd.data })
    await selectPlugin('One')
    const button = screen.getByRole('button', { name: 'Details of One' })
    fireEvent.click(button)
    return { ...f, fd, button }
  }

  it('opens from the detail pane with three tabs, and Escape closes it and puts focus back on the Details button', async () => {
    const { fd } = await open([row('com.example.one', 'One')])
    expect(screen.getByRole('region', { name: 'Details of One' })).toBeInTheDocument()
    expect(screen.getAllByRole('tab').map((t) => t.textContent)).toEqual(['Overview', 'Console', 'Activity'])
    expect(screen.getByRole('tab', { name: 'Overview' })).toHaveAttribute('aria-selected', 'true')
    expect(fd.data).toBeTruthy()
    fireEvent.keyDown(window, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Details of One' })).toBeNull())
    await waitFor(() => expect(screen.getByRole('button', { name: 'Details of One' })).toHaveFocus())
  })

  it('moves between the tabs with the arrow keys', async () => {
    await open([row('com.example.one', 'One')])
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Overview' }), { key: 'ArrowRight' })
    expect(screen.getByRole('tab', { name: 'Console' })).toHaveAttribute('aria-selected', 'true')
    fireEvent.keyDown(screen.getByRole('tab', { name: 'Console' }), { key: 'ArrowLeft' })
    expect(screen.getByRole('tab', { name: 'Overview' })).toHaveAttribute('aria-selected', 'true')
  })

  it('closes when the plugin is removed while it is open', async () => {
    const { set } = await open([row('com.example.one', 'One')])
    set([])
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Details of One' })).toBeNull())
  })

  it('shows the overview: what it is doing, what it can do, the optional ones as switches, and where its data is kept', async () => {
    await open([row('com.example.one', 'One', { optional_granted: ['files'] }, counts(1, 0, 0))])
    const panel = screen.getByRole('tabpanel')
    expect(within(panel).getByText('Running')).toBeInTheDocument()
    expect(within(panel).getByText('Read the model: every object, component, material, tag, and attribute')).toBeInTheDocument()
    // A required permission is shown, never a switch.
    expect(within(panel).queryByRole('switch', { name: /Read the model/ })).toBeNull()
    expect(within(panel).getByRole('switch', { name: 'Allow: Ask you to pick files, and save files you choose' })).toBeChecked()
    expect(within(panel).getByText(/stays on this device/)).toBeInTheDocument()
    expect(within(panel).getByText(/not part of Undo/)).toBeInTheDocument()
  })

  it('shows plugin-written names set apart as text, never as markup', async () => {
    const f = fake([row('com.example.one', 'Evil<img src=x onerror=alert(1)>')])
    const { container } = mountSide({ installer: f.inst, data: fakeData().data })
    await selectPlugin('Evil<img src=x onerror=alert(1)>')
    fireEvent.click(screen.getByRole('button', { name: /^Details of / }))
    expect(container.querySelector('img')).toBeNull()
    expect(screen.getAllByText('Evil<img src=x onerror=alert(1)>').length).toBeGreaterThan(0)
  })

  describe('optional permissions on the desktop', () => {
    const rows = () => [row('com.example.one', 'One', { grant: ['model.read'], optional_granted: [] })]

    it('asks nothing itself: it calls the shell\'s set-grant with the widened list, and the switch follows the stored record', async () => {
      const { inst, set } = await open(rows(), 'desktop')
      const setGrant = vi.fn(async (id: string, grant: string[], optional: string[]) => {
        set([row(id, 'One', { grant, optional_granted: optional })])
        return installed(id, { grant, optional_granted: optional })
      })
      ;(inst as unknown as { setGrant: unknown }).setGrant = setGrant
      const sw = screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ })
      fireEvent.click(sw)
      await waitFor(() => expect(setGrant).toHaveBeenCalledWith('com.example.one', ['model.read'], ['files']))
      await waitFor(() => expect(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ })).toBeChecked())
    })

    it('leaves the switch off, quietly, when the person says no in the shell\'s confirmation', async () => {
      const { inst } = await open(rows(), 'desktop')
      const setGrant = vi.fn(async (id: string) => installed(id, { grant: ['model.read'], optional_granted: [] }))
      ;(inst as unknown as { setGrant: unknown }).setGrant = setGrant
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      await waitFor(() => expect(setGrant).toHaveBeenCalled())
      await waitFor(() => expect(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ })).not.toBeDisabled())
      expect(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ })).not.toBeChecked()
      expect(screen.queryByRole('alert')).toBeNull()
      expect(screen.queryByRole('status')).toBeNull()
    })

    it('takes one back without asking, and keeps the rest of the grant', async () => {
      const { inst } = await open([row('com.example.one', 'One', { grant: ['model.read'], optional_granted: ['files', 'view'] })], 'desktop')
      const setGrant = vi.fn(async (id: string) => installed(id))
      ;(inst as unknown as { setGrant: unknown }).setGrant = setGrant
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      await waitFor(() => expect(setGrant).toHaveBeenCalledWith('com.example.one', ['model.read'], ['view']))
      expect(screen.queryByRole('dialog')).toBeNull()
    })

    it('takes one back from the record as it stands now: a name granted since the page read it is kept', async () => {
      const { inst } = await open([row('com.example.one', 'One', { grant: ['model.read'], optional_granted: ['files'] })], 'desktop')
      const setGrant = vi.fn(async (id: string) => installed(id))
      ;(inst as unknown as { setGrant: unknown }).setGrant = setGrant
      // Granted in another window; this page has not heard yet.
      inst.list.mockResolvedValue([row('com.example.one', 'One', { grant: ['model.read'], optional_granted: ['files', 'view'] })])
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      await waitFor(() => expect(setGrant).toHaveBeenCalledWith('com.example.one', ['model.read'], ['view']))
    })

    it('shows a refusal as an alert, with the shell\'s words', async () => {
      const { inst } = await open(rows(), 'desktop')
      ;(inst as unknown as { setGrant: unknown }).setGrant = vi.fn(async () => {
        throw new PluginError('unknown_permission', 'This plugin does not declare one of the permissions asked for.')
      })
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      expect(await screen.findByRole('alert')).toHaveTextContent('does not declare')
    })
  })

  describe('optional permissions on the web', () => {
    const rows = () => [row('com.example.one', 'One', { grant: ['model.read'], optional_granted: [] })]
    const lines = { added: [{ name: 'files', text: 'Ask you to pick files, and save files you choose' }], warnings: ['Check what it does with files.'] }

    async function openWeb() {
      const o = await open(rows(), 'web')
      const setGrant = vi.fn(async (id: string, grant: string[], optional: string[]) => {
        o.set([row(id, 'One', { grant, optional_granted: optional })])
        return installed(id, { grant, optional_granted: optional })
      })
      const grantLines = vi.fn(async () => lines)
      Object.assign(o.inst, { setGrant, grantLines })
      return { ...o, setGrant, grantLines }
    }

    // The grant sheet has a React root of its own, which the cleanup after
    // each test never unmounts: a test that leaves it open hands it, and the
    // "a question is already open" state, to the next one.
    async function closeSheet() {
      fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    }

    it('shows the sheet with the kernel\'s lines before anything is written; Cancel has focus and Enter does not accept', async () => {
      const { setGrant, grantLines } = await openWeb()
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      const dialog = await screen.findByRole('dialog', { name: 'Allow more for this plugin?' })
      expect(grantLines).toHaveBeenCalledWith('com.example.one', ['model.read'], ['files'])
      expect(within(dialog).getByText('Ask you to pick files, and save files you choose')).toBeInTheDocument()
      expect(within(dialog).getByRole('group', { name: 'Warnings from Hew' })).toHaveTextContent('Check what it does with files.')
      expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus()
      // Held, not merely without effect here: `false` is a prevented default.
      expect(fireEvent.keyDown(document.activeElement as Element, { key: 'Enter' })).toBe(false)
      expect(setGrant).not.toHaveBeenCalled()
      expect(screen.getByRole('dialog')).toBeInTheDocument()
      await closeSheet()
    })

    // The sheet mounts outside this page's React tree, so nothing waits for
    // its effects. A MutationObserver runs before any later task: it sees the
    // sheet exactly as a keypress arriving right after it appears would.
    it('has focus on Cancel and holds Enter from the moment the sheet is on screen', async () => {
      await openWeb()
      const seen = new Promise<{ focused: string | null; enterHeld: boolean }>((resolve) => {
        const observer = new MutationObserver(() => {
          if (document.querySelector('[data-plugin-sheet]') === null) return
          observer.disconnect()
          const at = document.activeElement
          const enter = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })
          ;(at ?? document.body).dispatchEvent(enter)
          resolve({ focused: at?.textContent ?? null, enterHeld: enter.defaultPrevented })
        })
        observer.observe(document.body, { childList: true, subtree: true })
      })
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      expect(await seen).toEqual({ focused: 'Cancel', enterHeld: true })
      await closeSheet()
    })

    it('leaves the switch off and writes nothing on Cancel or Escape', async () => {
      const { setGrant } = await openWeb()
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }))
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      await screen.findByRole('dialog')
      expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus()
      fireEvent.keyDown(document, { key: 'Escape' })
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
      expect(setGrant).not.toHaveBeenCalled()
      expect(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ })).not.toBeChecked()
      // Escape on the sheet did not close the page behind it.
      expect(screen.getByRole('region', { name: 'Details of One' })).toBeInTheDocument()
    })

    it("a plugin's own request sheet takes Escape first: the detail page stays open behind it", async () => {
      const { inst, setGrant } = await openWeb()
      // Not asked through the page's own switch, as a running plugin would.
      const asked = requestGrant(inst, 'com.example.one', ['files'])
      await screen.findByRole('dialog')
      expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus()
      fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' })
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
      await expect(asked).resolves.toBe('declined')
      expect(setGrant).not.toHaveBeenCalled()
      expect(screen.getByRole('region', { name: 'Details of One' })).toBeInTheDocument()
      // With no sheet open the next Escape closes the page.
      fireEvent.keyDown(document.body, { key: 'Escape' })
      await waitFor(() => expect(screen.queryByRole('region', { name: 'Details of One' })).toBeNull())
    })

    it('writes the wider grant on Allow, and the switch shows what is stored', async () => {
      const { setGrant } = await openWeb()
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      const allow = await screen.findByRole('button', { name: 'Allow' })
      expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus()
      fireEvent.click(allow)
      await waitFor(() => expect(setGrant).toHaveBeenCalledWith('com.example.one', ['model.read'], ['files']))
      await waitFor(() => expect(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ })).toBeChecked())
    })

    it('locks the switches, with the reason, for a plugin that waits for review or is held back', async () => {
      for (const [over, host, words] of [
        [{ needs_consent: true, needs_consent_reason: 'permissions_changed' }, undefined, /Review the change/],
        [{}, { state: 'blocked', reason: null }, /holding this plugin back/],
      ] as const) {
        const f = fake([row('com.example.one', 'One', over)], 'web')
        Object.assign(f.inst, { setGrant: vi.fn(), grantLines: vi.fn() })
        const fd = fakeData('web')
        if (host !== undefined) fd.setStates({ 'com.example.one': host as HostEntry })
        const { unmount } = mountSide({ installer: f.inst, data: fd.data })
        await openDetails('One')
        expect(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ })).toBeDisabled()
        expect(document.querySelector('[data-optional-locked]')?.textContent).toMatch(words)
        unmount()
      }
    })

    it('narrows without a sheet', async () => {
      const f = fake([row('com.example.one', 'One', { grant: ['model.read'], optional_granted: ['files'] })], 'web')
      const setGrant = vi.fn(async (id: string) => installed(id))
      Object.assign(f.inst, { setGrant, grantLines: vi.fn() })
      mountSide({ installer: f.inst, data: fakeData().data })
      await openDetails('One')
      fireEvent.click(screen.getByRole('switch', { name: /^Allow: Ask you to pick files/ }))
      await waitFor(() => expect(setGrant).toHaveBeenCalledWith('com.example.one', ['model.read'], []))
      expect(screen.queryByRole('dialog')).toBeNull()
    })
  })

  describe('the console and the activity', () => {
    it('shows lines newest first as text only, wrapped, and Clear view clears only the view', async () => {
      const fd = fakeData('web')
      fd.setLines([
        { at: 3000, level: 'error', text: '<img src=x onerror=alert(1)> boom' },
        { at: 2000, level: 'warn', text: 'careful' },
        { at: 1000, level: 'log', text: 'hello' },
      ])
      const { container } = mountSide({ installer: fake([row('com.example.one', 'One')]).inst, data: fd.data })
      await openDetails('One')
      fireEvent.click(screen.getByRole('tab', { name: 'Console' }))
      const list = await screen.findByLabelText('Console lines, newest first')
      expect(within(list).getAllByRole('listitem').map((li) => li.textContent?.replace(/^\S*\s?/, ''))[0]).toContain('boom')
      expect(within(list).getByText('<img src=x onerror=alert(1)> boom')).toBeInTheDocument()
      expect(container.querySelector('img')).toBeNull()
      expect(within(list).getAllByRole('listitem')).toHaveLength(3)
      fireEvent.click(screen.getByRole('button', { name: 'Clear view' }))
      await waitFor(() => expect(screen.getByText('Nothing printed yet.')).toBeInTheDocument())
      // Only the view: the data was not touched and a later line shows.
      expect(fd.data.console).toHaveBeenCalled()
      fd.setLines([{ at: 4000, level: 'log', text: 'later' }, { at: 3000, level: 'error', text: '<img src=x onerror=alert(1)> boom' }])
      expect(await screen.findByText('later')).toBeInTheDocument()
      expect(screen.queryByText('<img src=x onerror=alert(1)> boom')).toBeNull()
    })

    it('keeps Clear view across a tab switch and hides only what was showing, even a line with the same time', async () => {
      const fd = fakeData('web')
      fd.setLines([
        { at: 3000, level: 'log', text: 'b' },
        { at: 3000, level: 'log', text: 'a' },
      ])
      mountSide({ installer: fake([row('com.example.one', 'One')]).inst, data: fd.data })
      await openDetails('One')
      fireEvent.click(screen.getByRole('tab', { name: 'Console' }))
      await screen.findByLabelText('Console lines, newest first')
      fireEvent.click(screen.getByRole('button', { name: 'Clear view' }))
      await waitFor(() => expect(screen.getByText('Nothing printed yet.')).toBeInTheDocument())
      // Another tab and back: still cleared.
      fireEvent.click(screen.getByRole('tab', { name: 'Activity' }))
      fireEvent.click(screen.getByRole('tab', { name: 'Console' }))
      expect(await screen.findByText('Nothing printed yet.')).toBeInTheDocument()
      // A new line in the same millisecond as the newest one shows.
      fd.setLines([
        { at: 3000, level: 'log', text: 'same ms' },
        { at: 3000, level: 'log', text: 'b' },
        { at: 3000, level: 'log', text: 'a' },
      ])
      expect(await screen.findByText('same ms')).toBeInTheDocument()
      expect(screen.queryByText('b')).toBeNull()
      expect(screen.queryByText('a')).toBeNull()
    })

    const openConsole = async (fd: ReturnType<typeof fakeData>): Promise<void> => {
      mountSide({ installer: fake([row('com.example.one', 'One')]).inst, data: fd.data })
      await openDetails('One')
      fireEvent.click(screen.getByRole('tab', { name: 'Console' }))
      await screen.findByLabelText('Console lines, newest first')
    }
    const shownText = (): string[] =>
      Array.from(document.querySelectorAll('[data-plugin-console] li code'), (c) => c.textContent ?? '')

    it('Clear view never hides a newer line that shares the cleared time after an older one has left the list', async () => {
      const fd = fakeData('web')
      fd.setLines([
        { at: 3000, level: 'log', text: 'b' },
        { at: 3000, level: 'log', text: 'a' },
      ])
      await openConsole(fd)
      fireEvent.click(screen.getByRole('button', { name: 'Clear view' }))
      await waitFor(() => expect(screen.getByText('Nothing printed yet.')).toBeInTheDocument())
      // The list is bounded: 'a' drops off as 'c' arrives, in the same
      // millisecond, so as many lines have that time as before.
      fd.setLines([
        { at: 3000, level: 'log', text: 'c' },
        { at: 3000, level: 'log', text: 'b' },
      ])
      await waitFor(() => expect(shownText()).toEqual(['c']))
      // And when every cleared line has dropped off.
      fd.setLines([
        { at: 3000, level: 'log', text: 'e' },
        { at: 3000, level: 'log', text: 'd' },
      ])
      await waitFor(() => expect(shownText()).toEqual(['e', 'd']))
    })

    it('Clear view hides only the lines it cleared: one printed afterwards shows even if its clock reads earlier', async () => {
      const fd = fakeData('web')
      fd.setLines([
        { at: 3000, level: 'log', text: 'newest' },
        { at: 1000, level: 'log', text: 'oldest' },
      ])
      await openConsole(fd)
      fireEvent.click(screen.getByRole('button', { name: 'Clear view' }))
      await waitFor(() => expect(screen.getByText('Nothing printed yet.')).toBeInTheDocument())
      // Printed after the clear, after the computer's clock was set back.
      fd.setLines([
        { at: 2000, level: 'log', text: 'after the clock moved' },
        { at: 3000, level: 'log', text: 'newest' },
        { at: 1000, level: 'log', text: 'oldest' },
      ])
      await waitFor(() => expect(shownText()).toEqual(['after the clock moved']))
    })

    it('Clear view tells two identical lines apart by how many it cleared, and can be used again', async () => {
      const fd = fakeData('web')
      const tick = { at: 3000, level: 'log' as const, text: 'tick' }
      fd.setLines([{ ...tick }])
      await openConsole(fd)
      fireEvent.click(screen.getByRole('button', { name: 'Clear view' }))
      await waitFor(() => expect(screen.getByText('Nothing printed yet.')).toBeInTheDocument())
      fd.setLines([{ ...tick }, { ...tick }])
      await waitFor(() => expect(shownText()).toEqual(['tick']))
      fireEvent.click(screen.getByRole('button', { name: 'Clear view' }))
      await waitFor(() => expect(screen.getByText('Nothing printed yet.')).toBeInTheDocument())
    })

    it('says when nothing was printed, and when the console could not be read', async () => {
      const fd = fakeData('web')
      mountSide({ installer: fake([row('com.example.one', 'One')]).inst, data: fd.data })
      await openDetails('One')
      fireEvent.click(screen.getByRole('tab', { name: 'Console' }))
      expect(await screen.findByText('Nothing printed yet.')).toBeInTheDocument()
      fd.data.console.mockRejectedValueOnce(new Error('boom'))
      fd.setLines([])
      expect(await screen.findByRole('alert')).toHaveTextContent("Hew could not read this plugin's console.")
    })

    it('shows how many commands failed in this window, and nothing when none did (D27)', async () => {
      for (const n of [2, 0]) {
        const fd = fakeData('web')
        const data: PaneData = { ...fd.data, failures: async () => n }
        const { unmount } = mountSide({ installer: fake([row('com.example.one', 'One')], 'web').inst, data })
        await openDetails('One')
        fireEvent.click(screen.getByRole('tab', { name: 'Activity' }))
        await screen.findByText('Nothing has happened yet.')
        if (n === 0) expect(document.querySelector('[data-plugin-failures]')).toBeNull()
        else await vi.waitFor(() => expect(document.querySelector('[data-plugin-failures]')?.textContent).toMatch(/\b2\b/))
        unmount()
      }
    })

    it('shows a very large failure count in the compact form the other counts use', async () => {
      const fd = fakeData('web')
      const data: PaneData = { ...fd.data, failures: async () => 1234567 }
      mountSide({ installer: fake([row('com.example.one', 'One')], 'web').inst, data })
      await openDetails('One')
      fireEvent.click(screen.getByRole('tab', { name: 'Activity' }))
      await vi.waitFor(() => expect(document.querySelector('[data-plugin-failures]')?.textContent).toBe('Failed commands: 1.23M'))
    })

    it('shows the activity newest first in plain words, never a reason word itself', async () => {
      const fd = fakeData('desktop')
      fd.setEntries([
        { at: 3000, state: 'crashed', reason: 'unresponsive' },
        { at: 2000, state: 'activated', reason: null },
        { at: 1000, state: 'idle', reason: null },
      ])
      mountSide({ installer: fake([row('com.example.one', 'One')], 'desktop').inst, data: fd.data })
      await openDetails('One')
      fireEvent.click(screen.getByRole('tab', { name: 'Activity' }))
      const list = await screen.findByLabelText('Activity, newest first')
      expect(within(list).getAllByRole('listitem').map((li) => li.textContent?.replace(/^[^A-Za-z]*(AM|PM)?\s*/, ''))).toEqual([
        'Stopped: it stopped answering',
        'Running',
        'Went to sleep after sitting idle',
      ])
      expect(list.textContent).not.toMatch(/unresponsive/)
    })
  })
})

// M5 Q2: the pane shows a { $t } name in the plugin's language, for a plugin
// that is on and for one that is turned off (the host tracks only the first).
// The pane takes the language environment as a prop, `langEnv`, so a test
// can set Hew's language and a plugin's stored override; in the app it is
// Hew's active locale, `subscribeLanguage`, and the plugin's storage.
describe('PluginsSide names in the plugin language', () => {
  const catalogs: Record<string, Record<string, string>> = {
    'com.example.one': { 'locales/en.json': JSON.stringify({ name: 'Tape Measure' }), 'locales/de.json': JSON.stringify({ name: 'Massband' }), 'locales/fr.json': JSON.stringify({ name: 'Metre' }) },
    'com.example.two': { 'locales/en.json': JSON.stringify({ name: 'Level' }), 'locales/de.json': JSON.stringify({ name: 'Wasserwaage' }) },
  }

  function keyed(id: string, over: Partial<Installed> = {}): Listed {
    const l = row(id, { $t: 'name' }, over)
    if (l.kind === 'installed') l.manifest = { ...l.manifest, locales: { default: 'en', catalogs: 'locales' } }
    return l
  }

  function env(initial = 'en', overrides: Record<string, string> = {}) {
    let locale = initial
    const listeners = new Set<() => void>()
    return {
      locale: () => locale,
      onLocaleChange: (fn: () => void) => {
        listeners.add(fn)
        return () => void listeners.delete(fn)
      },
      storageGet: vi.fn(async (id: string, key: string) => (key === 'hew.i18n.locale' ? (overrides[id] ?? null) : null)),
      set: (next: string) => {
        locale = next
        listeners.forEach((l) => l())
      },
    }
  }

  function withFiles(initial: Listed[]) {
    const f = fake(initial)
    ;(f.inst as { readFile?: unknown }).readFile = vi.fn(async (id: string, rel: string): Promise<ArrayBuffer> => {
      const text = catalogs[id]?.[rel]
      if (text === undefined) throw new Error(`no ${rel}`)
      return new TextEncoder().encode(text).buffer as ArrayBuffer
    })
    return f
  }

  it('shows an on plugin and a turned-off plugin by name in English', async () => {
    const { inst } = withFiles([keyed('com.example.one'), keyed('com.example.two', { enabled: false })])
    mountSide({ installer: inst, langEnv: env('en') })
    expect(await screen.findByText('Tape Measure')).toBeInTheDocument()
    expect(await screen.findByText('Level')).toBeInTheDocument()
    expect(screen.getByRole('switch', { name: 'Turn Level on or off' })).not.toBeChecked()
  })

  it('reads each catalog with the 2 MiB cap, so a larger one is refused unread', async () => {
    const { inst } = withFiles([keyed('com.example.one')])
    mountSide({ installer: inst, langEnv: env('en') })
    expect(await screen.findByText('Tape Measure')).toBeInTheDocument()
    const calls = (inst.readFile as unknown as { mock: { calls: unknown[][] } }).mock.calls.filter((c) => String(c[1]).endsWith('.json'))
    expect(calls.length).toBeGreaterThan(0)
    for (const c of calls) expect(c[2]).toBe(2 * 1024 * 1024)
  })

  it('shows both in German when Hew is in German', async () => {
    const { inst } = withFiles([keyed('com.example.one'), keyed('com.example.two', { enabled: false })])
    mountSide({ installer: inst, langEnv: env('de') })
    expect(await screen.findByText('Massband')).toBeInTheDocument()
    expect(await screen.findByText('Wasserwaage')).toBeInTheDocument()
    expect(screen.getByRole('switch', { name: 'Turn Wasserwaage on or off' })).toBeInTheDocument()
    expect(screen.queryByText('Tape Measure')).toBeNull()
  })

  it('follows the plugin override stored under hew.i18n.locale over Hew language', async () => {
    const e = env('en', { 'com.example.one': 'fr' })
    const { inst } = withFiles([keyed('com.example.one'), keyed('com.example.two', { enabled: false })])
    mountSide({ installer: inst, langEnv: e })
    expect(await screen.findByText('Metre')).toBeInTheDocument()
    expect(await screen.findByText('Level')).toBeInTheDocument()
    expect(e.storageGet).toHaveBeenCalledWith('com.example.one', 'hew.i18n.locale')
  })

  it('re-resolves every row when Hew language changes', async () => {
    const e = env('en')
    const { inst } = withFiles([keyed('com.example.one'), keyed('com.example.two', { enabled: false })])
    mountSide({ installer: inst, langEnv: e })
    expect(await screen.findByText('Tape Measure')).toBeInTheDocument()
    act(() => e.set('de'))
    expect(await screen.findByText('Massband')).toBeInTheDocument()
    expect(await screen.findByText('Wasserwaage')).toBeInTheDocument()
    expect(screen.queryByText('Tape Measure')).toBeNull()
    act(() => e.set('en'))
    expect(await screen.findByText('Level')).toBeInTheDocument()
  })

  it('re-resolves when the list refreshes (a new install shows in its language at once)', async () => {
    const e = env('de')
    const f = withFiles([keyed('com.example.one')])
    mountSide({ installer: f.inst, langEnv: e })
    expect(await screen.findByText('Massband')).toBeInTheDocument()
    act(() => f.set([keyed('com.example.one'), keyed('com.example.two')]))
    expect(await screen.findByText('Wasserwaage')).toBeInTheDocument()
  })

  it('stops listening for a language change when it unmounts', async () => {
    const e = env('en')
    const { inst } = withFiles([keyed('com.example.one')])
    const { unmount } = mountSide({ installer: inst, langEnv: e })
    await screen.findByText('Tape Measure')
    unmount()
    expect(() => act(() => e.set('de'))).not.toThrow()
  })

  it('shows the id for a key with no catalog and does not fail when files cannot be read', async () => {
    const { inst } = withFiles([keyed('com.example.nocat')])
    mountSide({ installer: inst, langEnv: env('de') })
    expect((await screen.findAllByText('com.example.nocat')).length).toBeGreaterThan(0)
  })
})

