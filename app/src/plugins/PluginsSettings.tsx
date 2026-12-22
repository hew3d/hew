/**
 * Settings > Plugins: what is installed, the way to the Library (where plugins
 * are managed), the check of the Hew plugin list, and on the desktop the
 * Developer mode switch. Reached through the `PluginsSettings` loader root,
 * only while the Plugins preview switch is on (`paneAllowed`).
 *
 * The counts come from one `list()` call, read again when the installer says
 * the store changed: no icons, no catalogs and no list fetch.
 *
 * Developer mode is the shell's own state, which it asks natively before
 * turning on; the copy here is for display.
 *
 * The `data-plugins-settings` attribute is the marker the production artifact
 * check looks for.
 */

import { useEffect, useMemo, useState } from 'react'
import { plural, t } from '@lingui/core/macro'
import { useLingui } from '@lingui/react/macro'
import { CHECK_SOURCES_HELP, CHECK_SOURCES_LABEL, setCheckSources, useCheckSources } from '../settings/checkSources'
import { useStoredUpdateCount } from '../settings/pluginUpdateMark'
import { noteStyle } from './confirmSheets'
import { pluginInstaller } from './installer'
import { errorText, logRefusal, toPluginError } from './pluginError'
import { useDevMode } from './pluginPaneState'
import { DECLINED, QUIET } from './pluginRows'
import { buttonStyle } from './styles'
import type { Listed, PluginInstaller } from './types'


/** "N turned on · N updates": the counts, in one sentence. */
function turnedOnText(on: number, updates: number): string {
  const updateCount = plural(updates, { one: '# update', other: '# updates' })
  return t`${on} turned on · ${updateCount}`
}

export function PluginsSettings({ installer, onManage, checkSwitch = true }: {
  installer?: PluginInstaller
  /** False where the page around this section already has the switch for
   *  checking sources. */
  checkSwitch?: boolean
  /** Where Settings is drawn inside a document window: closes it and opens the
   *  Library on Plugins. Absent in the Settings window, which stays open and
   *  asks the shell for the Library window. */
  onManage?: () => void
}) {
  const inst = useMemo(() => installer ?? pluginInstaller(), [installer])
  const [items, setItems] = useState<Listed[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const updates = useStoredUpdateCount()
  const checks = useCheckSources()
  const { i18n } = useLingui()
  const { devMode, setDevMode, readDevMode } = useDevMode(inst)

  useEffect(() => {
    // Only the answer to the latest request is applied.
    let latest = 0
    let gone = false
    const read = async (): Promise<void> => {
      const mine = ++latest
      try {
        const listed = await inst.list()
        if (!gone && mine === latest) setItems(listed)
      } catch (e) {
        if (gone || mine !== latest) return
        logRefusal(e)
        setError(errorText(e))
      }
    }
    void read()
    const stop = inst.onChanged(() => void read())
    return () => {
      gone = true
      stop()
    }
  }, [inst])

  const manage = (): void => {
    if (onManage !== undefined) {
      onManage()
      return
    }
    setError(null)
    void import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke('open_library_window', { side: 'plugins' }))
      .catch((e: unknown) => setError(errorText(e)))
  }

  const switchDevMode = async (on: boolean): Promise<void> => {
    if (inst.setDevMode === undefined) return
    setError(null)
    setNotice(null)
    try {
      setDevMode(await inst.setDevMode(on))
    } catch (e) {
      // A "no" in the shell's own confirmation is an answer, not a failure.
      logRefusal(e)
      const refusal = toPluginError(e).refusal
      if (!QUIET.has(refusal) && !DECLINED.has(refusal)) setError(errorText(e))
    }
    await readDevMode()
  }

  const readable = (items ?? []).filter((l) => l.kind === 'installed')
  const on = readable.filter((l) => l.installed.enabled).length

  return (
    <div data-plugins-settings="" style={{ display: 'flex', flexDirection: 'column', gap: '12px', maxWidth: '44em' }}>
      <div style={noteStyle}>
        {t`Plugins are add-ons made by other people. A plugin that is turned on runs in a sandbox, and can do only what you allowed when you installed it.`}
      </div>

      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '12px',
          padding: '12px',
          border: '1px solid var(--border-hairline, rgba(128, 128, 128, 0.25))',
          borderRadius: '6px',
        }}
      >
        <div style={{ flex: 1, minWidth: 0 }}>
          {items === null ? (
            error === null && (
              <div style={noteStyle}>
                {t`Loading…`}
              </div>
            )
          ) : items.length === 0 ? (
            <div style={noteStyle}>
              {t`No plugins are installed.`}
            </div>
          ) : (
            <>
              <div style={{ color: 'var(--text-primary, #eee)' }}>
                {plural(items.length, { one: '# plugin installed', other: '# plugins installed' })}
              </div>
              <div style={noteStyle}>{turnedOnText(on, updates)}</div>
            </>
          )}
        </div>
        <button type="button" style={buttonStyle()} onClick={manage}>
          {t`Manage plugins…`}
        </button>
      </div>

      {error !== null && (
        <div role="alert" style={{ color: 'var(--danger-base, #e0574f)' }}>
          {error}
        </div>
      )}
      {notice !== null && <div role="status">{notice}</div>}

      {checkSwitch && (
        <>
          <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
            <input type="checkbox" role="switch" aria-label={i18n._(CHECK_SOURCES_LABEL)} checked={checks} onChange={(e) => setCheckSources(e.target.checked)} />
            <span>{i18n._(CHECK_SOURCES_LABEL)}</span>
          </label>
          <div style={noteStyle}>{i18n._(CHECK_SOURCES_HELP)}</div>
        </>
      )}

      {inst.tier === 'desktop' && inst.devMode !== undefined && (
        <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
          <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
            <input
              type="checkbox"
              role="switch"
              aria-label={t`Developer mode`}
              checked={devMode === true}
              disabled={devMode === null}
              onChange={(e) => void switchDevMode(e.target.checked)}
            />
            <span>
              {t`Developer mode`}
            </span>
          </label>
          <div style={noteStyle}>
            {t`Run a plugin you are writing straight from its folder. Turn this on only if you write plugins.`}
          </div>
        </div>
      )}
    </div>
  )
}
