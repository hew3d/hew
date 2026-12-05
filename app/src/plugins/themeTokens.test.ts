// @vitest-environment jsdom
/**
 * The theme tokens a plugin window is given (T1 and T2 of the kit note): the
 * public names, and that each is read from an app token that exists in
 * `theme/tokens.css` for both themes. The mapping is read from the code, so a
 * renamed internal token fails here.
 */

import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { readThemeTokens, THEME_TOKENS } from './themeTokens'

const CSS = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '../theme/tokens.css'), 'utf8')

/** The public contract, as PLUGINS.md lists it. */
const PUBLIC = [
  'surface', 'surface-panel', 'surface-input', 'surface-hover',
  'text', 'text-secondary', 'text-muted',
  'border', 'border-strong', 'border-hairline',
  'accent', 'accent-strong', 'on-accent', 'accent-tint', 'accent-border', 'accent-text',
  'danger', 'warning', 'success',
  'font', 'font-mono', 'font-size', 'font-size-small', 'radius',
  'space-s', 'space-m', 'space-l',
].map((n) => `--hew-${n}`)

/** The custom properties declared by the rules whose selector list names
 *  `selector`. */
function declared(selector: string): Map<string, string> {
  const out = new Map<string, string>()
  const stripped = CSS.replace(/\/\*[\s\S]*?\*\//g, '')
  for (const match of stripped.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = match[1].split(';').pop()!.split(',').map((x) => x.trim())
    if (!selectors.includes(selector)) continue
    for (const d of match[2].matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)) out.set(d[1], d[2].trim())
  }
  return out
}

describe('the plugin theme tokens', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => document.documentElement.removeAttribute('style'))

  it('T1: the map has exactly the 27 public keys', () => {
    expect(PUBLIC).toHaveLength(27)
    expect(THEME_TOKENS.map(([name]) => name).sort()).toEqual([...PUBLIC].sort())
    expect(Object.keys(readThemeTokens()).sort()).toEqual([...PUBLIC].sort())
  })

  it('T1: every internal source has a value in tokens.css under both themes', () => {
    const root = declared(':root')
    for (const theme of ['dark', 'light'] as const) {
      const rule = declared(`[data-theme='${theme}']`)
      expect(rule.size, `the ${theme} rule was found`).toBeGreaterThan(0)
      for (const [name, source] of THEME_TOKENS) {
        const value = 'value' in source ? source.value : (rule.get(source.from) ?? root.get(source.from))
        expect(value, `${name} in ${theme}`).toBeTruthy()
      }
    }
  })

  it('T2: each value is the computed value of its internal source on the root, the constant excepted', () => {
    const root = document.documentElement
    THEME_TOKENS.forEach(([, source], i) => {
      if ('from' in source) root.style.setProperty(source.from, ` value-${i} `)
    })
    const read = readThemeTokens(root)
    THEME_TOKENS.forEach(([name, source], i) => {
      expect(read[name], name).toBe('value' in source ? source.value : `value-${i}`)
    })
    expect(read['--hew-on-accent']).toBe('#ffffff')
  })
})
