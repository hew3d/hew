/* oxlint-disable lingui/no-unlocalized-strings -- storage keys. */
/** Grid or list on the Library's Plugins side, remembered per view. */

export type ViewForm = 'list' | 'grid'
export type ViewName = 'installed' | 'list'

const KEYS: Record<ViewName, string> = {
  installed: 'hew.plugins.view.installed',
  list: 'hew.plugins.view.list',
}
const DEFAULTS: Record<ViewName, ViewForm> = { installed: 'list', list: 'grid' }

export function readViewForm(which: ViewName): ViewForm {
  try {
    const stored = localStorage.getItem(KEYS[which])
    return stored === 'list' || stored === 'grid' ? stored : DEFAULTS[which]
  } catch {
    return DEFAULTS[which]
  }
}

export function writeViewForm(which: ViewName, form: ViewForm): void {
  try {
    localStorage.setItem(KEYS[which], form)
  } catch {
    /* kept for this window only */
  }
}
