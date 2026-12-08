/**
 * `hew.i18n`: the language chain and the merged messages the host sends in
 * `{ t: 'locale', chain, messages }`, and `t` over `@lingui/core` and the
 * MessageFormat compiler (M5 D38). Shared by the background realm and a
 * window's page. `t` never throws and never runs a message as code: the
 * compiler turns a message into a list of parts, and `@lingui/core` walks it.
 */

import { setupI18n } from '@lingui/core'
import { compileMessageOrThrow } from '@lingui/message-utils/compileMessage'

/** The limits the host's catalogs already keep (D31), counted as the host
 *  counts them: in characters (code points), and messages per catalog. The
 *  merged map holds at most one catalog's worth for each tag of the chain.
 *  An entry from elsewhere over them is dropped here, alone, so a bad one
 *  cannot grow the map and the rest still speak. */
const MAX_TAGS = 4
const MAX_TAG_CHARS = 35
const MAX_MESSAGES = 5_000
const MAX_MERGED_MESSAGES = MAX_TAGS * MAX_MESSAGES
const MAX_KEY_CHARS = 128
const MAX_MESSAGE_CHARS = 4_000

/** The characters of `text`, counting no further than `max + 1`. */
function charCount(text: string, max: number): number {
  if (text.length <= max) return text.length
  if (text.length > max * 2) return max + 1
  let n = 0
  for (const _ of text) if (++n > max) break
  return n
}

export interface I18n {
  /** The first tag of the chain, or null while it is empty. */
  readonly locale: string | null
  readonly chain: string[]
  t(key: string, vars?: Record<string, string | number>): string
  /** Asks the host to keep `tag` as this plugin's language, first in its
   *  chain; `null` clears it. The language changes when the host says so,
   *  with a `locale` message, not when this resolves. */
  setLocale(tag: string | null): Promise<void>
  onChange(fn: () => void): () => void
}

export interface I18nEnv {
  /** Sends the host command `hew.i18n.set_locale`. */
  setLocale(tag: string | null): Promise<unknown>
  /** Reports what a listener threw. */
  report(what: string, e: unknown): void
}

export interface I18nRuntime {
  api: I18n
  /** The host's `locale` message. Anything malformed is ignored. */
  receive(message: { chain?: unknown; messages?: unknown }): void
}

/** The tag Intl takes for number and plural rules: the first of the chain
 *  that it accepts, else `en`. */
function intlTag(chain: readonly string[]): string {
  for (const tag of chain) {
    try {
      Intl.getCanonicalLocales(tag)
      new Intl.NumberFormat(tag)
      return tag
    } catch {
      /* not a tag this engine knows */
    }
  }
  return 'en'
}

export function createI18n(env: I18nEnv): I18nRuntime {
  const i18n = setupI18n({})
  // The throwing form: `compileMessage` logs a bad message and answers its
  // text, where `t` is to answer the key.
  i18n.setMessagesCompiler(compileMessageOrThrow)
  let chain: string[] = []
  let messages: Record<string, string> = Object.create(null) as Record<string, string>
  const listeners = new Set<() => void>()

  const t = (key: string, vars?: Record<string, string | number>): string => {
    if (typeof key !== 'string') return ''
    try {
      if (chain.length === 0 || !Object.prototype.hasOwnProperty.call(messages, key)) return key
      const message = messages[key]
      if (message === '') return ''
      const values = typeof vars === 'object' && vars !== null ? vars : undefined
      const out = i18n._(key, values)
      return typeof out === 'string' ? out : key
    } catch {
      return key
    }
  }

  const api: I18n = {
    get locale() {
      return chain[0] ?? null
    },
    get chain() {
      return [...chain]
    },
    t,
    setLocale(tag) {
      if (tag !== null && typeof tag !== 'string') return Promise.reject(new TypeError('a language tag is a string, or null'))
      return env.setLocale(tag).then(() => undefined)
    },
    onChange(fn) {
      if (typeof fn !== 'function') throw new TypeError('a listener is a function')
      listeners.add(fn)
      return () => {
        listeners.delete(fn)
      }
    },
  }

  return {
    api,
    receive(message) {
      const tags = message.chain
      const given = message.messages
      if (!Array.isArray(tags) || typeof given !== 'object' || given === null) return
      const nextChain: string[] = []
      for (const tag of tags) {
        if (typeof tag !== 'string' || tag.length === 0 || tag.length > MAX_TAG_CHARS || nextChain.length >= MAX_TAGS) return
        nextChain.push(tag)
      }
      const next = Object.create(null) as Record<string, string>
      let count = 0
      for (const key of Object.keys(given)) {
        if (count >= MAX_MERGED_MESSAGES) break
        const value = (given as Record<string, unknown>)[key]
        if (typeof value !== 'string' || key.length === 0 || charCount(key, MAX_KEY_CHARS) > MAX_KEY_CHARS || charCount(value, MAX_MESSAGE_CHARS) > MAX_MESSAGE_CHARS) continue
        next[key] = value
        count++
      }
      chain = nextChain
      messages = next
      try {
        const tag = intlTag(chain)
        i18n.loadAndActivate({ locale: tag, messages: next })
      } catch (e) {
        env.report('the language could not be set; hew.i18n.t answers keys', e)
        chain = []
      }
      for (const fn of [...listeners]) {
        try {
          fn()
        } catch (e) {
          env.report('a language listener', e)
        }
      }
    },
  }
}
