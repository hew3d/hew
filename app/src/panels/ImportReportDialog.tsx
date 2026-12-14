/**
 * ImportReportDialog — modal shown after a successful model import
 * (COLLADA, SketchUp, or glTF).
 *
 * Displays the kernel ImportReport fields:
 *   - objects created, and how many of them are solid. Not being solid is
 *     normal for a SketchUp model, so the text is neutral. OK is always the
 *     primary button; when anything isn't solid a secondary Make Solid…
 *     button opens the Make Solid wizard on this import.
 *   - a notice when Hew did not take in the whole .skp (`incomplete`), which
 *     for an opened file also says Hew will not save over it (in Shop Mode,
 *     that Save a copy keeps the document)
 *   - how many faces weren't flat and were split into flat pieces along
 *     their own corners (`faces_split`), if any
 *   - skipped meshes: the name and why, in plain words by the report's
 *     `code` (the kernel's sentence on hover), else the kernel's sentence
 *   - missing texture URIs, if any
 *   - warnings, if any: parser recovery notes from damaged SketchUp files
 *     and non-manifold split notices from any importer (COLLADA, glTF,
 *     SketchUp)
 *
 * Dismissed by clicking OK or pressing Escape (Make Solid… also
 * closes it).
 */

import { useEffect, useCallback } from 'react'
import { plural } from '@lingui/core/macro'
import { Trans, useLingui } from '@lingui/react/macro'
import type { ImportReport } from '../io/fileHost'
import { REPORT, ACTION, importSummary } from '../health/healthCopy'
import { isComposingKey } from '../input/keyboard'

interface ImportReportDialogProps {
  report: ImportReport
  /** The file was opened as the document's own (a .skp), not imported. */
  opened?: boolean
  /** Shown by the Shop host: the incomplete-file notice then points to
   *  Save a copy, which is what Shop Mode's Save is called. */
  shop?: boolean
  onClose: () => void
  /** Close the dialog and open the Make Solid wizard on this import's
   *  objects. The Make Solid… button shows only when this is given and
   *  something isn't solid. */
  onMakeSolid?: () => void
}

const OVERLAY_STYLE: React.CSSProperties = {
  position: 'fixed',
  inset: 0,
  background: 'var(--backdrop-dim)',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  zIndex: 2000,
}

const DIALOG_STYLE: React.CSSProperties = {
  background: 'var(--surface-window)',
  border: '1px solid var(--border-strong)',
  borderRadius: '6px',
  boxShadow: 'var(--shadow-window)',
  padding: '20px 24px',
  minWidth: '340px',
  maxWidth: '520px',
  fontFamily: 'var(--font-family-ui)',
  color: 'var(--text-secondary)',
}

const HEADING_STYLE: React.CSSProperties = {
  fontSize: '15px',
  fontWeight: 600,
  color: 'var(--text-primary)',
  marginBottom: '16px',
}

const SECTION_STYLE: React.CSSProperties = {
  marginBottom: '12px',
}

const SECTION_LABEL_STYLE: React.CSSProperties = {
  fontSize: '11px',
  textTransform: 'uppercase',
  letterSpacing: '0.06em',
  color: 'var(--text-faint)',
  marginBottom: '6px',
}

const LIST_STYLE: React.CSSProperties = {
  margin: 0,
  paddingInlineStart: '16px',
  fontSize: '12px',
  color: 'var(--text-secondary)',
  lineHeight: '1.6',
  maxHeight: '120px',
  overflowY: 'auto',
}

const BUTTON_ROW_STYLE: React.CSSProperties = {
  display: 'flex',
  justifyContent: 'flex-end',
  gap: '8px',
  marginTop: '16px',
}

const PRIMARY_BUTTON_STYLE: React.CSSProperties = {
  padding: '6px 20px',
  background: 'var(--accent-base)',
  color: '#fff',
  border: 'none',
  borderRadius: '4px',
  fontSize: '13px',
  fontFamily: 'var(--font-family-ui)',
  cursor: 'pointer',
}

const SECONDARY_BUTTON_STYLE: React.CSSProperties = {
  ...PRIMARY_BUTTON_STYLE,
  background: 'transparent',
  color: 'var(--text-secondary)',
  border: '1px solid var(--border-strong)',
}

export function ImportReportDialog({ report, opened = false, shop = false, onClose, onMakeSolid }: ImportReportDialogProps) {
  const { t } = useLingui()
  const handleKeyDown = useCallback(
    (e: KeyboardEvent) => {
      if (isComposingKey(e)) return
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onClose()
      }
    },
    [onClose],
  )

  useEffect(() => {
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [handleKeyDown])

  const { objects_created, lines_added, health, skipped, textures_missing, warnings } = report
  const notSolid =
    health.flat_sheets + health.bent_sheets + health.cappable + health.holes + health.mixed + health.non_manifold
  const canMakeSolid = onMakeSolid !== undefined && objects_created > 0 && notSolid > 0

  return (
    <div style={OVERLAY_STYLE} onClick={onClose}>
      <div
        style={DIALOG_STYLE}
        onClick={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={opened ? t`Open report` : t`Import report`}
      >
        <div style={HEADING_STYLE}>{opened ? t`Open Complete` : t`Import Complete`}</div>

        {/* Summary row */}
        <div style={{ ...SECTION_STYLE, fontSize: '13px', color: 'var(--text-primary)' }}>
          {objects_created === 0 ? (
            <span style={{ color: 'var(--text-muted)' }}>
              {lines_added > 0
                ? plural(lines_added, {
                    one: `No objects were created. ${lines_added} line of drawing came in.`,
                    other: `No objects were created. ${lines_added} lines of drawing came in.`,
                  })
                : t`No objects were created.`}
            </span>
          ) : (
            <div data-import-headline>
              {/* oxlint-disable-next-line lingui/no-unlocalized-strings -- enum argument selecting healthCopy's wording, not copy */}
              {importSummary(opened ? 'Opened' : 'Imported', objects_created, health.solids)}
              {lines_added > 0 &&
                ' ' +
                  plural(lines_added, {
                    one: `${lines_added} line of drawing came in too.`,
                    other: `${lines_added} lines of drawing came in too.`,
                  })}
            </div>
          )}
        </div>

        {/* A .skp Hew did not take in whole: said out loud, since what is
            missing can't be listed. */}
        {report.incomplete === true && (
          <div
            style={{ ...SECTION_STYLE, fontSize: '13px', color: 'var(--status-warning)' }}
            data-import-incomplete
          >
            <Trans>
              Hew couldn’t read all of this file, so parts of the model may be missing. If it was downloaded or
              copied, a fresh copy may open whole.
            </Trans>
            {opened && (
              <div style={{ marginTop: '6px' }}>
                {shop ? (
                  <Trans>Hew won’t save over the original file. Use Save a copy to keep this document.</Trans>
                ) : (
                  <Trans>Hew won’t save over the original file. Save will ask where to put this document.</Trans>
                )}
              </div>
            )}
          </div>
        )}

        {/* Faces Hew split to bring a mesh in: a change made on its own
            while reading, so it is said, never silent. */}
        {(report.faces_split ?? 0) > 0 && (
          <div style={{ ...SECTION_STYLE, fontSize: '13px', color: 'var(--text-secondary)' }} data-import-split>
            {REPORT.facesSplit(report.faces_split ?? 0)}
          </div>
        )}

        {/* Skipped meshes */}
        {skipped.length > 0 && (
          <div style={SECTION_STYLE}>
            <div style={SECTION_LABEL_STYLE}>{REPORT.leftOut(skipped.length)}</div>
            <ul style={LIST_STYLE}>
              {skipped.map((item, i) => {
                // Plain words by the kernel's code; the kernel's own
                // sentence stays on hover (and in the import log line).
                const plain = REPORT.skipReason(item.code)
                return (
                  <li key={i}>
                    <strong style={{ color: 'var(--text-primary)' }}>{item.name}</strong>
                    {' — '}
                    <span title={plain === null ? undefined : item.reason}>{plain ?? item.reason}</span>
                  </li>
                )
              })}
            </ul>
          </div>
        )}

        {/* Missing textures */}
        {textures_missing.length > 0 && (
          <div style={SECTION_STYLE}>
            <div style={SECTION_LABEL_STYLE}>{REPORT.missingTextures(textures_missing.length)}</div>
            <ul style={LIST_STYLE}>
              {textures_missing.map((uri, i) => (
                <li key={i} style={{ fontFamily: 'monospace', fontSize: '11px' }}>{uri}</li>
              ))}
            </ul>
          </div>
        )}

        {/* The importers' notes (a damaged section the reader skipped, a
            mesh that came in as separate pieces) are for the curious, so
            they start folded away; each line carries its own context. The kernel's
            own sentence for each left-out part is listed here too, so it
            does not depend on a hover. */}
        {(warnings.length > 0 || skipped.length > 0) && (
          <details style={SECTION_STYLE} data-import-details>
            <summary style={{ ...SECTION_LABEL_STYLE, cursor: 'pointer' }}>{REPORT.details(skipped.length + warnings.length)}</summary>
            <ul style={LIST_STYLE}>
              {skipped.map((item, i) => (
                <li key={`skipped-${i}`}>
                  <strong style={{ color: 'var(--text-primary)' }}>{item.name}</strong>
                  {' — '}
                  <span>{item.reason}</span>
                </li>
              ))}
              {warnings.map((warning, i) => (
                <li key={i}>{warning}</li>
              ))}
            </ul>
          </details>
        )}

        <div style={BUTTON_ROW_STYLE}>
          {canMakeSolid && (
            <button style={SECONDARY_BUTTON_STYLE} onClick={onMakeSolid}>
              {ACTION.makeSolid}
            </button>
          )}
          <button style={PRIMARY_BUTTON_STYLE} onClick={onClose} autoFocus>
            {ACTION.ok}
          </button>
        </div>
      </div>
    </div>
  )
}
