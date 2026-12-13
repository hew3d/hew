/* oxlint-disable lingui/no-unlocalized-strings -- plugin window copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * PluginWindow: one plugin's window, drawn on `FloatingWindow`.
 *
 * Hew draws the title strip (the plugin's icon and name, then the window's
 * title) and the accent border, so the plugin cannot remove or restyle what
 * tells its window from Hew's own. The body is one empty element the host
 * puts the plugin's frame in; React renders nothing inside it, and it stays
 * the same element for the window's life, because moving or remounting a
 * frame reloads it. While the plugin is stopped or blocked, Hew's notice
 * lies over the body and the page under it is inert.
 *
 * This file only draws and reports. Reload in particular is a call to
 * `onReload`: restarting a plugin is the host's work.
 */

import { useCallback, useRef, useState, type CSSProperties, type ReactElement } from 'react'
import { FloatingWindow } from '../panels/FloatingWindow'
import type { PluginWindowLayerProps, PluginWindowView } from '../preview/pluginUiTypes'
import { blockedLine, cleanText, MAX_NAME_CHARS } from './pluginText'
import { windowStateKey } from './pluginUiState'
import { buttonStyle } from './styles'

/** The smallest a plugin window gets, whatever its manifest says. */
const FLOOR = 48
/** Narrower than this, the title strip is compact. */
const COMPACT_BELOW = 160

type BlockReason = Extract<PluginWindowView['state'], { kind: 'blocked' }>['reason']

const BLOCKED: Record<BlockReason, string> = {
  blocked: blockedLine(''),
  needs_developer_mode: 'This plugin runs from a folder. To run it, turn on developer mode in Settings > Plugins.',
  needs_review: "This plugin's folder changed. Review the change in Settings > Plugins.",
  folder_missing: "Hew can't find this plugin's folder.",
  main_missing: "Hew can't find this plugin's main file.",
}

/** The plugin's icon, from a `data:` URL and into an `<img>` alone; a
 *  generic one when there is none or it will not load. */
function TitleIcon({ url }: { url: string | null }): ReactElement {
  const [failed, setFailed] = useState<string | null>(null)
  if (url !== null && url.startsWith('data:') && url !== failed) {
    return <img src={url} alt="" width={16} height={16} draggable={false} onError={() => setFailed(url)} style={{ flexShrink: 0, objectFit: 'contain' }} />
  }
  return (
    <svg
      width={16}
      height={16}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      style={{ flexShrink: 0 }}
    >
      <path d="M9.5 4.5a2 2 0 0 1 4 0V6h3.5v3.5h1.5a2 2 0 0 1 0 4H17V17h-3.5v-1.5a2 2 0 0 0-4 0V17H6v-3.5H4.5a2 2 0 0 1 0-4H6V6h3.5z" />
    </svg>
  )
}

const noticeStyle: CSSProperties = {
  minHeight: '100%',
  boxSizing: 'border-box',
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  justifyContent: 'center',
  gap: '8px',
  padding: '12px',
  textAlign: 'center',
  fontSize: '13px',
  background: 'var(--surface-window, #1a1a1a)',
  color: 'var(--text-secondary, #ddd)',
  overflowWrap: 'anywhere',
}

/** Mounted only while the plugin is stopped, so a later stop starts over. */
function StoppedNotice({ reloading, notice, onReload }: { reloading: boolean; notice?: string; onReload: () => void }): ReactElement {
  // One press, one reload: a press is remembered until the host's word on
  // whether a reload is in progress changes.
  const [pressed, setPressed] = useState<{ during: boolean } | null>(null)
  const asked = useRef(false)
  if (pressed !== null && pressed.during !== reloading) setPressed(null)
  if (pressed === null) asked.current = false
  const waiting = reloading || pressed !== null
  return (
    <div data-plugin-window-overlay="" role="status" style={noticeStyle}>
      <strong style={{ color: 'var(--text-primary, #eee)' }}>Stopped</strong>
      {notice === undefined ? null : <span data-plugin-window-notice="">It {notice}.</span>}
      <button
        type="button"
        disabled={waiting}
        style={buttonStyle(waiting, true)}
        onClick={() => {
          if (asked.current || reloading) return
          asked.current = true
          setPressed({ during: reloading })
          onReload()
        }}
      >
        Reload
      </button>
    </div>
  )
}

export interface PluginWindowProps extends Omit<PluginWindowLayerProps, 'windows'> {
  view: PluginWindowView
  zIndex: number
  /** A file is being dragged over Hew: the frame lets the pointer through,
   *  so the drop reaches Hew. */
  passDrops: boolean
  onRaise: () => void
}

export function PluginWindow({ view, zIndex, passDrops, onRaise, onClose, onReload, onPlaced, onFrameMount }: PluginWindowProps): ReactElement {
  const { plugin, window: windowId, state, min } = view
  const mount = useRef({ plugin, windowId, onFrameMount })
  mount.current.onFrameMount = onFrameMount
  // One ref callback for the window's life, so the host hears of the element
  // once when it appears and once when it goes.
  const frameRef = useCallback((node: HTMLDivElement | null) => {
    mount.current.onFrameMount(mount.current.plugin, mount.current.windowId, node)
  }, [])

  const cleanedName = cleanText(view.pluginName, MAX_NAME_CHARS)
  const name = cleanedName === '' ? plugin : cleanedName
  const title = cleanText(view.title, MAX_NAME_CHARS)

  const overlay =
    state.kind === 'stopped' ? (
      <StoppedNotice reloading={state.reloading} notice={state.notice} onReload={() => onReload(plugin)} />
    ) : state.kind === 'blocked' ? (
      <div data-plugin-window-overlay="" role="status" style={noticeStyle}>
        {state.line ?? BLOCKED[state.reason] ?? "Hew can't run this plugin right now."}
      </div>
    ) : null

  return (
    <FloatingWindow
      title={name}
      subtitle={title === '' || title === name ? undefined : title}
      titleIcon={<TitleIcon url={view.iconUrl} />}
      storageKey={windowStateKey(plugin, windowId)}
      onClose={() => onClose(plugin, windowId)}
      focusNonce={view.focusNonce}
      focusOnOpen={view.focusOnOpen}
      accent
      compactBelow={COMPACT_BELOW}
      minSize={{ width: Math.max(FLOOR, min?.[0] ?? FLOOR), height: Math.max(FLOOR, min?.[1] ?? FLOOR) }}
      defaultSize={view.defaultSize === null ? undefined : { width: view.defaultSize[0], height: view.defaultSize[1] }}
      placeRequest={view.placeRequest}
      earlierPlaces={view.earlierPlaces}
      onPlaced={(nonce) => onPlaced?.(plugin, windowId, nonce)}
      bodyFlush
      overlay={overlay}
      zIndex={zIndex}
      onRaise={onRaise}
      data-plugin-window={`${plugin}/${windowId}`}
    >
      <div
        ref={frameRef}
        data-plugin-window-frame=""
        style={{ width: '100%', height: '100%', overflow: 'hidden', pointerEvents: passDrops ? 'none' : undefined }}
      />
    </FloatingWindow>
  )
}
