// A plugin window's frame can send itself elsewhere, and the boot script
// cannot stop that: `location` is not replaceable. What keeps the new document
// from being one with no boot script (`data:`, `blob:`, a remote page) is the
// policy of the page that holds the frame, so no policy Hew ships may admit
// such a frame.
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../../..')
const POLICIES = JSON.parse(readFileSync(resolve(ROOT, 'shells/csp/policies.json'), 'utf8')) as Record<string, Record<string, string>>

/** The sources `csp` allows a frame to load: `frame-src`, else `child-src`,
 *  else `default-src`, else anything. */
function frameSources(csp: string): string[] {
  const directives = new Map(
    csp.split(';').map((d) => {
      const [name, ...sources] = d.trim().split(/\s+/)
      return [name.toLowerCase(), sources] as const
    }),
  )
  return directives.get('frame-src') ?? directives.get('child-src') ?? directives.get('default-src') ?? ['*']
}

const ALL = Object.entries(POLICIES).flatMap(([shell, byName]) => Object.entries(byName).map(([name, csp]) => [`${shell}.${name}`, csp] as const))

describe('what a Hew page lets a frame load', () => {
  it('reads the directive that governs frames', () => {
    expect(frameSources("default-src 'self'")).toEqual(["'self'"])
    expect(frameSources("default-src 'self'; frame-src data:")).toEqual(['data:'])
    expect(frameSources("script-src 'self'")).toEqual(['*'])
  })

  it.each(ALL)('%s allows no frame but Hew’s own origin', (_name, csp) => {
    expect(frameSources(csp).filter((s) => s !== "'self'" && s !== "'none'")).toEqual([])
  })
})
