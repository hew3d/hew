/**
 * The rules a file name is held to before Hew offers or takes it (P3-4):
 * which extensions are executable, what is left of a name a plugin
 * suggests, and which declared format a chosen name belongs to.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { EXECUTABLE_EXTENSIONS, formatForName, isExecutableName, sanitizeSuggestedName } from './fileRules'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
/** CB-RULINGS R41's list. */
const EXECUTABLE = 'exe bat cmd com scr msi msp ps1 psm1 sh bash zsh app command jar vbs vbe js jse wsf wsh hta pif cpl msc reg scf url lnk dll dylib so terminal tool pkg desktop'.split(' ')
/** The names Windows opens as a device, whatever follows the first dot. */
const DEVICES = ['con', 'prn', 'aux', 'nul', ...['com', 'lpt'].flatMap((p) => Array.from({ length: 10 }, (_, i) => `${p}${i}`))]

describe('executable names', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('are the list a manifest is held to', () => {
    expect([...EXECUTABLE_EXTENSIONS].sort()).toEqual([...EXECUTABLE].sort())
    const rust = readFileSync(join(ROOT, 'crates/plugin-manifest/src/contributions.rs'), 'utf8')
    const list = /pub const EXECUTABLE_EXTENSIONS: &\[&str\] = &\[([\s\S]*?)\];/.exec(rust)?.[1] ?? ''
    expect([...EXECUTABLE_EXTENSIONS].sort()).toEqual([...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]).sort())
  })

  it('are told by the last extension, in any case', () => {
    for (const ext of EXECUTABLE) {
      expect(isExecutableName(`a.${ext}`), ext).toBe(true)
      expect(isExecutableName(`a.csv.${ext.toUpperCase()}`), ext).toBe(true)
    }
    expect(isExecutableName('.sh')).toBe(true)
    for (const name of ['a.csv', 'a.exe.csv', 'exe', 'sh', 'a.shx', 'a.example', 'so.txt', '']) expect(isExecutableName(name), name).toBe(false)
  })

  it('are still executable with the dots and spaces Windows drops from the end', () => {
    for (const name of ['a.exe.', 'a.exe ', 'a.bat. . ', 'a.CMD...']) expect(isExecutableName(name), JSON.stringify(name)).toBe(true)
  })
})

describe('a suggested name', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  /** What holds of every cleaned name. */
  const safe = (given: string): string => {
    const name = sanitizeSuggestedName(given)
    const label = JSON.stringify(given.slice(0, 60))
    expect(name.length, label).toBeGreaterThan(0)
    expect(new TextEncoder().encode(name).length, label).toBeLessThanOrEqual(255)
    expect(name, label).not.toMatch(/[/\\<>:"|?*\u0000-\u001f\u007f\u200b-\u200f\u202a-\u202e\u2066-\u2069]/)
    expect(name, label).not.toMatch(/[. ]$/)
    expect(name, label).not.toBe('.')
    expect(name, label).not.toBe('..')
    expect(DEVICES, label).not.toContain(name.split('.')[0].trim().toLowerCase())
    return name
  }

  it('is kept when there is nothing wrong with it', () => {
    for (const name of ['parts.csv', 'Cut list 2.csv', 'Zuschnittliste Küche.csv', 'قائمة.csv', 'console.csv', 'com10.csv']) {
      expect(safe(name)).toBe(name)
    }
  })

  it('loses its directory parts', () => {
    expect(safe('../../etc/passwd')).toBe('passwd')
    expect(safe('/home/someone/.config/autostart/x.desktop')).toBe('x.desktop')
    expect(safe('C:\\Windows\\System32\\y.csv')).toBe('y.csv')
    expect(safe('a/b\\c.csv')).toBe('c.csv')
    expect(safe('\\\\server\\share\\z.csv')).toBe('z.csv')
    safe('C:parts.csv')
  })

  it('is never a dot name or empty', () => {
    for (const name of ['', '.', '..', '...', ' ', 'a/..', '../', '/', '. .']) safe(name)
  })

  it('is never a Windows device name', () => {
    for (const device of DEVICES) {
      for (const given of [device, device.toUpperCase(), `${device}.csv`, `${device.toUpperCase()}.tar.csv`, `${device} .csv`, `dir/${device}.csv`]) safe(given)
    }
    expect(safe('CON.csv')).toMatch(/\.csv$/)
  })

  it('loses trailing dots and spaces', () => {
    expect(safe('parts.csv.')).toBe('parts.csv')
    expect(safe('parts.csv . . ')).toBe('parts.csv')
  })

  it('loses control characters and characters that turn text around', () => {
    expect(safe('a\u0000b\nc.csv')).not.toContain('\n')
    expect(safe('invoice\u202evsc.exe')).not.toContain('\u202e')
    safe('a<b>c:d"e|f?g*h.csv')
  })

  it('is cut to a length a file system takes, keeping its extension', () => {
    for (const given of [`${'a'.repeat(1_000)}.csv`, `${'€'.repeat(500)}.csv`]) expect(safe(given)).toMatch(/\.csv$/)
  })
})

describe('the format a chosen name belongs to', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const formats = [
    { id: 'csv', extensions: ['csv'] },
    { id: 'tsv-csv', extensions: ['csv'] },
    { id: 'data', extensions: ['json', 'txt', 'csv'] },
  ]

  it('is the first one named that lists its extension, in any case', () => {
    expect(formatForName('a.csv', formats)?.id).toBe('csv')
    expect(formatForName('a.CSV', formats)?.id).toBe('csv')
    expect(formatForName('a.csv', [...formats].reverse())?.id).toBe('data')
    expect(formatForName('b.txt', formats)?.id).toBe('data')
    expect(formatForName('x.y.json', formats)?.id).toBe('data')
  })

  it('is none for another extension, none, or only a part of one', () => {
    for (const name of ['a.pdf', 'a', 'csv', 'a.csvx', 'a.xcsv', 'a.csv.zip', '']) expect(formatForName(name, formats), name).toBeNull()
  })

  it('is none for an executable name, even when a format lists its extension', () => {
    expect(formatForName('run.sh', [{ id: 'bad', extensions: ['sh'] }])).toBeNull()
    expect(formatForName('run.EXE', [{ id: 'bad', extensions: ['exe'] }])).toBeNull()
  })
})
