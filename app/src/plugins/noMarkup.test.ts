/**
 * Text and bytes that came from a plugin package are shown as text or as an
 * `<img>` blob URL, never as markup. This reads the plugin sources and fails
 * on any way of turning a string into elements or a frame.
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const HERE = dirname(fileURLToPath(import.meta.url))
const FORBIDDEN = ['dangerouslySetInnerHTML', 'innerHTML', 'outerHTML', 'insertAdjacentHTML', 'srcdoc', '<object', '<embed', '<iframe']

function* sources(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) {
      if (name !== 'probe') yield* sources(path)
    } else if (/\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name)) {
      yield path
    }
  }
}

/** The realm frame, which is built from Hew's own constants alone (below). */
const REALM_FRAME = join(HERE, 'realm', 'frame.ts')

describe('plugin sources', () => {
  it('never build markup, a frame or an embed from a string', () => {
    const files = [...sources(HERE)].filter((f) => f !== REALM_FRAME)
    expect(files.length).toBeGreaterThan(5)
    for (const file of files) {
      const text = readFileSync(file, 'utf8')
      for (const word of FORBIDDEN) {
        expect(text.includes(word), `${relative(HERE, file)} uses ${word}`).toBe(false)
      }
    }
  })

  it('only the icon <img> and the blob URL it uses take package bytes', () => {
    const installer = readFileSync(join(HERE, 'installer.ts'), 'utf8')
    expect(installer).toMatch(/createObjectURL/)
    // The one MIME table is images only.
    const mime = /const MIME[^{]*\{([^}]*)\}/.exec(installer)?.[1] ?? ''
    expect([...mime.matchAll(/'([a-z]+\/[^']+)'/g)].every((m) => m[1].startsWith('image/'))).toBe(true)
    expect(mime).not.toMatch(/html|javascript/i)
  })

  it('builds the one realm frame from constants and a hex nonce, and no plugin text', () => {
    const frame = readFileSync(REALM_FRAME, 'utf8')
    for (const word of ['dangerouslySetInnerHTML', 'innerHTML', 'outerHTML', 'insertAdjacentHTML', '<object', '<embed']) {
      expect(frame.includes(word), word).toBe(false)
    }
    // Every srcdoc is `realmSrcdoc`'s, one for the background and at most
    // one for a surface. Its only inputs are the policy, the committed boot
    // script, a nonce it checks is 32 hex digits, and the realm kind, which
    // it checks is one of two words.
    const assigned = [...frame.matchAll(/\.srcdoc\s*=\s*([^\n]+)/g)].map((m) => m[1].trim())
    expect(assigned.length).toBeGreaterThanOrEqual(1)
    expect(assigned.length).toBeLessThanOrEqual(2)
    for (const value of assigned) expect(value).toMatch(/^realmSrcdoc\(nonce(, ('surface'|'background'|kind))?\)$/)
    const body = /export function realmSrcdoc\([^)]*\): string \{([\s\S]*?)\n\}/.exec(frame)?.[1] ?? ''
    expect(body).toContain("if (!/^[0-9a-f]{32}$/.test(nonce)) throw")
    const interpolated = [...body.matchAll(/\$\{([^}]+)\}/g)].map((m) => m[1])
    expect(interpolated.filter((x) => x !== 'kind').sort()).toEqual(['BOOT_SOURCE', 'REALM_POLICY[kind]', 'nonce'])
    if (interpolated.includes('kind')) expect(body).toMatch(/kind !== 'background' && kind !== 'surface'\)\s*\{?\s*throw/)
    expect(frame).toContain("frame.setAttribute('sandbox', 'allow-scripts')")
  })
})
