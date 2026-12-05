/**
 * The units and theme a realm (the background, or a window's page) keeps, as
 * the host last pushed them, and who is told when they change. The first
 * message of each is the initial value, not a change.
 */

import type { ThemeMessage, UnitsMessage } from './protocol'

export type UnitsState = Omit<UnitsMessage, 't'>
export type ThemeName = ThemeMessage['theme']

export interface RealmState {
  /** A copy of the kept units. */
  units(): UnitsState
  onUnitsChange(fn: () => void): () => void
  /** The kept theme, or null before the first. */
  theme(): ThemeName | null
  onThemeChange(fn: (theme: ThemeName) => void): () => void
  receiveUnits(m: UnitsMessage): void
  receiveTheme(m: ThemeMessage): void
  /** Both a units and a theme message have come. */
  complete(): boolean
}

/** `report` is told of a listener that threw; the others still run. */
export function createRealmState(report: (what: string, e: unknown) => void): RealmState {
  let units: UnitsState = { format: 'm', precision: 3, locale: 'en' }
  let haveUnits = false
  let theme: ThemeName | null = null
  const tokens = new Map<string, string>()
  const unitsListeners = new Set<() => void>()
  const themeListeners = new Set<(theme: ThemeName) => void>()

  const subscribe = <T>(set: Set<T>, fn: T): (() => void) => {
    if (typeof fn !== 'function') throw new TypeError('a listener is a function')
    set.add(fn)
    return () => {
      set.delete(fn)
    }
  }
  const tell = <A extends unknown[]>(what: string, set: Set<(...args: A) => void>, ...args: A): void => {
    for (const fn of [...set]) {
      try {
        fn(...args)
      } catch (e) {
        report(what, e)
      }
    }
  }

  return {
    units: () => ({ ...units }),
    onUnitsChange: (fn) => subscribe(unitsListeners, fn),
    theme: () => theme,
    onThemeChange: (fn) => subscribe(themeListeners, fn),
    receiveUnits(m) {
      const changed = haveUnits && (m.format !== units.format || m.precision !== units.precision || m.locale !== units.locale)
      units = { format: m.format, precision: m.precision, locale: m.locale }
      haveUnits = true
      if (changed) tell('a units listener', unitsListeners)
    },
    receiveTheme(m) {
      const first = theme === null
      let changed = m.theme !== theme
      // A token a later message leaves out keeps its last value.
      const given = typeof m.tokens === 'object' && m.tokens !== null ? m.tokens : {}
      for (const key of Object.keys(given)) {
        if (tokens.get(key) !== given[key]) {
          tokens.set(key, given[key])
          changed = true
        }
      }
      theme = m.theme
      if (changed && !first) tell('a theme listener', themeListeners, m.theme)
    },
    complete: () => haveUnits && theme !== null,
  }
}
