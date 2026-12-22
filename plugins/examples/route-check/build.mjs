// Puts the route scripts of plugins/examples/hostile/net/ and the route list
// into the plugin's two scripts, and packs package/ as route-check.hewplugin.
//
//   node build.mjs           write the scripts and the package
//   node build.mjs --check   fail if what is committed is out of date
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { storedZipOf } from '../../../app/src/plugins/storedZip.ts'
import { ROUTES } from './src/routes.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const read = (path) => readFileSync(join(here, path), 'utf8')

const files = [...new Set(ROUTES.map((r) => r.file))]
const head = [
  '// Built by ../../build.mjs from src/ and ../../../hostile/net/. Do not edit.',
  `const ROUTES = ${JSON.stringify(ROUTES)}`,
  'const HEW_ROUTES = {}',
  ...files.map((f) => `${read(`../hostile/net/${f}.js`)};HEW_ROUTES[${JSON.stringify(f)}] = globalThis.hewRoute`),
].join('\n')

const built = {
  'package/ui/page.js': `${head}\n${read('src/page.js')}`,
  'package/dist/background.js': `${head}\n${read('src/background.js')}`,
}
const entries = {}
for (const path of ['hew-plugin.json', 'ui/index.html', 'ui/page.js', 'dist/background.js']) {
  entries[path] = built[`package/${path}`] ?? read(`package/${path}`)
}
built['route-check.hewplugin'] = Buffer.from(storedZipOf(entries))

const check = process.argv.includes('--check')
for (const [path, content] of Object.entries(built)) {
  if (!check) writeFileSync(join(here, path), content)
  else if (!readFileSync(join(here, path)).equals(Buffer.from(content))) {
    console.error(`${path} is out of date: run node build.mjs`)
    process.exitCode = 1
  }
}
