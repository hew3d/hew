/* oxlint-disable lingui/no-unlocalized-strings -- CSS custom property names; nothing here is shown to a person. */
/**
 * The theme tokens a plugin window is given: public names (`--hew-*`), each
 * read from the app's own token of the same meaning as it is computed on
 * the app's root now. The public names are a contract with plugin authors;
 * the internal ones may change, and a renamed one is caught by the test that
 * reads this table.
 */

/** Public token, and the app token it is read from (or a constant). */
export const THEME_TOKENS: readonly (readonly [string, { from: string } | { value: string }])[] = [
  ['--hew-surface', { from: '--surface-window' }],
  ['--hew-surface-panel', { from: '--surface-panel' }],
  ['--hew-surface-input', { from: '--surface-input' }],
  ['--hew-surface-hover', { from: '--surface-hover' }],
  ['--hew-text', { from: '--text-primary' }],
  ['--hew-text-secondary', { from: '--text-secondary' }],
  ['--hew-text-muted', { from: '--text-muted' }],
  ['--hew-border', { from: '--border-panel' }],
  ['--hew-border-strong', { from: '--border-strong' }],
  ['--hew-border-hairline', { from: '--border-hairline' }],
  ['--hew-accent', { from: '--accent-base' }],
  ['--hew-accent-strong', { from: '--accent-strong' }],
  ['--hew-on-accent', { value: '#ffffff' }],
  ['--hew-accent-tint', { from: '--accent-tint-15' }],
  ['--hew-accent-border', { from: '--accent-border' }],
  ['--hew-accent-text', { from: '--accent-text-on-tint' }],
  ['--hew-danger', { from: '--danger-base' }],
  ['--hew-warning', { from: '--status-warning' }],
  ['--hew-success', { from: '--status-solid' }],
  ['--hew-font', { from: '--font-family-ui' }],
  ['--hew-font-mono', { from: '--font-family-mono' }],
  ['--hew-font-size', { from: '--font-size-body' }],
  ['--hew-font-size-small', { from: '--font-size-panel-header' }],
  ['--hew-radius', { from: '--radius-control' }],
  ['--hew-space-s', { from: '--space-1' }],
  ['--hew-space-m', { from: '--space-3' }],
  ['--hew-space-l', { from: '--space-7' }],
]

/** Every public token with its value on `root` now. */
export function readThemeTokens(root: Element = document.documentElement): Record<string, string> {
  const style = getComputedStyle(root)
  const out: Record<string, string> = {}
  for (const [name, source] of THEME_TOKENS) out[name] = 'value' in source ? source.value : style.getPropertyValue(source.from).trim()
  return out
}
