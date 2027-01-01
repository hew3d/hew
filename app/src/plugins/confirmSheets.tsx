/**
 * The web's questions about an installed plugin (turn on, go back, remove),
 * shared by Settings > Plugins and the Shop Mode sheet. On the desktop the
 * shell asks these itself.
 */

import { useEffect, useRef, type CSSProperties } from 'react'
import { createPortal } from 'react-dom'
import { t } from '@lingui/core/macro'
import { consentLine } from './permissionCopy'
import { longWindowWarning, useWindowWarning, WarningBox } from './windowWarningParts'
import { useSheetZ } from '../panels/sheetZ'
import { focusAs, isTabKey } from '../input/keyboard'
import { buttonStyle } from './styles'

export const noteStyle: CSSProperties = { fontSize: '11px', lineHeight: 1.5, color: 'var(--text-faint, #888)', maxWidth: '36em' }

/** The keys of a confirmation: focus starts on its safe button (Cancel),
 *  Escape cancels, Enter does nothing so a stray key never accepts, Tab and
 *  Shift+Tab move between its buttons and never leave it, and focus goes back to what had it (or to
 *  `restore`'s element, when that one has since been replaced). */
function useConfirmKeys(
  box: React.RefObject<HTMLElement | null>,
  safe: React.RefObject<HTMLElement | null>,
  onCancel: () => void,
  restore?: () => HTMLElement | null,
): void {
  const onCancelRef = useRef(onCancel)
  onCancelRef.current = onCancel
  const restoreRef = useRef(restore)
  restoreRef.current = restore
  useEffect(() => {
    const before = document.activeElement
    safe.current?.focus()
    // Escape is this confirmation's while it is open: Settings' own
    // handler, which runs first, leaves it alone (`settingsEscape.ts`).
    const marked = box.current
    marked?.setAttribute('data-settings-escape-child', '')
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onCancelRef.current()
      } else if (e.key === 'Enter') {
        e.preventDefault()
        e.stopPropagation()
      } else if (isTabKey(e) && !e.ctrlKey && !e.metaKey && box.current !== null) {
        const items = Array.from(box.current.querySelectorAll<HTMLElement>('button:not([disabled])'))
        if (items.length === 0) return
        // Moved here on every press: Safari's own Tab skips buttons, which
        // would leave the focus on nothing or behind the confirmation.
        e.preventDefault()
        const at = items.indexOf(document.activeElement as HTMLElement)
        const to = at === -1 ? (e.shiftKey ? items.length - 1 : 0) : (at + (e.shiftKey ? -1 : 1) + items.length) % items.length
        focusAs(items[to], true)
      }
    }
    document.addEventListener('keydown', onKey, true)
    return () => {
      document.removeEventListener('keydown', onKey, true)
      marked?.removeAttribute('data-settings-escape-child')
      const kept = before instanceof HTMLElement && before.isConnected && before !== document.body ? before : null
      const back = kept ?? restoreRef.current?.() ?? null
      back?.focus()
    }
  }, [box, safe])
}

/** The web's in-pane "Go back to ...?", or "Update to ...?" for a kept version
 *  above the installed one: the same keys as the turn-on sheet. */
export function RollbackConfirm({
  id,
  version,
  update = false,
  lines,
  showsWindows,
  onKeep,
  onRollBack,
}: {
  id: string
  version: string
  update?: boolean
  lines: string[]
  showsWindows: boolean
  onKeep: () => void
  onRollBack: () => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const keep = useRef<HTMLButtonElement>(null)
  // Roll back is disabled while this question is prepared, which takes its
  // focus away before the question can record it.
  useConfirmKeys(box, keep, onKeep, () =>
    document.querySelector<HTMLElement>(`[data-rollback="${CSS.escape(id)}"], [data-kept-update="${CSS.escape(id)}"]`),
  )
  const windowLine = longWindowWarning(useWindowWarning())
  return (
    <div ref={box} role="group" aria-label={update ? t`Update to ${version}?` : t`Go back to ${version}?`} style={{ marginTop: '8px' }}>
      <div>
        {update ? t`Update to ${version}? It will be able to:` : t`Go back to ${version}? It will be able to:`}
      </div>
      <div data-consent="id" style={{ fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{t`ID: ${id}`}</div>
      {showsWindows && <div data-consent="windows">{consentLine('shows_windows')}</div>}
      <WarningBox lines={showsWindows && windowLine !== null ? [windowLine] : []} />
      <ul style={{ margin: '4px 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
        {lines.length === 0 ? (
          <li>
            {t`Nothing. It has no permissions.`}
          </li>
        ) : (
          lines.map((line) => <li key={line}>{line}</li>)
        )}
      </ul>
      <div style={{ display: 'flex', gap: '6px' }}>
        <button ref={keep} type="button" style={buttonStyle()} onClick={onKeep}>
          {t`Keep this version`}
        </button>
        <button type="button" style={buttonStyle(false, true)} onClick={onRollBack}>
          {update ? t`Update` : t`Roll back`}
        </button>
      </div>
    </div>
  )
}

/** The web's "Turn on this plugin?": Cancel has focus, Escape cancels and
 *  Enter does nothing, so a stray key never turns a plugin on. */
export function TurnOnSheet({
  id,
  name,
  lines,
  showsWindows,
  onAccept,
  onCancel,
}: {
  id: string
  name: string
  lines: string[]
  showsWindows: boolean
  onAccept: () => void
  onCancel: () => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const cancelButton = useRef<HTMLButtonElement>(null)
  const zIndex = useSheetZ()
  useConfirmKeys(box, cancelButton, onCancel)
  const windowLine = longWindowWarning(useWindowWarning())

  return createPortal(
    <div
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
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby="plugin-turn-on-title"
        style={{
          width: 'min(420px, calc(100vw - 32px))',
          padding: '16px 18px',
          background: 'var(--surface-window, #1a1a1a)',
          color: 'var(--text-secondary, #ddd)',
          border: '1px solid var(--border-hairline, #333)',
          borderRadius: '10px',
          boxShadow: 'var(--shadow-palette, 0 8px 32px rgba(0,0,0,0.6))',
          fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
          fontSize: '13px',
        }}
      >
        <h2 id="plugin-turn-on-title" style={{ margin: 0, fontSize: '15px', color: 'var(--text-primary, #eee)' }}>
          {t`Turn on this plugin?`}
        </h2>
        <div style={{ marginTop: '8px', overflowWrap: 'anywhere' }}>
          {t`${name} will run in a sandbox. It will be able to:`}
        </div>
        <div data-consent="id" style={{ marginTop: '2px', fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{t`ID: ${id}`}</div>
        {showsWindows && (
          <div data-consent="windows" style={{ marginTop: '4px' }}>
            {consentLine('shows_windows')}
          </div>
        )}
        <WarningBox lines={showsWindows && windowLine !== null ? [windowLine] : []} />
        <ul style={{ margin: '4px 0 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
          {lines.length === 0 ? (
            <li>
              {t`Nothing. It asks for no permissions.`}
            </li>
          ) : (
            lines.map((line) => <li key={line}>{line}</li>)
          )}
        </ul>
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: '8px', marginTop: '14px' }}>
          <button ref={cancelButton} type="button" onClick={onCancel} style={buttonStyle()}>
            {t`Cancel`}
          </button>
          <button type="button" onClick={onAccept} style={buttonStyle(false, true)}>
            {t`Turn On`}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

/** "Uninstall", which asks before it does anything. */
export function RemoveControls({
  id,
  label,
  dependents,
  confirming,
  onAsk,
  onKeep,
  onRemove,
}: {
  id: string
  label: string
  /** The names of the plugins removing this one turns off. */
  dependents: string[]
  confirming: boolean
  onAsk: () => void
  onKeep: () => void
  onRemove: () => void
}) {
  if (!confirming) {
    return (
      <button type="button" data-uninstall={id} style={buttonStyle()} onClick={onAsk}>
        {t`Uninstall`}
      </button>
    )
  }
  return <RemoveConfirm id={id} label={label} dependents={dependents} onKeep={onKeep} onRemove={onRemove} />
}

/** The web's "Remove ...?": the same keys as the turn-on sheet; focus goes
 *  back to the Uninstall button, which comes back in this one's place. */
function RemoveConfirm({ id, label, dependents, onKeep, onRemove }: { id: string; label: string; dependents: string[]; onKeep: () => void; onRemove: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  const names = dependents.join(', ')
  const keep = useRef<HTMLButtonElement>(null)
  useConfirmKeys(box, keep, onKeep, () => document.querySelector<HTMLElement>(`[data-uninstall="${CSS.escape(id)}"]`))
  return (
    <div ref={box} role="group" aria-label={t`Uninstall ${label}?`} style={{ display: 'flex', flexDirection: 'column', gap: '6px', alignItems: 'flex-end' }}>
      <div style={noteStyle}>
        {t`Remove ${label} and its settings?`}
      </div>
      {dependents.length > 0 && (
        <div style={{ ...noteStyle, overflowWrap: 'anywhere' }}>
          {t`These plugins need it and will be turned off: ${names}.`}
        </div>
      )}
      <div data-consent="id" style={{ fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{t`ID: ${id}`}</div>
      <div style={{ display: 'flex', gap: '6px' }}>
        <button ref={keep} type="button" style={buttonStyle()} onClick={onKeep}>
          {t`Keep it`}
        </button>
        <button type="button" data-uninstall-confirm={id} style={buttonStyle(false, true)} onClick={onRemove}>
          {t`Uninstall`}
        </button>
      </div>
    </div>
  )
}
