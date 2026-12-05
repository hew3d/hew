/**
 * A native Edit menu command asks the plugin host first whether a plugin
 * window that has the focus takes it (CB-SURFACE-CONTRACT.md 6.4). Only the
 * desktop's menu event may ask: a key or a click in Hew's own UI never
 * does. No browser has that menu, so this holds the wiring in App.tsx's
 * source.
 */

import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const app = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'App.tsx'), 'utf8')

describe('the native Edit command a plugin window takes', () => {
  it('is asked of the host in the menu-action listener, before the command runs, with the clipboard reader', () => {
    const listener = /\.listen<string>\('menu-action', \(event\) => \{\n([\s\S]*?)\n {6}\}\)/.exec(app)?.[1]
    expect(listener).toBeDefined()
    const lines = listener!.split('\n').map((l) => l.trim()).filter((l) => l !== '' && !l.startsWith('//'))
    expect(lines).toEqual([
      'if (surfaceEditRef.current?.(event.payload, readClipboardText) === true) return',
      'menuActionRef.current(event.payload)',
    ])
  })

  it('is asked nowhere else', () => {
    expect(app.match(/surfaceEditRef\.current\?\.\(/g)).toHaveLength(1)
    expect(app.match(/surfaceEdit\b(?!Ref)/g) ?? []).toEqual([])
  })

  it('reads the clipboard through the desktop shell', () => {
    expect(app).toMatch(/const readClipboardText = \(\): Promise<string \| null> =>\n\s+import\('@tauri-apps\/plugin-clipboard-manager'\)\.then\(\(\{ readText \}\) => readText\(\)\)/)
  })

  it('takes the host’s answer while it runs, and none once it stops', () => {
    expect(app).toContain('onSurfaceEdit: (edit) => { surfaceEditRef.current = edit },')
  })
})
