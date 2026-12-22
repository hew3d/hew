/**
 * The future-proof-files fixtures (docs/design/future-proof-files.md section 6, W0), written by the kernel
 * test `write_fixtures_to_disk` rather than committed as binaries. The first call in a run runs that
 * test once, with `HEW_FIXTURE_OUT` pointing at `app/e2e/.generated/future-fixtures/`; later calls reuse
 * the files. The directory is git-ignored.
 */
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { resolve } from 'node:path'

/** The ten fixtures, by file name without `.hew`. */
export const FUTURE_FIXTURES = [
  'keep',
  'tied',
  'readonly',
  'readonly-def',
  'approx',
  'others',
  'unclaimed',
  'container-35',
  'geometry-13',
  'leftover',
] as const

export type FutureFixture = (typeof FUTURE_FIXTURES)[number]

/** The repository root (app/e2e/helpers -> the checkout). */
const REPO_ROOT = fileURLToPath(new URL('../../../', import.meta.url))
const OUT_DIR = fileURLToPath(new URL('../.generated/future-fixtures/', import.meta.url))

let generated = false

/**
 * Writes the fixtures if they are not all on disk; returns the directory. With
 * HEW_FUTURE_FIXTURES=prebuilt (set by scripts/ci/e2e-run-shard.sh, where the
 * fixture job wrote them) it never runs cargo: it only checks that the files
 * are there, and throws naming any that are missing.
 */
export function ensureFutureFixtures(): string {
  const complete = FUTURE_FIXTURES.every((name) => existsSync(resolve(OUT_DIR, `${name}.hew`)))
  if (process.env.HEW_FUTURE_FIXTURES === 'prebuilt') {
    const missing = FUTURE_FIXTURES.filter((name) => !existsSync(resolve(OUT_DIR, `${name}.hew`)))
    if (missing.length > 0) {
      throw new Error(
        `HEW_FUTURE_FIXTURES=prebuilt, but ${OUT_DIR} lacks ${missing.map((n) => `${n}.hew`).join(', ')}`,
      )
    }
    return OUT_DIR
  }
  if (generated && complete) return OUT_DIR
  const run = spawnSync(
    'cargo',
    ['test', '-p', 'kernel', '--test', 'all', '--', '--ignored', 'write_fixtures'],
    {
      cwd: REPO_ROOT,
      env: { ...process.env, HEW_FIXTURE_OUT: OUT_DIR },
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
      timeout: 900_000,
    },
  )
  if (run.status !== 0) {
    throw new Error(`write_fixtures failed (exit ${run.status}):\n${(run.stderr ?? '').slice(-4000)}`)
  }
  generated = true
  return OUT_DIR
}

/** A fixture's bytes, as the harness takes them (`load` and `loadBytes`). */
export function futureFixtureBytes(name: FutureFixture): number[] {
  ensureFutureFixtures()
  return Array.from(readFileSync(resolve(OUT_DIR, `${name}.hew`)))
}
