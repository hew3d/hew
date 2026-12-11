/**
 * WA2: the desktop drop cue must be VISIBLE. The viewport canvas sets its own
 * cursor, so the container's inline cursor does not show; a stylesheet rule
 * keyed on the attribute must give an outline, box-shadow or background.
 * Written ahead of the fix.
 */
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

const here = __dirname
const cssFiles = readdirSync(here).filter((f) => f.endsWith('.css'))

describe('data-drop-cue="not-allowed" has a visible style', () => {
  it('a stylesheet rule keyed on the attribute sets outline, box-shadow or background', () => {
    const rules: string[] = []
    for (const f of cssFiles) {
      const text = readFileSync(join(here, f), 'utf8')
      const re = /([^{}]*\[data-drop-cue=["']?not-allowed["']?\][^{}]*)\{([^}]*)\}/g
      for (let m = re.exec(text); m; m = re.exec(text)) rules.push(m[2])
    }
    expect(rules, `no CSS rule keyed on [data-drop-cue="not-allowed"] in ${cssFiles.join(', ')}`).not.toHaveLength(0)
    expect(rules.some((body) => /\b(outline|box-shadow|background(-color)?)\s*:/.test(body))).toBe(true)
  })
})
