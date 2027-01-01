/**
 * Settings > Plugins on the full page (Windows, Linux and web): the page's own
 * cards, switches and bars. Each plugin's on/off switch acts in place; install,
 * update, review, go back and remove stay in the Library, which `onManage`
 * opens. Reached through the `PluginsSettingsPage` loader root.
 *
 * The `data-plugins-settings` attribute is the marker the production artifact
 * check looks for.
 */

import { useId, useMemo } from 'react'
import { plural, t } from '@lingui/core/macro'
import { Button, Card, MessageBar, SectionHeading, Switch } from '../settings/page/primitives'
import { useStoredUpdateCount } from '../settings/pluginUpdateMark'
import { cardState, unreadableLine } from './cardParts'
import { TurnOnSheet } from './confirmSheets'
import { pluginInstaller } from './installer'
import { defaultLangEnv } from './langEnv'
import { usePluginRows } from './pluginRows'
import { displayName } from './pluginText'
import { sourceShort } from './sideItems'
import type { Listed, PluginInstaller } from './types'
import { useDeveloperMode } from './useDeveloperMode'

type Rows = ReturnType<typeof usePluginRows>
type InstalledListed = Extract<Listed, { kind: 'installed' }>

/** One installed plugin: its picture or the plugin icon, its name and version,
 *  and the switch. A blocked plugin that is off says what it needs. */
function InstalledPluginCard({ rows, row }: { rows: Rows; row: InstalledListed }) {
  const titleId = useId()
  const { installed, manifest } = row
  const id = installed.id
  const picture = rows.icons[id]
  const state = cardState(rows.list.view, row)
  const on = installed.enabled
  // The same rule as the Library's switch: off, and blocked or missing what it needs.
  const block = on ? null : (row.enable_block ?? null)
  const needed = block?.names.map(rows.nameOf).join(', ') ?? ''
  const wrongVersion = block?.wrong_version.map(rows.nameOf).join(', ') ?? ''
  const disabled = rows.working || (!on && (state.blocked || block !== null))
  return (
    <Card
      icon={picture === undefined ? 'plugin' : undefined}
      media={picture === undefined ? undefined : <img src={picture} alt="" width={20} height={20} />}
      title={displayName(manifest, rows.langs[id])}
      titleId={titleId}
      description={`${installed.version} · ${sourceShort(installed.source)}`}
      control={
        <Switch
          labelledBy={titleId}
          checked={on}
          disabled={disabled}
          onChange={(next) => void rows.askToggle(row, next)}
        />
      }
    >
      {block !== null && block.names.length > 0 && <span className="hws-desc">{t`Needs ${needed}`}</span>}
      {block !== null && block.wrong_version.length > 0 && <span className="hws-desc">{t`Needs a different version of ${wrongVersion}`}</span>}
    </Card>
  )
}

/** Developer mode, on the desktop only: the shell's own switch. */
function DeveloperModeCard({ inst, report }: { inst: PluginInstaller; report: (text: string | null) => void }) {
  const titleId = useId()
  const { devMode, switchDevMode } = useDeveloperMode(inst, report)
  return (
    <Card
      icon="code"
      title={t`Developer mode`}
      titleId={titleId}
      description={t`Run a plugin you are writing straight from its folder. Turn this on only if you write plugins.`}
      control={
        <Switch
          labelledBy={titleId}
          checked={devMode === true}
          disabled={devMode === null}
          data-settings-part="developer-mode"
          onChange={(next) => void switchDevMode(next)}
        />
      }
    />
  )
}

export function PluginsSettingsPage({ installer, onManage }: { installer?: PluginInstaller; onManage: () => void }) {
  const inst = useMemo(() => installer ?? pluginInstaller(), [installer])
  const langEnv = useMemo(() => defaultLangEnv(), [])
  const rows = usePluginRows(inst, langEnv)
  const updates = useStoredUpdateCount()
  const turning = rows.turningOn
  const items = rows.items
  const count = items?.length ?? 0
  // The list could not be read: the error bar says why, and the card makes no
  // claim about what is installed.
  const unread = items !== null && !rows.listRead
  const intro = t`Plugins are add-ons made by other people. A plugin that is turned on runs in a sandbox, and can do only what you allowed when you installed it.`

  return (
    <div data-plugins-settings="" data-settings-loading={items === null ? '' : undefined}>
      <Card
        icon="plugin"
        title={
          unread
            ? intro
            : items === null
            ? t`Loading…`
            : count === 0
              ? t`No plugins are installed.`
              : plural(count, { one: '# plugin installed', other: '# plugins installed' })
        }
        description={unread ? undefined : intro}
        control={
          <Button data-settings-part="manage" onClick={onManage}>
            {t`Manage plugins…`}
          </Button>
        }
      />

      {updates > 0 && (
        <MessageBar tone="ok">
          {plural(updates, {
            one: '# plugin has an update. Choose Manage plugins… to install it.',
            other: '# plugins have updates. Choose Manage plugins… to install them.',
          })}
        </MessageBar>
      )}
      {rows.error !== null && <MessageBar tone="error">{rows.error}</MessageBar>}
      {rows.notice !== null && <MessageBar tone="ok">{rows.notice}</MessageBar>}

      {count > 0 && (
        <>
          <SectionHeading>{t`Installed plugins`}</SectionHeading>
          {(items ?? []).map((l) =>
            l.kind === 'installed' ? (
              <InstalledPluginCard key={l.installed.id} rows={rows} row={l} />
            ) : (
              <Card key={l.id} icon="plugin" title={l.id} description={unreadableLine(l.reason)} />
            ),
          )}
        </>
      )}

      {inst.tier === 'desktop' && inst.devMode !== undefined && (
        <>
          <SectionHeading>{t`For plugin authors`}</SectionHeading>
          <DeveloperModeCard inst={inst} report={rows.setError} />
        </>
      )}

      {turning !== null && (
        <TurnOnSheet
          id={turning.id}
          name={turning.name}
          lines={turning.lines}
          showsWindows={turning.showsWindows}
          onCancel={() => rows.setTurningOn(null)}
          onAccept={() => {
            rows.setTurningOn(null)
            void rows.toggle(turning.id, true, turning.shown)
          }}
        />
      )}
    </div>
  )
}
