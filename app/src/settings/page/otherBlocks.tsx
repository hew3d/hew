/**
 * The blocks of General, Units, Plugins, Advanced and About: the version and
 * update check, how lengths read, the plugins section, the diagnostic log and
 * About.
 */

import { Suspense } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import appIcon from '../../../../brand/hew-appicon-terracotta.svg?no-inline'
import { openExternal, RELEASE_NOTES_URL, WEBSITE_URL } from '../../appLinks'
import { appVersionString } from '../../buildInfo'
import { isTauri } from '../../io/fileHost'
import { downloadDiagnosticLog } from '../../log/diagnosticLog'
import { PluginsSettingsPage } from '../../plugins/loaderRoots'
import { resolveText } from '../settingsList'
import { SettingText } from '../SettingText'
import { formatLengthIn } from '../units'
import { useLengthDisplay } from '../useLengthDisplay'
import type { BlockProps } from './blocks'
import { Button, Card } from './primitives'

export function UpdateCheckBlock({ block, id }: BlockProps) {
  const { t } = useLingui()
  return (
    <Card
      id={id}
      icon="update"
      title={<SettingText text={block.label} />}
      description={appVersionString()}
      control={
        // The shell answers with its own dialog or the update window.
        <Button
          data-settings-part="check"
          onClick={() => {
            void import('@tauri-apps/api/core')
              .then(({ invoke }) => invoke('check_for_updates'))
              .catch(() => {})
          }}
        >
          {t`Check for updates`}
        </Button>
      }
    />
  )
}

export function UnitsPreviewBlock({ block, id }: BlockProps) {
  const { t } = useLingui()
  const { format, precision } = useLengthDisplay()
  // Lengths in meters that round differently from one precision to the next.
  const samples = [
    { name: t`Shelf width`, meters: 0.61 },
    { name: t`Door height`, meters: 2.03835 },
    { name: t`Plywood thickness`, meters: 0.018256 },
  ]
  return (
    <div className="hws-card hws-preview" id={id}>
      <h3>
        <SettingText text={block.label} />
      </h3>
      <div className="hws-samples">
        {samples.map((s) => (
          <div className="hws-samplebox" key={s.meters}>
            <small>{s.name}</small>
            <output data-settings-sample="">{formatLengthIn(s.meters, format, precision)}</output>
          </div>
        ))}
      </div>
    </div>
  )
}

export function PluginsBlock({ id, onClose, actions }: BlockProps) {
  if (PluginsSettingsPage === null) return null
  return (
    <div id={id}>
      {/* The marker holds the Mac window's height until the page is in
          (useWindowFit); it draws nothing. */}
      <Suspense fallback={<span data-settings-loading="" hidden />}>
        <PluginsSettingsPage
          onManage={() => {
            onClose()
            actions.managePlugins()
          }}
        />
      </Suspense>
    </div>
  )
}

export function DiagnosticLogBlock({ block, id }: BlockProps) {
  const { t } = useLingui()
  return (
    <Card
      id={id}
      icon="file"
      title={<SettingText text={block.label} />}
      description={
        isTauri ? (
          <Trans>
            Written to the app log directory as <code>diagnostic.log</code>.
          </Trans>
        ) : undefined
      }
      control={isTauri ? undefined : <Button data-settings-part="download" onClick={() => downloadDiagnosticLog()}>{t`Download Diagnostic Log…`}</Button>}
    />
  )
}

export function AboutBlock({ block, id, onClose, actions }: BlockProps) {
  const { t } = useLingui()
  const version = appVersionString()
  const leaving = (open: () => void) => () => {
    onClose()
    open()
  }
  const act: Record<string, () => void> = {
    help: () => actions.openHelp(),
    'release-notes': () => openExternal(RELEASE_NOTES_URL),
    website: () => openExternal(WEBSITE_URL),
    'report-bug': leaving(() => actions.reportBug()),
    'sent-reports': leaving(() => actions.sentReports()),
  }
  return (
    <div className="hws-card" id={id}>
      <div className="hws-row hws-inline">
        <img className="hws-appicon" src={appIcon} alt="" />
        <span className="hws-rowtext">
          <span className="hws-title">{t`Hew`}</span>
          <span className="hws-desc">{t`Version ${version}`}</span>
        </span>
      </div>
      <div className="hws-links">
        {block.parts().map((part) => (
          <Button key={part.id} variant="link" data-settings-about={part.id} data-settings-part={part.id} onClick={act[part.id]}>
            {resolveText(part.label)}
          </Button>
        ))}
      </div>
    </div>
  )
}
