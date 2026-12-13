import { beforeEach, describe, expect, it } from 'vitest'
import * as LogStore from '../log/LogStore'
import { logRefusal, PluginError } from './pluginError'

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
