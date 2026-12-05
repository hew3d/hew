/**
 * A toast shown for a plugin: it starts with the plugin's name, both are
 * cleaned and capped, and the only button it can carry is Hew's own Reload
 * (a plugin's toast has `text` and `kind` and nothing else).
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { pluginToast } from './pluginToast'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

describe('pluginToast', () => {
  it("carries the plugin's name, and no button", () => {
    const toast = pluginToast({ pluginName: 'Cut List', text: 'Exported 12 parts.' })
    expect(toast).toEqual({ message: 'Cut List: Exported 12 parts.', isError: false })
  })

  it('only the error kind is drawn as an error', () => {
    const of = (kind: 'info' | 'warning' | 'error'): boolean => pluginToast({ pluginName: 'A', text: 'b', kind }).isError
    expect([of('info'), of('warning'), of('error')]).toEqual([false, false, true])
  })

  it('cleans both, caps the name at 64 characters and the text at 200, and keeps the name first', () => {
    const { message } = pluginToast({ pluginName: 'N‮' + 'n'.repeat(100), text: 'line one\nline​ two ' + 't'.repeat(400) })
    expect(message).not.toMatch(/[‮​\n]/)
    expect(message).toMatch(/^Nn+…: line one line two t+…$/)
    const [name, text] = message.split(': ')
    expect([...name].length).toBeLessThanOrEqual(64)
    expect([...text].length).toBeLessThanOrEqual(200)
  })

  it('Reload is one button, labelled by Hew, that reloads once however often it is run', () => {
    const reload = vi.fn()
    const toast = pluginToast({ pluginName: 'Cut List', text: 'It stopped working.', kind: 'error', reload })
    expect(toast.actions?.map((a) => a.label)).toEqual(['Reload'])
    expect(reload).not.toHaveBeenCalled()
    toast.actions?.[0].run()
    toast.actions?.[0].run()
    expect(reload).toHaveBeenCalledTimes(1)
  })
})
