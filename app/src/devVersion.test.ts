// The shared derivation vectors, run against scripts/dev-version.mjs
// (docs/design/dev-version.md D9, section 6).
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { deriveVersion } from '../../scripts/dev-version.mjs'

interface Vector {
  name: string
  preview: boolean
  pre: string | null
  release: string | null
  expect: string | null
}

const vectors: Vector[] = JSON.parse(
  readFileSync(new URL('../../crates/build-version/tests/vectors.json', import.meta.url), 'utf8'),
)

describe('deriveVersion', () => {
  it('reads all 23 vectors', () => {
    expect(vectors).toHaveLength(23)
  })
  it.each(vectors)('$name', (v) => {
    expect(deriveVersion({ preview: v.preview, pre: v.pre, release: v.release })).toBe(v.expect)
  })
})

describe('the CLI entry', () => {
  it('prints the same output through a symlinked path as through the real one', () => {
    const script = fileURLToPath(new URL('../../scripts/dev-version.mjs', import.meta.url))
    const dir = mkdtempSync(join(tmpdir(), 'dev-version-'))
    try {
      const link = join(dir, 'dev-version.mjs')
      symlinkSync(script, link)
      const direct = spawnSync(process.execPath, [script], { encoding: 'utf8' })
      const viaLink = spawnSync(process.execPath, [link], { encoding: 'utf8' })
      expect(viaLink.stdout + viaLink.stderr).not.toBe('')
      expect(viaLink.stdout).toBe(direct.stdout)
      expect(viaLink.status).toBe(direct.status)
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})
