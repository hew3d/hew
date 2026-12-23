/**
 * Shop Mode's Plugins sheet (INDEX-PLAN I55), on the `shop/Sheet.tsx` frame:
 * the installed plugins, the listed plugins Shop runs, and "Install from
 * file". What it does with a plugin is Settings > Plugins' own
 * (`pluginRows.ts`, `cardParts.tsx`, `GetPlugins.tsx`).
 */

import { useEffect, useMemo, useRef, useState } from 'react'
import { t } from '@lingui/core/macro'
import type { ShopPluginManagerProps } from '../preview/pluginUiTypes'
import { Sheet } from '../shop/Sheet'
import type { SheetDetent } from '../shop/sheetDetents'
import { CardChanges, CardControls, cardState, cardStyle, ManifestPermissions, OfferLines, Refusal, UnreadableCard } from './cardParts'
import { noteStyle, TurnOnSheet } from './confirmSheets'
import { ConsentSheet } from './ConsentSheet'
import { GenericGlyph } from './GenericGlyph'
import { ListedRow, ListSection } from './GetPlugins'
import { pluginInstaller } from './installer'
import { defaultLangEnv } from './langEnv'
import { sourceLine } from './PluginDetail'
import { usePluginRows } from './pluginRows'
import { displayName } from './pluginText'
import { buttonStyle } from './styles'
import type { IndexPlugin, PluginInstaller } from './types'
import { InShop } from './windowWarningParts'

/** The listed plugins Shop offers: those it runs, and all they require, all
 *  the way down. */
function shopListed(plugins: IndexPlugin[]): IndexPlugin[] {
  const byId = new Map(plugins.map((p) => [p.id, p]))
  const wanted = new Set<string>()
  const queue = plugins.filter((p) => p.shop).map((p) => p.id)
  for (let id = queue.pop(); id !== undefined; id = queue.pop()) {
    const plugin = byId.get(id)
    if (plugin === undefined || wanted.has(id)) continue
    wanted.add(id)
    queue.push(...plugin.requires)
  }
  return plugins.filter((p) => wanted.has(p.id))
}

/** A phone's file chooser can grey out a package it has no type for. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- media query, not text
const coarsePointer = (): boolean => typeof window.matchMedia === 'function' && window.matchMedia('(pointer: coarse)').matches

export function ShopPluginManager(props: ShopPluginManagerProps & { installer?: PluginInstaller }) {
  // No window opens here, so nothing here warns about one.
  return (
    <InShop.Provider value>
      <ShopPlugins {...props} />
    </InShop.Provider>
  )
}

function ShopPlugins({ orientation, containerRef, onClose, installer }: ShopPluginManagerProps & { installer?: PluginInstaller }) {
  const inst = useMemo(() => installer ?? pluginInstaller(), [installer])
  const langEnv = useMemo(() => defaultLangEnv(), [])
  const rows = usePluginRows(inst, langEnv)
  const { items, icons, langs, list, working, busy, sheetBusy, sheetError, error, notice, pending, turningOn, setTurningOn } = rows
  const [detent, setDetent] = useState<SheetDetent>('half')
  const fileInput = useRef<HTMLInputElement>(null)
  const picking = busy || sheetBusy
  const errorBox = useRef<HTMLDivElement>(null)
  const content = useRef<HTMLDivElement>(null)
  // A refusal is said at the top; the button pressed may be far below it.
  useEffect(() => {
    if (error !== null) errorBox.current?.scrollIntoView?.({ block: 'nearest' })
  }, [error])

  const forShop = shopListed(list.view?.plugins ?? [])
  const offered = items === null ? [] : forShop.filter((p) => !items.some((l) => l.kind === 'installed' && l.installed.id === p.id))
  const hasCard = (id: string): boolean =>
    offered.some((p) => p.id === id) || (items ?? []).some((l) => (l.kind === 'installed' ? l.installed.id : l.id) === id)
  const openCard = (id: string): void => {
    const card = content.current?.querySelector<HTMLElement>(`[data-plugin-listed="${id}"], [data-plugin-row="${id}"]`)
    card?.scrollIntoView?.({ block: 'nearest' })
    card?.focus({ preventScroll: true })
  }

  return (
    // One element in both orientations, so a rotation keeps what is open.
    // Portrait pins the sheet to the bottom; in landscape it places itself.
    <div
      style={
        orientation === 'landscape'
          ? { display: 'contents' }
          : {
              position: 'absolute',
              left: 0,
              right: 0,
              bottom: 0,
              zIndex: 30,
              borderRadius: '18px 18px 0 0',
              overflow: 'hidden',
              boxShadow: '0 -10px 34px -12px rgba(27,26,23,.55)',
            }
      }
    >
      <Sheet
        testId="shop-plugins-sheet"
        orientation={orientation}
        containerRef={containerRef}
        detent={detent}
        onDetentChange={setDetent}
        dialogLabel={t`Plugins`}
        title={
          <span style={{ fontFamily: 'var(--font-family-ui)', fontSize: '16px', fontWeight: 600, color: 'var(--shop-text)' }}>
            {t`Plugins`}
          </span>
        }
        actions={
          <button
            type="button"
            aria-label={t`Close plugins`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={onClose}
            style={{
              flexShrink: 0,
              width: 'var(--hit-min)',
              height: 'var(--hit-min)',
              margin: 'calc((30px - var(--hit-min)) / 2) 0',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              background: 'none',
              border: 'none',
              cursor: 'pointer',
              color: 'var(--shop-text-muted)',
              fontSize: '22px',
              lineHeight: 1,
            }}
          >
            <span aria-hidden="true">{'×'}</span>
          </button>
        }
      >
        {/* Fingers, not a mouse: every control is at least a hit target tall. */}
        {/* oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS, not text */}
        <style>{`.hew-shop-plugins button, .hew-shop-plugins label, .hew-shop-plugins summary { min-height: var(--hit-min); }
.hew-shop-plugins summary { display: flex; align-items: center; }`}</style>
        <div
          ref={content}
          className="hew-shop-plugins"
          style={{ display: 'flex', flexDirection: 'column', gap: '12px', padding: '8px 16px', fontFamily: 'var(--font-family-ui)', fontSize: '13px', color: 'var(--text-secondary, #ddd)' }}
        >
          {error !== null && (
            <div ref={errorBox} role="alert" style={{ color: 'var(--danger-base, #e0574f)' }}>
              <Refusal rows={rows} onOpen={openCard} hasCard={hasCard} />
            </div>
          )}
          {notice !== null && <div role="status">{notice}</div>}

          {items === null ? (
            <div style={noteStyle}>
              {t`Loading…`}
            </div>
          ) : items.length === 0 ? (
            <div style={noteStyle}>
              {t`No plugins are installed.`}
            </div>
          ) : (
            <ul style={{ listStyle: 'none', margin: 0, padding: 0, display: 'flex', flexDirection: 'column', gap: '8px' }}>
              {items.map((l) => {
                if (l.kind === 'unreadable') return <UnreadableCard key={l.id} rows={rows} installer={inst} id={l.id} reason={l.reason} />
                const id = l.installed.id
                const name = displayName(l.manifest, langs[id])
                const state = cardState(list.view, l)
                return (
                  <li key={id} data-plugin-row={id} tabIndex={-1} style={cardStyle}>
                    {icons[id] !== undefined ? (
                      <img src={icons[id]} alt="" width={32} height={32} style={{ flexShrink: 0, objectFit: 'contain' }} />
                    ) : (
                      <GenericGlyph />
                    )}
                    <div style={{ flex: 1, minWidth: 0, overflowWrap: 'anywhere' }}>
                      <div style={{ display: 'flex', alignItems: 'baseline', gap: '8px', flexWrap: 'wrap' }}>
                        <span style={{ color: 'var(--text-primary, #eee)', fontWeight: 600 }}><bdi>{name}</bdi></span>
                        <span style={noteStyle}>{l.installed.version}</span>
                      </div>
                      <div style={noteStyle}>{sourceLine(l.installed.source)}</div>
                      <OfferLines state={state} fromList={l.installed.source.kind === 'index'} />
                      <ManifestPermissions manifest={l.manifest} />
                      <CardChanges rows={rows} row={l} state={state} />
                    </div>
                    <CardControls rows={rows} installer={inst} row={l} name={name} state={state} />
                  </li>
                )
              })}
            </ul>
          )}

          <ListSection list={list} working={working} empty={forShop.length === 0 ? t`No plugins are listed yet.` : t`Every listed plugin is installed.`}>
            {offered.map((p) => (
              <ListedRow key={p.id} installer={inst} plugin={p} working={working} fetchIcons={list.fetchIcons} gone={list.isGone(p.id, p.offer)} onInstall={(id, version) => void rows.stageListed(id, version)} />
            ))}
          </ListSection>

          <div>
            <button type="button" disabled={picking} style={buttonStyle(picking)} onClick={() => fileInput.current?.click()}>
              {t`Install from file`}
            </button>
            <input
              ref={fileInput}
              type="file"
              accept={coarsePointer() ? undefined : '.hewplugin'}
              aria-label={t`Plugin package`}
              style={{ display: 'none' }}
              onChange={(e) => {
                const file = e.target.files?.[0]
                e.target.value = ''
                // The package reader judges the file, whatever its name.
                if (file !== undefined) void rows.stage(() => inst.stageFile(file))
              }}
            />
          </div>
        </div>
      </Sheet>

      {turningOn !== null && (
        <TurnOnSheet
          id={turningOn.id}
          name={turningOn.name}
          lines={turningOn.lines}
          showsWindows={turningOn.showsWindows}
          onCancel={() => setTurningOn(null)}
          onAccept={() => {
            const { id, shown } = turningOn
            setTurningOn(null)
            void rows.toggle(id, true, shown)
          }}
        />
      )}

      {pending !== null && (
        <ConsentSheet consent={pending.consent} onInstall={() => void rows.install()} onCancel={rows.cancel} busy={sheetBusy} error={sheetError} lost={rows.lost} />
      )}
    </div>
  )
}
