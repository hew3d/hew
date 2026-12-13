/* oxlint-disable lingui/no-unlocalized-strings -- plugin install copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * The web's questions about an installed plugin (turn on, go back, remove),
 * shared by Settings > Plugins and the Shop Mode sheet. On the desktop the
 * shell asks these itself.
 */

import { useEffect, useRef, type CSSProperties } from 'react'
import { createPortal } from 'react-dom'
import { WINDOWS_LINE } from './ConsentSheet'
import { useSheetZ } from '../panels/sheetZ'
import { buttonStyle } from './styles'

export const noteStyle: CSSProperties = { fontSize: '11px', lineHeight: 1.5, color: 'var(--text-faint, #888)', maxWidth: '36em' }

/** The keys of a confirmation: focus starts on its safe button (Cancel),
 *  Escape cancels, Enter does nothing so a stray key never accepts, Tab stays
 *  inside the confirmation, and focus goes back to what had it (or to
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
      } else if (e.key === 'Tab' && box.current !== null) {
        const items = Array.from(box.current.querySelectorAll<HTMLElement>('button:not([disabled])'))
        if (items.length === 0) return
        const first = items[0]
        const last = items[items.length - 1]
        const at = document.activeElement
        if (!box.current.contains(at) || (e.shiftKey && at === first)) {
          e.preventDefault()
          ;(e.shiftKey ? last : first).focus()
        } else if (!e.shiftKey && at === last) {
          e.preventDefault()
          first.focus()
        }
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

/** The web's in-pane "Go back to ...?": the same keys as the turn-on sheet. */
export function RollbackConfirm({
  id,
  version,
  lines,
  showsWindows,
  onKeep,
  onRollBack,
}: {
  id: string
  version: string
  lines: string[]
  showsWindows: boolean
  onKeep: () => void
  onRollBack: () => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const keep = useRef<HTMLButtonElement>(null)
  useConfirmKeys(box, keep, onKeep)
  return (
    <div ref={box} role="group" aria-label={`Go back to ${version}?`} style={{ marginTop: '8px' }}>
      <div>Go back to {version}? It will be able to:</div>
      <div data-consent="id" style={{ fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{`ID: ${id}`}</div>
      {showsWindows && <div data-consent="windows">{WINDOWS_LINE}</div>}
      <ul style={{ margin: '4px 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
        {lines.length === 0 ? <li>Nothing. It asks for no permissions.</li> : lines.map((t) => <li key={t}>{t}</li>)}
      </ul>
      <div style={{ display: 'flex', gap: '6px' }}>
        <button ref={keep} type="button" style={buttonStyle()} onClick={onKeep}>
          Keep this version
        </button>
        <button type="button" style={buttonStyle(false, true)} onClick={onRollBack}>
          Roll back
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
          Turn on this plugin?
        </h2>
        <div style={{ marginTop: '8px', overflowWrap: 'anywhere' }}>
          {name} will run in a sandbox. It will be able to:
        </div>
        <div data-consent="id" style={{ marginTop: '2px', fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{`ID: ${id}`}</div>
        {showsWindows && (
          <div data-consent="windows" style={{ marginTop: '4px' }}>
            {WINDOWS_LINE}
          </div>
        )}
        <ul style={{ margin: '4px 0 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
          {lines.length === 0 ? <li>Nothing. It asks for no permissions.</li> : lines.map((t) => <li key={t}>{t}</li>)}
        </ul>
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: '8px', marginTop: '14px' }}>
          <button ref={cancelButton} type="button" onClick={onCancel} style={buttonStyle()}>
            Cancel
          </button>
          <button type="button" onClick={onAccept} style={buttonStyle(false, true)}>
            Turn On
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
  confirming,
  onAsk,
  onKeep,
  onRemove,
}: {
  id: string
  label: string
  confirming: boolean
  onAsk: () => void
  onKeep: () => void
  onRemove: () => void
}) {
  if (!confirming) {
    return (
      <button type="button" data-uninstall={id} style={buttonStyle()} onClick={onAsk}>
        Uninstall
      </button>
    )
  }
  return <RemoveConfirm id={id} label={label} onKeep={onKeep} onRemove={onRemove} />
}

/** The web's "Remove ...?": the same keys as the turn-on sheet; focus goes
 *  back to the Uninstall button, which comes back in this one's place. */
function RemoveConfirm({ id, label, onKeep, onRemove }: { id: string; label: string; onKeep: () => void; onRemove: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  const keep = useRef<HTMLButtonElement>(null)
  useConfirmKeys(box, keep, onKeep, () => document.querySelector<HTMLElement>(`[data-uninstall="${CSS.escape(id)}"]`))
  return (
    <div ref={box} role="group" aria-label={`Uninstall ${label}?`} style={{ display: 'flex', flexDirection: 'column', gap: '6px', alignItems: 'flex-end' }}>
      <div style={noteStyle}>Remove {label} and its settings?</div>
      <div data-consent="id" style={{ fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{`ID: ${id}`}</div>
      <div style={{ display: 'flex', gap: '6px' }}>
        <button ref={keep} type="button" style={buttonStyle()} onClick={onKeep}>
          Keep it
        </button>
        <button type="button" data-uninstall-confirm={id} style={buttonStyle(false, true)} onClick={onRemove}>
          Uninstall
        </button>
      </div>
    </div>
  )
}
