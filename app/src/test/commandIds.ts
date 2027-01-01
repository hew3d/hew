/**
 * Every command id the app can hand to the funnel (`menuActionRef` in
 * App.tsx), read from the sources that mint them. Test-only code: the busy
 * classification tests (`busy/commandClass*.test.ts*`) hold the table to
 * this inventory, so a command added anywhere without a class fails.
 *
 * Source text is read rather than the filtered runtime lists, so a command
 * the Preview wall withholds from this build is still covered.
 */
import appTsx from '../App.tsx?raw'
import nativeMenuTs from '../i18n/nativeMenu.ts?raw'
import keymapDefaultsTs from '../keymap/defaults.ts?raw'
import curveEntriesTs from '../palette/curveEntries.ts?raw'
import paletteRegistryTs from '../palette/registry.ts?raw'
import dockLogicTs from '../panels/dockLogic.ts?raw'
import toolActionsTs from '../tools/toolActions.ts?raw'
import toolRegistryTs from '../tools/toolRegistry.ts?raw'
import mainRs from '../../../shells/tauri/src-tauri/src/main.rs?raw'
import { findBlock, scan } from './sourceScan'

/**
 * Ids that never reach the funnel as commands and so are not in the table:
 * the shell-only ids (About, Check for Updates), and the two names in the
 * funnel's old busy allow-list, which the shell never sends (D21 deletes it).
 */
const NOT_COMMANDS: ReadonlySet<string> = new Set(['app-about', 'app-check-updates', 'win-focus:', 'app-settings', 'help-'])

/** Native menu ids that name no command: titles, shell-built text, and the
 *  items the shell handles itself. */
const NATIVE_NOT_COMMANDS = /^(submenu:|predefined:|window:|dialog:|fallback:|updater:|app-about$|app-check-updates$|recent-clear$|help-sent-reports-new$)/

export interface IdSource {
  name: string
  /** Whole ids. */
  ids: string[]
  /** Prefix families (`plugin:`, `jump-node:`, …). */
  prefixes: string[]
}

function code(text: string): string {
  return scan(text, 'ts').code
}

function captures(text: string, pattern: RegExp): string[] {
  return [...text.matchAll(pattern)].map((m) => m[1])
}

function source(name: string, found: string[]): IdSource {
  const unique = [...new Set(found)].filter((id) => !NOT_COMMANDS.has(id))
  return {
    name,
    ids: unique.filter((id) => !id.endsWith(':')),
    prefixes: unique.filter((id) => id.endsWith(':')),
  }
}

/** The funnel's `case` labels, exact comparisons and prefix checks. */
function funnel(): IdSource {
  const { code: text, mask } = scan(appTsx, 'ts')
  const body = findBlock(mask, /menuActionRef\.current = \(payload: string\) => \{/)
  if (body === null) throw new Error('the funnel (menuActionRef.current) was not found in App.tsx')
  const slice = text.slice(body.start, body.end)
  return source('funnel', [
    ...captures(slice, /\bcase '([^'\n]+)'\s*:/g),
    ...captures(slice, /payload === '([^'\n]+)'/g),
    ...captures(slice, /payload\.startsWith\('([^'\n]+)'\)/g),
    // Calls elsewhere in App that name the command they send.
    ...captures(text, /menuActionRef\.current\('([^'\n]+)'\)/g),
  ])
}

function nativeMenu(): IdSource {
  const rust = scan(mainRs, 'rust')
  const body = findBlock(rust.mask, /fn menu_action_for\([^{]*\{/)
  if (body === null) throw new Error('menu_action_for was not found in main.rs')
  const actions = new Map(
    [...rust.code.slice(body.start, body.end).matchAll(/"([^"\n]+)"\s*=>\s*"([^"\n]+)"/g)].map((m) => [m[1], m[2]]),
  )
  const labels = captures(code(nativeMenuTs), /^\s*'([^'\n]+)'\s*:\s*msg\b/gm).filter(
    (id) => !NATIVE_NOT_COMMANDS.test(id),
  )
  const unmapped = labels.filter((id) => !actions.has(id))
  if (unmapped.length > 0) {
    throw new Error(`native menu ids with no command in menu_action_for: ${unmapped.join(', ')}`)
  }
  return source('i18n/nativeMenu.ts', labels.map((id) => actions.get(id) as string))
}

export function commandIdSources(): IdSource[] {
  const dock = code(dockLogicTs)
  return [
    funnel(),
    // `TOOL_ACTIONS` is the registry's ids plus the aliases written here.
    source('tools/toolActions.ts', captures(code(toolActionsTs), /\bid: '(tool-[^'\n]+)'/g)),
    source('tools/toolRegistry.ts', captures(code(toolRegistryTs), /\bactionId: '([^'\n]+)'/g)),
    source('keymap/defaults.ts', captures(code(keymapDefaultsTs), /'([a-z0-9-]+)':\s*(?:\[|isMac\b)/g)),
    source('palette/registry.ts', captures(code(paletteRegistryTs), /\bid: '([^'\n]+)'/g)),
    source('palette/curveEntries.ts', captures(code(curveEntriesTs), /\bid: '([^'\n]+)'/g)),
    nativeMenu(),
    source('panels/dockLogic.ts', [
      ...captures(dock, /\btoolVerb\('([^'\n]+)'\)/g),
      ...captures(dock, /\bid: '([^'\n]+)'/g),
    ]),
  ]
}

/** Every whole id, plus one stand-in id per prefix family (`plugin:x`). */
export function allCommandIds(): string[] {
  const ids = new Set<string>()
  for (const s of commandIdSources()) {
    for (const id of s.ids) ids.add(id)
    for (const prefix of s.prefixes) ids.add(`${prefix}x`)
  }
  return [...ids].sort()
}
