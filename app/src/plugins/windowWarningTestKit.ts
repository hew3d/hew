/* oxlint-disable lingui/no-unlocalized-strings -- the English a spec compares with. */
/**
 * The plugin-window warning's strings, and a way for a spec to stand in a
 * build. Imports no test runner, so it type-checks as app code.
 */

export const FIRM =
  "This plugin opens a window. In this browser, a plugin's window can send what the plugin reads to the internet without asking you. Go ahead only if you trust who made it."
export const SOFT =
  "This plugin opens a window. A plugin's window may be able to send what the plugin reads to the internet without asking you. Go ahead only if you trust who made it."
export const FIRM_SHORT = 'Its window can send what it reads to the internet without asking you.'
export const SOFT_SHORT = 'Its window may be able to send what it reads to the internet without asking you.'

/** Any form of the warning, or its bare code. */
export const ANY_WARNING = /window_can_send|send what (the plugin|it) reads to the internet/
