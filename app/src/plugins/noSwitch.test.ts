/**
 * The per-person Plugins switch is gone, and with it the `plugins_off`
 * refusal and every sentence that told a person to turn the switch on
 * (GRADUATION-PLAN D48, D49, 5.2).
 */
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')

const files = (dir: string, ext: RegExp): string[] =>
  readdirSync(dir).flatMap((n) => {
    const p = join(dir, n)
    if (statSync(p).isDirectory()) return n === 'wasm' || n === 'target' ? [] : files(p, ext)
    return ext.test(n) && !/\.test\.tsx?$/.test(n) ? [p] : []
  })

const holding = (paths: string[], pattern: RegExp): string[] =>
  paths.filter((p) => pattern.test(readFileSync(p, 'utf8'))).map((p) => p.slice(ROOT.length + 1))

const ALL = [
  ...files(join(ROOT, 'app/src'), /\.(tsx?|po)$/),
  ...files(join(ROOT, 'crates/api/src'), /\.rs$/),
  ...files(join(ROOT, 'crates/hew-cli/src'), /\.rs$/),
  ...files(join(ROOT, 'shells/tauri/src-tauri/src'), /\.rs$/),
]

describe('the plugins_off refusal', () => {
  it('is minted and worded nowhere', () => {
    expect(ALL.length).toBeGreaterThan(200)
    expect(holding(ALL, /plugins_off/)).toEqual([])
  })

  it('has no ledger row and no generated registry line', () => {
    expect(readFileSync(join(ROOT, 'corpus/refusals/LEDGER.tsv'), 'utf8')).not.toMatch(/^plugins_off\t/m)
    expect(readFileSync(join(ROOT, 'corpus/refusals/REGISTRY.gen.txt'), 'utf8')).not.toMatch(/^plugins_off$/m)
  })

  it('leaves no sentence about Plugins being turned off, or a switch for it', () => {
    expect(existsSync(join(ROOT, 'crates/hew-cli/src/plugin.rs'))).toBe(true)
    expect(holding(ALL, /Plugins are turned off|the Plugins switch must|and so must the Plugins switch/)).toEqual([])
  })
})
