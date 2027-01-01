/**
 * PluginSheet: the modal frame of a sheet Hew draws for a running plugin
 * (`AskSheet`, `OpenUrlSheet`). It names the plugin in Hew's own place at the
 * top. Cancel has focus, Escape cancels, Enter does nothing so a stray key
 * never accepts, and Tab stays inside. Focus goes back where it was when the
 * sheet closes.
 *
 * Each plugin may have a sheet open, so more than one can be on screen: only
 * the last to open, which is the one on top, takes keys.
 */

import { t } from '@lingui/core/macro'
import { useLayoutEffect, useRef, type CSSProperties, type ReactElement, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { cleanText, MAX_NAME_CHARS } from './pluginText'
import { useSheetZ } from '../panels/sheetZ'
import { focusAs, isTabKey } from '../input/keyboard'

const open: object[] = []

// oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS selector, not text
const FOCUSABLE = 'button:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex="0"]'

const boxStyle: CSSProperties = {
  width: 'min(440px, calc(100vw - 32px))',
  maxHeight: 'min(560px, calc(100vh - 32px))',
  display: 'flex',
  flexDirection: 'column',
  background: 'var(--surface-window, #1a1a1a)',
  color: 'var(--text-secondary, #ddd)',
  border: '1px solid var(--accent-base, #5b8cff)',
  borderRadius: '10px',
  boxShadow: 'var(--shadow-palette, 0 8px 32px rgba(0,0,0,0.6))',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  fontSize: '13px',
}

export interface PluginSheetProps {
  pluginName: string
  /** Already safe to show. */
  heading: string
  cancelRef: RefObject<HTMLButtonElement | null>
  onCancel: () => void
  children: ReactNode
  /** The buttons, which stay in view while the rest scrolls. */
  buttons: ReactNode
  /** Attributes of the sheet's root, such as a sheet's own marker. */
  rootAttributes?: Record<string, string>
}

export function PluginSheet({ pluginName, heading, cancelRef, onCancel, children, buttons, rootAttributes }: PluginSheetProps): ReactElement {
  const box = useRef<HTMLDivElement>(null)
  const zIndex = useSheetZ()
  const onCancelRef = useRef(onCancel)
  onCancelRef.current = onCancel

  useLayoutEffect(() => {
    const me = {}
    open.push(me)
    const before = document.activeElement
    cancelRef.current?.focus()
    // In the capture phase, so the window behind never sees these keys.
    const onKey = (e: KeyboardEvent): void => {
      const root = box.current
      if (root === null || open[open.length - 1] !== me) return
      // A key that belongs to an input method's composition is its own.
      const composing = e.isComposing || e.keyCode === 229
      if (e.key === 'Escape') {
        e.stopPropagation()
        if (composing) return
        e.preventDefault()
        onCancelRef.current()
      } else if (e.key === 'Enter') {
        e.stopPropagation()
        if (!composing) e.preventDefault()
      } else if (isTabKey(e)) {
        const items = Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE))
        if (items.length === 0) return
        const first = items[0]
        const last = items[items.length - 1]
        const at = document.activeElement
        if (!root.contains(at) || (e.shiftKey && at === first)) {
          e.preventDefault()
          focusAs(e.shiftKey ? last : first, true)
        } else if (!e.shiftKey && at === last) {
          e.preventDefault()
          focusAs(first, true)
        }
      }
    }
    document.addEventListener('keydown', onKey, true)
    return () => {
      document.removeEventListener('keydown', onKey, true)
      open.splice(open.indexOf(me), 1)
      if (before instanceof HTMLElement && before.isConnected) before.focus()
    }
  }, [cancelRef])

  const name = cleanText(pluginName, MAX_NAME_CHARS)
  return createPortal(
    <div
      data-plugin-sheet=""
      {...rootAttributes}
      onClick={(e) => e.stopPropagation()}
      style={{
        position: 'fixed',
        inset: 0,
        zIndex,
        background: 'var(--backdrop-dim, rgba(8,10,13,0.45))',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
      }}
    >
      <div ref={box} role="dialog" aria-modal="true" aria-label={t`${name}: ${heading}`} style={boxStyle}>
        <div style={{ padding: '14px 18px 4px', overflowY: 'auto', minHeight: 0, flex: '1 1 auto' }}>
          <div style={{ fontWeight: 600, fontSize: '12px', overflowWrap: 'anywhere' }}>
            <bdi>{name}</bdi>
          </div>
          <h2 style={{ margin: '4px 0 0', fontSize: '15px', color: 'var(--text-primary, #eee)', overflowWrap: 'anywhere' }}>{heading}</h2>
          {children}
        </div>
        <div style={{ display: 'flex', justifyContent: 'flex-end', flexWrap: 'wrap', gap: '8px', padding: '12px 18px 16px' }}>{buttons}</div>
      </div>
    </div>,
    document.body,
  )
}
