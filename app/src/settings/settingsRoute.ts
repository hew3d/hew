/** Whether the `#settings` hash selects the Settings window (D38): on the
 *  macOS desktop only, the one place a separate window shows it. */
export function isSettingsWindowRoute(hash: string, desktop: boolean, mac: boolean): boolean {
  return desktop && mac && hash.startsWith('#settings')
}

/** Whether the `#about` hash selects the About window (M33): the macOS
 *  desktop only, as `#settings` is. */
export function isAboutWindowRoute(hash: string, desktop: boolean, mac: boolean): boolean {
  return desktop && mac && hash.startsWith('#about')
}
