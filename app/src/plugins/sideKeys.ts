/**
 * The keys of the Plugins side. They are heard on the window in the capture
 * phase, since the Library dialog stops every key at the document.
 */

import { useEffect, useRef } from 'react'
import { isComposingKey } from '../input/keyboard'
import type { ViewForm } from './viewForm'

export interface SideKeys {
  /** A sheet or a question is open: it has the keys. */
  blocked: boolean
  menuOpen: boolean
  closeMenu: () => void
  /** The rows the arrows move through; empty where they do nothing. */
  ids: string[]
  form: ViewForm
  selectedId: string | null
  select: (id: string) => void
  /** Enter on the focused row, or else on the selected one. */
  open: (id: string) => void
}

/** What marks an open sheet, or a question asked in place. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a selector, not text.
const QUESTIONS = '[data-plugin-sheet], [data-settings-escape-child]:not([data-plugin-detail])'

/** How many tiles make one line of the grid; 1 where nothing is laid out. */
function columnsOf(row: HTMLElement | null): number {
  if (row === null || row.offsetHeight === 0 || row.parentElement === null) return 1
  const tiles = Array.from(row.parentElement.children) as HTMLElement[]
  return Math.max(1, tiles.filter((t) => t.offsetTop === tiles[0].offsetTop).length)
}

/** The row or tile of a plugin: an installed one, or one of the Hew plugin list. */
const rowElement = (id: string): HTMLElement | null =>
  document.querySelector<HTMLElement>(`[data-plugin-row="${CSS.escape(id)}"], [data-plugin-listed="${CSS.escape(id)}"]`)

function onKey(e: KeyboardEvent, keys: SideKeys): void {
  if (isComposingKey(e)) return
  if (keys.blocked || document.querySelector(QUESTIONS) !== null) return
  if (e.key === 'Escape') {
    if (!keys.menuOpen) return
    e.preventDefault()
    e.stopPropagation()
    keys.closeMenu()
    return
  }
  if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || keys.ids.length === 0) return
  const target = e.target instanceof Element ? e.target : null
  // The search box: a text field, where Left and Right move the caret.
  const typing = target instanceof HTMLTextAreaElement || (target instanceof HTMLInputElement && (target.type === 'text' || target.type === 'search'))
  const selected = keys.selectedId !== null && keys.ids.includes(keys.selectedId) ? keys.selectedId : null
  if (e.key === 'Enter') {
    // A focused control keeps its own Enter.
    if (target?.closest('button, a[href], summary, select, textarea, input') != null && !(typing && target instanceof HTMLInputElement)) return
    const row = target?.closest('[data-plugin-row], [data-plugin-listed]')
    const focused = row?.getAttribute('data-plugin-row') ?? row?.getAttribute('data-plugin-listed') ?? null
    const id = focused ?? selected
    if (id === null) return
    e.preventDefault()
    if (id !== selected) keys.select(id)
    keys.open(id)
    return
  }
  if (target?.closest('textarea, select, [role="tablist"]') != null) return
  const grid = keys.form === 'grid'
  const line = grid ? columnsOf(rowElement(keys.ids[0])) : 1
  let step: number
  if (e.key === 'ArrowDown') step = line
  else if (e.key === 'ArrowUp') step = -line
  else if (grid && !typing && e.key === 'ArrowRight') step = 1
  else if (grid && !typing && e.key === 'ArrowLeft') step = -1
  else return
  e.preventDefault()
  const at = selected === null ? -1 : keys.ids.indexOf(selected)
  const next = keys.ids[at < 0 ? 0 : Math.min(keys.ids.length - 1, Math.max(0, at + step))]
  keys.select(next)
  const onRow = document.activeElement?.matches('[data-plugin-row], [data-plugin-listed]') === true
  const el = rowElement(next)
  if (onRow) el?.focus()
  el?.scrollIntoView?.({ block: 'nearest' })
}

export function useSideKeys(keys: SideKeys): void {
  const latest = useRef(keys)
  latest.current = keys
  useEffect(() => {
    const heard = (e: KeyboardEvent): void => onKey(e, latest.current)
    window.addEventListener('keydown', heard, true)
    return () => window.removeEventListener('keydown', heard, true)
  }, [])
}
