/* oxlint-disable lingui/no-unlocalized-strings -- host plumbing for plugin print pages; no words a person reads. */
/**
 * What the print store (`printStore.ts`) sees of the plugin host
 * (docs/design/plugins/impl/M5-PLAN.md D16, D17, D18, D29): the page sets of
 * every enabled plugin, read from the contributions store, with each text
 * resolved in that plugin's own language; each set's plugin state; and the
 * events that make the store ask again, `sets` (the list or a plugin's
 * state changed), `units` and `language`.
 *
 * The facade owns no state of its own. A plugin that is off, uninstalled or
 * not enabled is not in the contributions store and so has no set (D18).
 */
import type { ContributionStore, ContributedPlugin } from './contributionStore'
import { localText, NO_LANG, pluginName } from './contributionView'
import type { CallResult } from './hostCore'
import type { PrintHostChange, PrintHostFacade, PrintOptionSource, PrintSetSource, SetState } from './printStore'
import type { OptionField, PrintPageContribution } from './types'

export interface PrintFacadeDeps {
  contributions: ContributionStore
  callCommand(plugin: string, command: string, params: unknown): Promise<CallResult<unknown>>
  hostConsole(plugin: string, text: string, key: string): void
  /** Calls the listener when the length format, precision or Hew's language changes; returns the stop. */
  onUnitsChange(listener: () => void): () => void
  /** Calls the listener when Hew's language changes; returns the stop. */
  onLocaleChange(listener: () => void): () => void
  /** Hew's language, the last tag of every chain. */
  hewLocale(): string
}

const stateOf = (p: ContributedPlugin): SetState => (p.state === 'crashed' ? 'crashed' : p.state === 'blocked' ? 'blocked' : 'running')

function optionSource(o: OptionField, lang: NonNullable<ContributedPlugin['lang']>): PrintOptionSource {
  return {
    id: o.id,
    kind: o.kind,
    label: localText(o.label, lang, o.id),
    ...(o.default !== undefined && o.default !== null ? { default: o.default } : {}),
    ...(o.min !== undefined && o.min !== null ? { min: o.min } : {}),
    ...(o.max !== undefined && o.max !== null ? { max: o.max } : {}),
    ...(o.step !== undefined && o.step !== null ? { step: o.step } : {}),
    ...(o.kind === 'select' ? { choices: (o.choices ?? []).map((c) => ({ value: c.value, label: localText(c.label, lang, c.value), ...(c.limits ? { limits: c.limits } : {}) })) } : {}),
  }
}

function setSource(p: ContributedPlugin, page: PrintPageContribution): PrintSetSource {
  const lang = p.lang ?? NO_LANG
  return {
    plugin: p.id,
    pluginName: pluginName(p.id, p.manifest.name, lang),
    id: page.id,
    label: localText(page.label, lang, page.id),
    area: page.area === 'paper' ? 'paper' : 'drawing',
    ...(page.orientation ? { orientation: page.orientation } : {}),
    count: page.count,
    page: page.page,
    state: stateOf(p),
    ...(p.blockedLine === undefined ? {} : { blockedLine: p.blockedLine }),
    options: (page.options ?? []).map((o) => optionSource(o, lang)),
  }
}

/** The first tag of a plugin's language chain (D36), else Hew's language. */
const firstTag = (p: ContributedPlugin | undefined, hew: string): string => p?.lang?.chain[0] ?? hew

export function createPrintHostFacade(deps: PrintFacadeDeps): PrintHostFacade & { dispose(): void } {
  const subscribers = new Set<(change: PrintHostChange) => void>()
  const emit = (change: PrintHostChange): void => {
    for (const fn of [...subscribers]) fn(change)
  }
  const plugins = (): readonly ContributedPlugin[] => deps.contributions.snapshot().plugins
  let started: (() => void)[] | null = null
  // The first tag of each plugin's chain as last seen: a change in one is a
  // language change for that plugin's pages.
  let tags = new Map<string, string>()
  const start = (): void => {
    tags = new Map(plugins().map((p) => [p.id, firstTag(p, deps.hewLocale())]))
    started = [
      deps.contributions.subscribe(() => {
        const next = new Map(plugins().map((p) => [p.id, firstTag(p, deps.hewLocale())]))
        const moved = [...next].some(([id, tag]) => tags.has(id) && tags.get(id) !== tag)
        tags = next
        emit(moved ? 'language' : 'sets')
      }),
      deps.onUnitsChange(() => emit('units')),
      deps.onLocaleChange(() => emit('language')),
    ]
  }
  const stop = (): void => {
    for (const off of started ?? []) off()
    started = null
  }
  return {
    dispose() {
      subscribers.clear()
      stop()
    },
    sets: () => plugins().flatMap((p) => (p.manifest.contributes?.printPages ?? []).map((page) => setSource(p, page))),
    callCommand: (plugin, command, params) => deps.callCommand(plugin, command, params),
    hostConsole: (plugin, text, key) => deps.hostConsole(plugin, text, key),
    locale: (plugin) => firstTag(plugins().find((p) => p.id === plugin), deps.hewLocale()),
    subscribe(fn) {
      subscribers.add(fn)
      if (started === null) start()
      return () => {
        subscribers.delete(fn)
        if (subscribers.size === 0) stop()
      }
    },
  }
}
