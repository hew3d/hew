/**
 * A folder plugin's state with its buttons, and what its window pages point
 * at outside the package. Everything a plugin wrote is shown as data.
 */

import { t } from '@lingui/core/macro'
import { folderState } from './folderState'
import { noteStyle } from './confirmSheets'
import { PathText } from './pathText'
import type { usePluginRows } from './pluginRows'
import { buttonStyle } from './styles'
import type { Listed } from './types'

type Rows = ReturnType<typeof usePluginRows>

/** The most references one plugin lists. */
const MAX_REFERENCES_SHOWN = 8

export function FolderState({
  rows,
  row,
  devMode,
  problem,
  onReview,
}: {
  rows: Rows
  row: Extract<Listed, { kind: 'installed' }>
  devMode: boolean | null
  problem: string | undefined
  onReview: (id: string) => Promise<void>
}) {
  const state = folderState(row, devMode, problem, rows.nameOf)
  if (state === null) return null
  return (
    <div data-plugin-folder-state="" style={{ marginTop: '4px' }}>
      {state.lines.map((line) => (
        <div key={line} style={{ color: 'var(--text-primary, #eee)' }}>
          {line}
        </div>
      ))}
      {state.data !== undefined && <PathText label={state.data.label} value={state.data.value} />}
      {state.review && (
        <div style={{ display: 'flex', gap: '8px', marginTop: '6px' }}>
          <button type="button" disabled={rows.busy} style={buttonStyle(rows.busy, true)} onClick={() => void onReview(row.installed.id)}>
            {t`Review`}
          </button>
          {row.installed.enabled && (
            <button type="button" style={buttonStyle()} onClick={() => void rows.toggle(row.installed.id, false)}>
              {t`Turn Off`}
            </button>
          )}
        </div>
      )}
    </div>
  )
}

export function PageProblems({ references }: { references: string[] | undefined }) {
  if (references === undefined) return null
  const more = references.length - MAX_REFERENCES_SHOWN
  return (
    <div data-plugin-page-problems="" style={{ marginTop: '4px' }}>
      <div style={{ color: 'var(--text-primary, #eee)' }}>
        {t`A window's page points outside the plugin's package. Windows load nothing from there.`}
      </div>
      {references.slice(0, MAX_REFERENCES_SHOWN).map((reference) => (
        <PathText key={reference} label={t`Address`} value={reference} />
      ))}
      {references.length > MAX_REFERENCES_SHOWN && (
        <div style={noteStyle}>
          {t`And ${more} more.`}
        </div>
      )}
    </div>
  )
}
