/**
 * AboutWindow: the macOS About window (`index.html#about`, opened by the
 * shell from the app menu; docs/design/settings-mac-glowup.md M27 to M33).
 * The icon, the name, the version and five link buttons, in the Mac
 * Settings skin so the buttons match that window. No Escape handler: Cmd+W
 * closes it through the shell.
 *
 * Report Bug and Sent Reports are not opened here. The shell hands them to
 * the document window (`open_in_document`), which runs them. The badge
 * after Sent Reports is the count the Mac Help menu shows.
 */

import { useEffect, useState } from 'react'
import type { CSSProperties } from 'react'
import { useLingui } from '@lingui/react/macro'
import appIcon from '../../../brand/hew-appicon-terracotta.svg?no-inline'
import { openExternal, RELEASE_NOTES_URL, USER_GUIDE_URL, WEBSITE_URL } from '../appLinks'
import { appVersionString } from '../buildInfo'
import { Button, SettingsSkinContext } from '../settings/page/primitives'
import '../settings/page/sections'
import '../settings/page/page.css'

const PAGE: CSSProperties = {
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  height: '100vh',
  boxSizing: 'border-box',
  padding: '28px 24px 20px',
  overflow: 'hidden',
  background: 'var(--surface-window, #1e1e1e)',
  color: 'var(--text-primary, #eee)',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  fontSize: '13px',
  textAlign: 'center',
}

const LINKS: CSSProperties = {
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'stretch',
  gap: '2px',
  width: '100%',
  marginTop: 'auto',
}

const LINK: CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  minHeight: '28px',
}

const BADGE: CSSProperties = {
  marginInlineStart: '6px',
  minWidth: '18px',
  padding: '0 6px',
  borderRadius: '9px',
  background: 'var(--accent-base, #3a5e9e)',
  color: 'var(--accent-text-strong, #fff)',
  fontSize: '11px',
  lineHeight: '16px',
  textAlign: 'center',
}

type DocumentAction = 'report-bug' | 'sent-reports'

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<T>(command, args)
}

export function AboutWindow() {
  const { t } = useLingui()
  const version = appVersionString()
  const [unread, setUnread] = useState(0)

  // The count when the window opens, and again on each follow change, so the
  // badge agrees with the Mac Help menu beside it (M30).
  useEffect(() => {
    let alive = true
    let unlisten: (() => void) | undefined
    const read = () => {
      call<number>('follow_unread_count')
        .then((n) => {
          if (alive) setUnread(n)
        })
        .catch(() => {})
    }
    read()
    void import('@tauri-apps/api/event')
      .then(({ listen }) => listen('follow-changed', read))
      .then((stop) => {
        if (alive) unlisten = stop
        else stop()
      })
      .catch(() => {})
    return () => {
      alive = false
      unlisten?.()
    }
  }, [])

  // The shell runs these in the document window. The About window stays
  // open; a false answer (no document window) leaves it as it is.
  const toDocument = (action: DocumentAction) => () => {
    void call<boolean>('open_in_document', { action }).catch(() => {})
  }

  const n = unread
  const sentReportsName = n > 0 ? t`Sent Reports (${n} new)…` : t`Sent Reports`

  return (
    <SettingsSkinContext value="mac">
      <div className="hws" data-settings-skin="mac" style={PAGE} data-testid="about-window">
        <img src={appIcon} alt="" width={96} height={96} style={{ flex: 'none' }} />
        <div style={{ marginTop: '12px', fontSize: '20px', fontWeight: 600, lineHeight: '26px' }}>{t`Hew`}</div>
        <div style={{ marginTop: '2px', color: 'var(--hws-text2, var(--text-secondary, #bbb))' }}>
          {t`Version ${version}`}
        </div>
        <div style={LINKS}>
          <Button variant="link" data-about-link="help" style={LINK} onClick={() => openExternal(USER_GUIDE_URL)}>
            {t`Hew Help`}
          </Button>
          <Button variant="link" data-about-link="release-notes" style={LINK} onClick={() => openExternal(RELEASE_NOTES_URL)}>
            {t`Release notes`}
          </Button>
          <Button variant="link" data-about-link="website" style={LINK} onClick={() => openExternal(WEBSITE_URL)}>
            {t`Website`}
          </Button>
          <Button variant="link" data-about-link="report-bug" style={LINK} onClick={toDocument('report-bug')}>
            {t`Report Bug`}
          </Button>
          <Button
            variant="link"
            data-about-link="sent-reports"
            style={LINK}
            aria-label={n > 0 ? sentReportsName : undefined}
            onClick={toDocument('sent-reports')}
          >
            {t`Sent Reports`}
            {n > 0 && (
              <span data-about-badge aria-hidden="true" style={BADGE}>
                {n}
              </span>
            )}
          </Button>
        </div>
      </div>
    </SettingsSkinContext>
  )
}
