/**
 * PluginWindowLayer: every open plugin window, over the viewport. It takes
 * plain data and callbacks, and is rendered straight into a positioned
 * container, which each window measures and stays inside.
 *
 * Windows keep their place in the document for as long as they are open,
 * whatever order the list comes in: moving a frame's element reloads the
 * frame. Which one is on top is a matter of `z-index` alone.
 *
 * While a file is dragged over the Hew window the frames let the pointer
 * through, so the drop reaches Hew and not a plugin's page.
 */

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactElement } from 'react'
import type { PluginWindowLayerProps, PluginWindowView } from '../preview/pluginUiTypes'
import { PluginWindow } from './PluginWindow'

export type { PluginWindowLayerProps } from '../preview/pluginUiTypes'

/** The windows' band: above the viewport overlays, under toasts (100). */
const Z_BOTTOM = 60
const Z_TOP = 99

const keyOf = (view: PluginWindowView): string => `${view.plugin}/${view.window}`

/** `known` without what is gone, then what is new, at the end. */
function merge(known: readonly string[], present: readonly string[]): string[] {
  return [...known.filter((k) => present.includes(k)), ...present.filter((k) => !known.includes(k))]
}

const same = (a: readonly string[], b: readonly string[]): boolean => a.length === b.length && a.every((x, i) => x === b[i])

function carriesFiles(e: DragEvent): boolean {
  return Array.from(e.dataTransfer?.types ?? []).includes('Files')
}

/** Whether a drag that carries files is over the page. Heard in the capture
 *  phase, so a target that stops an event cannot hide its end. */
function useFileDrag(): boolean {
  const [over, setOver] = useState(false)
  useEffect(() => {
    const here = (e: DragEvent): void => {
      if (carriesFiles(e)) setOver(true)
    }
    const end = (): void => setOver(false)
    // A leave with nowhere to go to is a leave from the whole window.
    const leave = (e: DragEvent): void => {
      if (e.relatedTarget === null) setOver(false)
    }
    const listeners: [keyof WindowEventMap, (e: DragEvent) => void][] = [
      ['dragenter', here],
      ['dragover', here],
      ['dragleave', leave],
      ['drop', end],
      ['dragend', end],
    ]
    for (const [type, fn] of listeners) window.addEventListener(type, fn as EventListener, true)
    return () => {
      for (const [type, fn] of listeners) window.removeEventListener(type, fn as EventListener, true)
    }
  }, [])
  return over
}

export function PluginWindowLayer({ windows, onClose, onReload, onPlaced, onFrameMount }: PluginWindowLayerProps): ReactElement {
  const byKey = new Map(windows.map((w) => [keyOf(w), w]))
  const present = [...byKey.keys()]

  // The order in the document: that of first appearance.
  const order = useRef<string[]>([])
  order.current = merge(order.current, present)

  // The order on screen, bottom first. A new window comes in on top.
  const [raised, setRaised] = useState<string[]>([])
  const stack = merge(raised, present)
  const presentRef = useRef(present)
  presentRef.current = present

  const raise = useCallback((key: string): void => {
    setRaised((cur) => {
      const now = merge(cur, presentRef.current)
      if (now[now.length - 1] === key && same(cur, now)) return cur
      return [...now.filter((k) => k !== key), key]
    })
  }, [])

  const nonces = useRef(new Map<string, { focus: number; raise: number }>())
  useLayoutEffect(() => {
    // What is on screen is written down, so that a window which closes and
    // opens again comes back on top.
    setRaised((cur) => {
      const now = merge(cur, presentRef.current)
      return same(cur, now) ? cur : now
    })
    const seen = new Map<string, { focus: number; raise: number }>()
    for (const view of windows) {
      const key = keyOf(view)
      const before = nonces.current.get(key)
      if (before !== undefined && (before.focus !== view.focusNonce || before.raise !== view.raiseNonce)) raise(key)
      seen.set(key, { focus: view.focusNonce, raise: view.raiseNonce })
    }
    nonces.current = seen
  }, [windows, raise])

  const passDrops = useFileDrag()
  const top = Math.max(0, stack.length - 1 - (Z_TOP - Z_BOTTOM))

  return (
    <>
      {order.current.map((key) => {
        const view = byKey.get(key) as PluginWindowView
        return (
          <PluginWindow
            // A window opened again is a new one, even when both changes
            // reach one render: nothing of the old one's focus or place
            // carries over.
            key={`${key}#${view.born ?? 0}`}
            view={view}
            // With more windows than the band holds, the lowest share its floor.
            zIndex={Z_BOTTOM + Math.max(0, stack.indexOf(key) - top)}
            passDrops={passDrops}
            onRaise={() => raise(key)}
            onClose={onClose}
            onReload={onReload}
            onPlaced={onPlaced}
            onFrameMount={onFrameMount}
          />
        )
      })}
    </>
  )
}
