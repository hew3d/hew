import { t } from '@lingui/core/macro'
import { formatNumber } from '../i18n/format'
import { MAX_PRINT_PAGES } from './layout'

/** The red line shown while Print is disabled for a too-large scaled print
 * (shared by the desktop dialog and the Shop Mode sheet). */
export function overCeilingText(pagesNeeded: number): string {
  const needed = formatNumber(pagesNeeded, { maxFractionDigits: 0 })
  const most = formatNumber(MAX_PRINT_PAGES, { maxFractionDigits: 0 })
  return t`This needs ${needed} pages. The most Hew can print at once is ${most}. Pick a smaller scale.`
}
