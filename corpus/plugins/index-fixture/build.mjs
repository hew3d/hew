// Packs each source folder under src/<plugin id>/<version>/ into
// packages/<plugin id>-<version>.hewplugin, with the same stored-zip writer
// the browser suite uses (app/src/plugins/storedZip.ts). Run after editing a
// source: node corpus/plugins/index-fixture/build.mjs
import { readdirSync, readFileSync, statSync, mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join, relative, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { storedZipOf } from '../../../app/src/plugins/storedZip.ts'

const HERE = dirname(fileURLToPath(import.meta.url))
const SRC = join(HERE, 'src')
const OUT = join(HERE, 'packages')

function* filesUnder(dir) {
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) yield* filesUnder(path)
    else yield path
  }
}

mkdirSync(OUT, { recursive: true })
for (const id of readdirSync(SRC).sort()) {
  for (const version of readdirSync(join(SRC, id)).sort()) {
    const dir = join(SRC, id, version)
    const entries = {}
    for (const file of filesUnder(dir)) {
      entries[relative(dir, file).split(sep).join('/')] = readFileSync(file)
    }
    const bytes = storedZipOf(entries)
    const name = join(OUT, `${id}-${version}.hewplugin`)
    writeFileSync(name, bytes)
    console.log(`${relative(HERE, name)} ${bytes.length} bytes`)
  }
}
