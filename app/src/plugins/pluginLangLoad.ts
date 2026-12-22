/* oxlint-disable lingui/no-unlocalized-strings -- plugin identifiers and the author-facing "Catalog ... ignored" log line; no person string here. */
/**
 * The one place that reads a plugin's catalog files and makes its
 * `PluginLang` (M5 D31 to D35): the host and Settings > Plugins both call
 * it, so the chain and catalog rules exist once. The pure rules are in
 * `pluginLocale.ts`.
 */

import type { PluginLang } from './contributionView'
import { toPluginError } from './pluginError'
import { chainCandidates, MAX_CATALOG_BYTES, mergeCatalogs, readCatalog, type LocalesDecl, type Messages } from './pluginLocale'

export interface LoadedLang {
  chain: string[]
  messages: Messages
  lang: PluginLang
}

export interface LoadLangInput {
  locales: LocalesDecl | undefined
  /** The plugin's own override, already checked as a language tag. */
  override: string | null
  /** Hew's language. */
  hew: string
  /** Reads one package file by path; rejects when it cannot. */
  readFile(path: string): Promise<ArrayBuffer>
  /** Catalogs read so far by tag (null: none, or ignored); read and filled. */
  cache?: Map<string, Messages | null>
  /** Gets a line about a catalog that was ignored. */
  note?(line: string): void
  /** Hew's language when `lang.hew` is read; default: `hew`. */
  hewLocale?(): string
}

/** The path of the catalog for `tag` in the folder `catalogs`. */
export const catalogPath = (catalogs: string, tag: string): string => `${catalogs.replace(/\/+$/, '')}/${tag}.json`

async function readOne(input: LoadLangInput, locales: LocalesDecl, tag: string): Promise<Messages | null> {
  let bytes: ArrayBuffer
  const ignored = (why: string): null => {
    input.note?.(`Catalog ${tag}.json ignored: ${why}.`)
    return null
  }
  try {
    bytes = await input.readFile(catalogPath(locales.catalogs, tag))
  } catch (e) {
    // A store that reads with a cap refuses a larger file before it is
    // read; that is the over-limit case, and its author hears of it. Any
    // other refusal is a catalog that is not there: no line.
    return toPluginError(e).refusal === 'package_too_large' ? ignored('it is larger than 2 MiB') : null
  }
  if (bytes.byteLength > MAX_CATALOG_BYTES) return ignored('it is larger than 2 MiB')
  const read = readCatalog(new TextDecoder().decode(bytes))
  return 'messages' in read ? read.messages : ignored(read.problem)
}

/** The reads under way for each cache, by tag: a load that overlaps
 *  another on the same cache waits for the same read instead of taking the
 *  tag as having no catalog. A tag goes into the cache once its read settles. */
const reading = new WeakMap<Map<string, Messages | null>, Map<string, Promise<Messages | null>>>()

/** Reads the catalogs the chain for `hew` and `override` names (those not
 *  in the cache) and makes the chain, the merged messages and the language. */
export async function loadPluginLang(input: LoadLangInput): Promise<LoadedLang> {
  const cache = input.cache ?? new Map<string, Messages | null>()
  const { locales } = input
  const candidates = chainCandidates({ override: input.override, hew: input.hew, locales })
  if (locales !== undefined) {
    let pending = reading.get(cache)
    if (pending === undefined) reading.set(cache, (pending = new Map()))
    const under = pending
    await Promise.all(
      candidates
        .filter((tag) => !cache.has(tag))
        .map((tag) => {
          let read = under.get(tag)
          if (read === undefined) {
            read = readOne(input, locales, tag).then((m) => {
              cache.set(tag, m)
              under.delete(tag)
              return m
            })
            under.set(tag, read)
          }
          return read
        }),
    )
  }
  const chain = candidates.filter((tag) => cache.get(tag) != null)
  const messages = mergeCatalogs(chain, Object.fromEntries(chain.map((tag) => [tag, cache.get(tag) ?? undefined])))
  const lang: PluginLang = {
    chain,
    // Read when asked: a by-locale text follows Hew's language now.
    get hew() {
      return input.hewLocale === undefined ? input.hew : input.hewLocale()
    },
    lookup: (key) => (Object.prototype.hasOwnProperty.call(messages, key) ? messages[key] : null),
  }
  return { chain, messages, lang }
}
