import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { BOOT_PROBE_SOURCE } from '../../src/plugins/probe/bootProbe'

const PREVIEW_CSP = (
  JSON.parse(readFileSync(new URL('../../../shells/csp/policies.json', import.meta.url), 'utf8')) as { web: { preview: string } }
).web.preview

export const scriptHash = (source: string): string => `'sha256-${createHash('sha256').update(source).digest('base64')}'`

/** The policy a preview build ships, plus the hashes of the dev server's
 *  inline scripts, of the probe realm's boot script (the worker rows run in
 *  it) and of any script the driver adds. */
export const documentCsp =
  (...added: string[]) =>
  (body: string): string => {
    const hashes = [...body.matchAll(/<script(?![^>]*\ssrc=)[^>]*>([\s\S]*?)<\/script>/g)].map((m) => scriptHash(m[1]))
    hashes.push(...[BOOT_PROBE_SOURCE, ...added].map(scriptHash))
    return PREVIEW_CSP.replace("'wasm-unsafe-eval'", `'wasm-unsafe-eval' ${hashes.join(' ')}`)
  }
