/**
 * The plugin-window warning as the sheets and cards show it. Rust and the
 * kernel report only {@link WINDOW_CAN_SEND}; which words it gets, and
 * whether any, is the build's (`windowWarning.ts`).
 */

import { createContext, useContext, type CSSProperties, type ReactNode } from 'react'
import { i18n } from '@lingui/core'
import { msg, t } from '@lingui/core/macro'
import { currentWindowWarning, type WindowWarning } from './windowWarning'

/** The warning code for a manifest that declares a window. */
export const WINDOW_CAN_SEND = 'window_can_send'

/** Set around Shop Mode's plugin screens, where no window opens. */
export const InShop = createContext(false)

export function useWindowWarning(): WindowWarning {
  return currentWindowWarning(useContext(InShop))
}

/** The sentences a sheet shows before the person says yes, or null. */
export function longWindowWarning(warning: WindowWarning): string | null {
  if (warning === 'firm') return i18n._(msg`This plugin opens a window. In this browser, a plugin's window can send what the plugin reads to the internet without asking you. Go ahead only if you trust who made it.`)
  if (warning === 'soft') return i18n._(msg`This plugin opens a window. A plugin's window may be able to send what the plugin reads to the internet without asking you. Go ahead only if you trust who made it.`)
  return null
}

/** The standing line on a card or a plugin's page, or null. */
export function shortWindowWarning(warning: WindowWarning): string | null {
  if (warning === 'firm') return i18n._(msg`Its window can send what it reads to the internet without asking you.`)
  if (warning === 'soft') return i18n._(msg`Its window may be able to send what it reads to the internet without asking you.`)
  return null
}

/** A card's warning lines: the window code worded or left out, and any other
 *  line as it came. */
export function cardWarnings(warnings: readonly string[], warning: WindowWarning): string[] {
  return warnings.flatMap((w) => {
    if (w !== WINDOW_CAN_SEND) return [w]
    const line = shortWindowWarning(warning)
    return line === null ? [] : [line]
  })
}

const boxStyle: CSSProperties = {
  marginTop: '12px',
  padding: '8px 10px',
  border: '1px solid var(--status-warning, #e8c84a)',
  borderRadius: '6px',
  background: 'color-mix(in srgb, var(--status-warning, #e8c84a) 14%, transparent)',
  color: 'var(--text-primary, #eee)',
}

/** The "Warnings from Hew" box; nothing for no lines. */
export function WarningBox({ lines }: { lines: readonly string[] }): ReactNode {
  if (lines.length === 0) return null
  return (
    <div role="group" aria-label={t`Warnings from Hew`} data-consent="warnings" style={boxStyle}>
      {lines.map((line) => (
        <div key={line}>{line}</div>
      ))}
    </div>
  )
}
