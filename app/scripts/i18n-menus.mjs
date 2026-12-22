// Generate the desktop shell's native-menu label files
// (shells/tauri/src-tauri/locales/menu.<locale>.json) from
// src/i18n/nativeMenu.ts, and its plugin dialog files (dialog.<locale>.json)
// from src/i18n/dialogText.ts, with the gettext catalogs (docs/LOCALIZATION.md
// "Native menus"). One file per SHIPPED locale; an untranslated entry falls
// back to English so a menu never shows a blank.
//
//   node scripts/i18n-menus.mjs          write the files
//   node scripts/i18n-menus.mjs --check  exit 1 if any file is stale
//
// Run from app/. The pure parts live in i18n-menus-lib.mjs so
// nativeMenuParity.test.ts can recompute the files and compare.

import { readFileSync, writeFileSync, existsSync, mkdirSync } from 'node:fs'
import { resolve } from 'node:path'
import { PSEUDO_LOCALE, SHIPPED_LOCALES } from '../src/i18n/locales.ts'
import { APP_DIR, MENU_LOCALES_DIR, menuFileFor, readTableRows } from './i18n-menus-lib.mjs'

const check = process.argv.includes('--check')
// Each table and the file name it generates.
const tables = [
  { table: 'nativeMenu', prefix: 'menu' },
  { table: 'dialogText', prefix: 'dialog' },
].map((t) => ({ ...t, rows: readTableRows(t.table) }))
for (const { table, rows } of tables) {
  if (rows.length === 0) {
    console.error(`i18n-menus: no entries read from src/i18n/${table}.ts — table shape changed?`)
    process.exit(1)
  }
}
let stale = false
// The pseudo-locale gets its files too (debug aid: lets the native menu
// and dialogs be checked the way every other surface is), though it is
// never shipped.
for (const locale of [...SHIPPED_LOCALES, PSEUDO_LOCALE]) {
  for (const { prefix, rows } of tables) {
    const content = menuFileFor(rows, locale)
    const path = resolve(MENU_LOCALES_DIR, `${prefix}.${locale}.json`)
    if (check) {
      const current = existsSync(path) ? readFileSync(path, 'utf8') : ''
      if (current !== content) {
        stale = true
        console.error(`i18n-menus: ${path} is stale; run \`pnpm --dir app i18n:menus\``)
      }
    } else {
      mkdirSync(MENU_LOCALES_DIR, { recursive: true })
      writeFileSync(path, content)
      console.log(`i18n-menus: wrote ${path.replace(APP_DIR + '/', '')} (${rows.length} labels)`)
    }
  }
}
if (check && stale) process.exit(1)
