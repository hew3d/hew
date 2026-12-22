import { beforeEach, describe, expect, it } from 'vitest'
import { FakeDir } from '../test/opfsFake'
import * as LogStore from '../log/LogStore'
import { requiresPreview } from '../test/requiresPreview'
import { makeDesktopInstaller } from './installer'
import { errorText, logRefusal, PluginError, toPluginError } from './pluginError'
import { fakeWasm } from './testKit'
import { makeWebPluginStore } from './webPluginStore'

beforeEach(() => LogStore.clear())

const plugins = () => LogStore.getEntries().filter((e) => e.source === 'plugins')

describe('logRefusal', () => {
  it('writes one warn line with the code and the plugin id', () => {
    logRefusal(new PluginError('install_hash_mismatch', 'The download did not match the plugin list.'), 'com.example.alpha')
    expect(plugins()).toHaveLength(1)
    expect(plugins()[0]).toMatchObject({ level: 'warn', message: '[install_hash_mismatch] com.example.alpha' })
  })

  it('writes the code alone when the screen does not know the plugin', () => {
    logRefusal('plugin_list_invalid: Hew could not read the plugin list.')
    expect(plugins().map((e) => e.message)).toEqual(['[plugin_list_invalid]'])
  })

  it('carries no text from the message, only the code and the id', () => {
    logRefusal(new PluginError('install_blocked', 'Blocked at https://example.invalid/list.json: known fault, 1.2.0'), 'com.example.alpha')
    const text = plugins().map((e) => e.message).join('\n')
    expect(text).toBe('[install_blocked] com.example.alpha')
    expect(text).not.toMatch(/example\.invalid|known fault|1\.2\.0/)
  })

  it('writes nothing for a declined answer', () => {
    for (const refusal of ['rollback_declined', 'enable_declined', 'uninstall_declined', 'developer_mode_declined']) {
      logRefusal(new PluginError(refusal, 'Nothing was changed.'), 'com.example.alpha')
    }
    expect(plugins()).toEqual([])
  })
})

describe('the error object {name, args, detail}', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const wire = { name: 'hew_version_unsupported', args: { required: '>=99', running: '1.5.0' }, detail: 'WIRE' }

  it('is read into the name, the arguments and the English', () => {
    expect(toPluginError(wire)).toMatchObject({ refusal: 'hew_version_unsupported', args: wire.args, message: 'WIRE' })
  })

  it('is worded from the name and arguments, not from the detail', () => {
    expect(errorText(wire)).toBe('This plugin needs Hew >=99, and this is Hew 1.5.0.')
  })

  it('writes only the code in the log', () => {
    logRefusal(wire, 'com.example.alpha')
    expect(plugins().map((e) => e.message)).toEqual(['[hew_version_unsupported] com.example.alpha'])
  })

  it('leaves a thrown Error and a plain string as they were', () => {
    expect(toPluginError(new Error('boom'))).toMatchObject({ refusal: 'unknown', message: 'boom', args: {} })
    expect(toPluginError('reserved_id: kept.')).toMatchObject({ refusal: 'reserved_id', message: 'kept.', args: {} })
  })

  it('arrives from a shell command', async () => {
    const installer = makeDesktopInstaller({ invoke: () => Promise.reject(wire), listen: async () => () => {} })
    await expect(installer.list()).rejects.toMatchObject({ refusal: 'hew_version_unsupported', args: wire.args, message: 'WIRE' })
  })

  it('is what the web store throws, with its arguments', async () => {
    const store = makeWebPluginStore({
      wasm: async () => fakeWasm(),
      opfsRoot: async () => new FakeDir('opfs-root') as unknown as FileSystemDirectoryHandle,
      channel: null,
      storage: null,
      hewVersion: () => '1.5.0',
      locks: { request: <T>(_name: string, callback: () => Promise<T>) => callback() },
    })
    await expect(store.rollback('com.example.nope')).rejects.toMatchObject({ refusal: 'not_installed', args: { id: 'com.example.nope' } })
  })
})
