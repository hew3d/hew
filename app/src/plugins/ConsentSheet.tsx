/**
 * ConsentSheet — what a plugin would be allowed to do, shown before it is
 * installed. A modal over whatever opened it (the Library's Plugins side, or
 * the editor).
 *
 * Hew's lines and the plugin's words are kept apart. Everything above "The
 * plugin says" is Hew's: the permission lines, the warnings, the unsigned
 * line. The plugin's own explanation sits in its own block below, as plain
 * text, never markup, so it cannot pass for Hew speaking. Escape cancels
 * (and does nothing while an install is being written, as Cancel does not);
 * Enter does nothing at all, so a stray keypress never installs; focus
 * starts on Cancel. The plugin's cleaned name and version are always shown.
 *
 * Under the name and version, in small type, is the plugin's id (Hew's
 * line, `data-consent="id"`), so a name the plugin chose cannot pass for
 * another plugin.
 *
 * In grant mode (`grant`, the lines the kernel gave for a change to a
 * plugin's optional permissions) it asks "Allow more for this plugin?" and
 * shows only the plugin's cleaned name and version, what the change would
 * add and Hew's warnings; it accepts with "Allow". Cancel has focus and
 * Enter accepts nothing, as everywhere here.
 *
 * In review mode (`consent.review`, a folder plugin whose manifest now asks
 * for something different) it asks "Allow this plugin's changes?", says so
 * in place of what it replaces, lists what it now asks for and what it no
 * longer asks for, and accepts with "Allow".
 */

import { useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { i18n, type MessageDescriptor } from '@lingui/core'
import { msg, t } from '@lingui/core/macro'
import { useCheckSources } from '../settings/checkSources'
import { consentLine, permissionText } from './permissionCopy'
import { PathText } from './pathText'
import { longWindowWarning, useWindowWarning, WarningBox, WINDOW_CAN_SEND } from './windowWarningParts'
import { cleanText, listedLine, MAX_NAME_CHARS } from './pluginText'
import { buttonStyle } from './styles'
import type { ConsentPayload, PermissionLine } from './types'
import { useSheetZ } from '../panels/sheetZ'
import { focusAs, isTabKey } from '../input/keyboard'

export { REVIEW_LINE, UNSIGNED_LINE } from './permissionCopy'

export interface ConsentSheetProps {
  consent: ConsentPayload
  onInstall: () => void
  onCancel: () => void
  /** An install is being written; the buttons wait. */
  busy?: boolean
  /** A refusal to show above the buttons (the sheet stays open). */
  error?: string | null
  /** Grant mode: what a change to the plugin's permissions would add, and
   *  the warnings its result triggers, as the kernel wrote them. Only
   *  `consent.name` and `consent.version` are used besides. */
  grant?: { added: PermissionLine[]; warnings: string[] }
  /** The pending install is gone or stale: accepting is off. */
  lost?: boolean
}

const sectionTitle: CSSProperties = {
  margin: '14px 0 4px',
  fontSize: '12px',
  fontWeight: 600,
  color: 'var(--text-primary, #eee)',
}

const listStyle: CSSProperties = { margin: 0, paddingInlineStart: '18px', lineHeight: 1.5 }

/** The most lines a list shows before "Show all"; a huge manifest must not
 *  push the warnings or the buttons out of reach. */
export const MAX_LINES_SHOWN = 12

function Lines({ lines, highlight }: { lines: PermissionLine[]; highlight?: boolean }) {
  const [all, setAll] = useState(false)
  const shown = all ? lines : lines.slice(0, MAX_LINES_SHOWN)
  const total = lines.length
  return (
    <>
      <ul style={listStyle}>
        {shown.map((l) => (
          <li
            key={l.name}
            data-permission={l.name}
            style={highlight ? { background: 'var(--accent-tint-15, rgba(91,140,255,0.15))', borderRadius: '3px' } : undefined}
          >
            <bdi>{permissionText(l.name, l.text)}</bdi>
          </li>
        ))}
      </ul>
      {lines.length > shown.length && (
        <button type="button" onClick={() => setAll(true)} style={{ ...buttonStyle(), marginTop: '6px' }}>
          {t`Show all ${total}`}
        </button>
      )}
    </>
  )
}

function Section({ heading, children }: { heading: ReactNode; children: ReactNode }) {
  return (
    <>
      <h3 style={sectionTitle}>{heading}</h3>
      {children}
    </>
  )
}

/** Said when nothing can be installed from an open sheet any more. */
export const CHANGED_LINE: MessageDescriptor = msg`This plugin changed while this was open. Choose it again.`

export function ConsentSheet({ consent, onInstall, onCancel, busy = false, error = null, grant, lost = false }: ConsentSheetProps) {
  // A refusal the commit itself gave says more than the lost hold after it.
  const problem = error ?? (lost && !busy ? i18n._(CHANGED_LINE) : null)
  const zIndex = useSheetZ()
  const checks = useCheckSources()
  const sheet = useRef<HTMLDivElement>(null)
  const cancel = useRef<HTMLButtonElement>(null)
  const onCancelRef = useRef(onCancel)
  onCancelRef.current = onCancel
  const busyRef = useRef(busy)
  busyRef.current = busy

  // Focus and keys are taken in layout effects, in the same task that puts the
  // sheet on screen. A passive effect runs later when the render did not come
  // from user input (the grant sheet's, which follows a kernel call), leaving
  // the sheet shown with focus still on the page behind and Enter not held.

  // Focus starts on Cancel and returns to what had it when the sheet closes.
  useLayoutEffect(() => {
    const before = document.activeElement
    cancel.current?.focus()
    return () => {
      if (before instanceof HTMLElement) before.focus()
    }
  }, [])

  // Keys are handled in the capture phase so what is behind never sees them.
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      const root = sheet.current
      if (root === null) return
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        // While the install is being written there is nothing to cancel.
        if (!busyRef.current) onCancelRef.current()
      } else if (e.key === 'Enter') {
        // No accidental accept: Enter activates nothing here.
        e.preventDefault()
        e.stopPropagation()
      } else if (isTabKey(e)) {
        const items = Array.from(root.querySelectorAll<HTMLElement>('button:not([disabled]), summary, [tabindex="0"]'))
        if (items.length === 0) return
        const first = items[0]
        const last = items[items.length - 1]
        const at = document.activeElement
        if (!root.contains(at)) {
          e.preventDefault()
          focusAs(first, true)
        } else if (e.shiftKey && at === first) {
          e.preventDefault()
          focusAs(last, true)
        } else if (!e.shiftKey && at === last) {
          e.preventDefault()
          focusAs(first, true)
        }
      }
    }
    document.addEventListener('keydown', onKey, true)
    return () => document.removeEventListener('keydown', onKey, true)
  }, [])

  const { source, update } = consent
  const pluginName = consent.name
  const pluginVersion = consent.version
  const pluginId = consent.id
  const replacedName = consent.replaces?.name ?? ''
  const replacedVersion = consent.replaces?.version ?? ''
  const kind = source.kind
  const fromVersion = update?.from_version ?? ''
  const review = consent.review === true
  const updating = update !== null
  // The same version over itself: a reinstall, not an update.
  const again = !review && consent.replaces?.version === consent.version
  // A review lists what changed, then what the plugin keeps: the full list
  // would say the new permissions twice.
  const reviewChanges = review && update !== null
  const without = (lines: PermissionLine[], added: PermissionLine[]): PermissionLine[] =>
    reviewChanges ? lines.filter((l) => !added.some((a) => a.name === l.name)) : lines
  const keptPermissions = without(consent.permissions, update?.added ?? [])
  const keptOptional = without(consent.optional, update?.new_optional ?? [])
  const keptSections = (
    <>
      {(!reviewChanges || keptPermissions.length > 0) && (
        <Section heading={reviewChanges ? t`It keeps` : t`It can`}>
          {keptPermissions.length > 0 ? (
            <Lines lines={keptPermissions} />
          ) : (
            <div style={{ color: 'var(--text-faint, #888)' }}>
              {t`It asks for no permissions.`}
            </div>
          )}
        </Section>
      )}
      {keptOptional.length > 0 && (
        <Section heading={t`May ask for later`}>
          <Lines lines={keptOptional} />
        </Section>
      )}
    </>
  )
  // The window warning is listed with what is new when the installed version
  // had no window. A folder review says it then and at no other time.
  const windowLine = longWindowWarning(useWindowWarning())
  const sheetWarnings = (codes: readonly string[]): string[] =>
    codes.flatMap((w) => (w !== WINDOW_CAN_SEND ? [w] : windowLine === null ? [] : [windowLine]))
  const newWindow = update?.windows_newly === true
  const others = consent.warnings.filter((w) => w !== WINDOW_CAN_SEND)
  const newWarnings = newWindow ? sheetWarnings(consent.warnings.filter((w) => w === WINDOW_CAN_SEND)) : []
  const removed = update?.removed ?? []
  const removedOptional = update?.removed_optional ?? []
  // A folder copied in on the web is a file the store marks as a folder.
  const copied = source.kind === 'file' && source.origin === 'folder'
  const sourceText: ReactNode = copied ? (
    t`Copied from a folder`
  ) : source.kind === 'file' ? (
    t`From file`
  ) : source.kind === 'dir' ? (
    t`Developer folder`
  ) : source.kind === 'index' ? (
    listedLine(consent.listed ?? source.url)
  ) : (
    t`From ${kind}`
  )
  const granting = grant !== undefined
  const title = granting
    ? t`Allow more for this plugin?`
    : review
    ? t`Allow this plugin's changes?`
    : again
      ? t`Install ${pluginName} again?`
      : updating
        ? t`Update ${pluginName}?`
        : t`Install ${pluginName}?`
  const accept = review || granting ? t`Allow` : updating && !again ? t`Update` : t`Install`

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
        ref={sheet}
        data-plugin-sheet=""
        role="dialog"
        aria-modal="true"
        aria-labelledby="plugin-consent-title"
        style={{
          width: 'min(460px, calc(100vw - 32px))',
          maxHeight: 'min(560px, calc(100vh - 32px))',
          display: 'flex',
          flexDirection: 'column',
          background: 'var(--surface-window, #1a1a1a)',
          color: 'var(--text-secondary, #ddd)',
          border: '1px solid var(--border-hairline, #333)',
          borderRadius: '10px',
          boxShadow: 'var(--shadow-palette, 0 8px 32px rgba(0,0,0,0.6))',
          fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
          fontSize: '13px',
          userSelect: 'text',
        }}
      >
        <div style={{ padding: '16px 18px 4px', overflowY: 'auto', minHeight: 0, flex: 1 }}>
          <h2 id="plugin-consent-title" style={{ margin: 0, fontSize: '15px', color: 'var(--text-primary, #eee)' }}>
            {title}
          </h2>
          <div style={{ color: 'var(--text-faint, #888)', marginTop: '2px', overflowWrap: 'anywhere' }}>
            {review ? t`${pluginName}, version ${pluginVersion}` : t`Version ${pluginVersion}`}
          </div>
          {/* Hew's own line, small: the id tells apart a plugin that calls itself by another's name. */}
          <div data-consent="id" style={{ fontSize: '12px', color: 'var(--text-faint, #888)', marginTop: '2px', overflowWrap: 'anywhere' }}>
            {t`ID: ${pluginId}`}
          </div>
          {granting && (
            <>
              <div data-consent="grant-plugin" style={{ marginTop: '8px' }}>
                <PathText label={t`Plugin`} value={consent.name} max={MAX_NAME_CHARS} />
              </div>
              <Section heading={t`It would also be able to`}>
                {grant.added.length > 0 ? (
                  <Lines lines={grant.added} highlight />
                ) : (
                  <div style={{ color: 'var(--text-faint, #888)' }}>
                    {t`Nothing new.`}
                  </div>
                )}
              </Section>
              <WarningBox lines={sheetWarnings(grant.warnings)} />
            </>
          )}
          {!granting && (<>
          <div style={{ marginTop: '10px' }}>
            <div data-consent="source" style={{ overflowWrap: 'anywhere' }}>
              {sourceText}
            </div>
            {source.kind === 'index' && checks && (
              <div data-consent="start-check" style={{ color: 'var(--text-faint, #888)', fontSize: '12px' }}>
                {t`Hew checks the plugin list when it starts. You can turn that off in Settings > Library.`}
              </div>
            )}
            {copied && source.name !== '' && <PathText label={t`Folder name`} value={source.name} />}
            {source.kind === 'file' && !copied && source.name !== '' && (
              <div style={{ color: 'var(--text-faint, #888)', fontSize: '12px' }}>{cleanText(source.name, 128)}</div>
            )}
            {source.kind === 'dir' && <PathText label={t`Folder`} value={source.path} max={512} />}
            {source.kind === 'dir' && (
              <div style={{ color: 'var(--text-faint, #888)', fontSize: '12px' }}>
                {consentLine('folder_can_change')}
              </div>
            )}
            {consent.unsigned && (
              <div data-consent="unsigned" style={{ marginTop: '4px', color: 'var(--text-primary, #eee)' }}>
                {consentLine('unsigned')}
              </div>
            )}
            {review && (
              <div data-consent="review" style={{ marginTop: '4px', color: 'var(--text-primary, #eee)', whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>
                {/* Its values (a command, another plugin's name) are on lines of their own. */}
                {consentLine(consent.review_line?.code ?? 'review_permissions', consent.review_line?.args)}
              </div>
            )}
            {review && consent.replaces !== null && consent.replaces.name !== consent.name && (
              <div data-consent="was-named" style={{ marginTop: '4px' }}>
                <PathText label={t`It was named`} value={consent.replaces.name} max={MAX_NAME_CHARS} />
              </div>
            )}
            {!review && consent.replaces !== null && (
              <div data-consent="replaces" style={{ marginTop: '4px', color: 'var(--text-primary, #eee)' }}>
                {again
                  ? t`Replaces the installed ${replacedName} v${replacedVersion} with this copy.`
                  : t`Replaces ${replacedName} v${replacedVersion}. Hew cannot check it is the same author.`}
              </div>
            )}
          </div>

          <WarningBox lines={newWindow || review ? sheetWarnings(others) : sheetWarnings(consent.warnings)} />

          {!reviewChanges && keptSections}

          {consent.on_startup && (
            <div style={{ marginTop: '10px' }}>
              <strong style={{ color: 'var(--text-primary, #eee)' }}>
                {t`Starts with Hew`}
              </strong>
              <span>
                {' '}
                {t`It asks to run whenever Hew starts.`}
              </span>
            </div>
          )}

          {consent.shows_windows === true && (
            <div data-consent="windows" style={{ marginTop: '10px' }}>
              {consentLine('shows_windows')}
            </div>
          )}

          {update !== null && (
            <Section heading={review ? t`Now asks for` : t`New since ${fromVersion}`}>
              {update.added.length === 0 && update.new_optional.length === 0 && !update.startup_newly && newWarnings.length === 0 ? (
                <div style={{ color: 'var(--text-faint, #888)' }}>
                  {t`It asks for nothing new.`}
                </div>
              ) : (
                <>
                  {update.added.length > 0 && <Lines lines={update.added} highlight />}
                  {update.new_optional.length > 0 && (
                    <>
                      <div style={{ marginTop: '4px', color: 'var(--text-faint, #888)' }}>
                        {t`May now ask for later:`}
                      </div>
                      <Lines lines={update.new_optional} highlight />
                    </>
                  )}
                  {update.startup_newly && (
                    <div>
                      {t`It now asks to start whenever Hew starts.`}
                    </div>
                  )}
                  <WarningBox lines={newWarnings} />
                </>
              )}
            </Section>
          )}

          {(removed.length > 0 || removedOptional.length > 0) && (
            <Section heading={t`No longer asks for`}>
              <div data-consent="removed">
                {removed.length > 0 && <Lines lines={removed} />}
                {removedOptional.length > 0 && (
                  <>
                    <div style={{ marginTop: '4px', color: 'var(--text-faint, #888)' }}>
                      {t`No longer may ask for later:`}
                    </div>
                    <Lines lines={removedOptional} />
                  </>
                )}
              </div>
            </Section>
          )}

          {reviewChanges && keptSections}

          {consent.activation_reason !== null && (
            <section
              aria-labelledby="plugin-consent-says"
              data-consent="plugin-says"
              style={{
                marginTop: '14px',
                padding: '8px 10px',
                borderInlineStart: '3px solid var(--border-strong, #444)',
                background: 'var(--surface-input, #2a2a2a)',
                // Rounded on the side away from the inline-start rule.
                borderStartEndRadius: '6px',
                borderEndEndRadius: '6px',
              }}
            >
              <h3 id="plugin-consent-says" style={{ margin: '0 0 4px', fontSize: '12px', color: 'var(--text-faint, #888)' }}>
                {t`The plugin says`}
              </h3>
              {/* Plain text. Never markup. */}
              <div style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{consent.activation_reason}</div>
            </section>
          )}
          </>)}
        </div>

        <div style={{ padding: '10px 18px 14px', flexShrink: 0 }}>
          {problem !== null && (
            <div role="alert" style={{ marginBottom: '8px', color: 'var(--danger-base, #e0574f)' }}>
              {problem}
            </div>
          )}
          <div style={{ display: 'flex', justifyContent: 'flex-end', gap: '8px' }}>
            <button ref={cancel} type="button" onClick={onCancel} disabled={busy} style={buttonStyle(busy)}>
              {t`Cancel`}
            </button>
            <button type="button" onClick={onInstall} disabled={busy || lost} style={buttonStyle(busy || lost, true)}>
              {accept}
            </button>
          </div>
        </div>
      </div>
    </div>,
    document.body,
  )
}
