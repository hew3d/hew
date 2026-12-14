/**
 * The generic shape of an item a window draws beside its own: a menu row,
 * a rail button, a dock verb. The window that has them (the editor, Shop
 * Mode) maps its own view of them into these; the components that draw them
 * hold no words of their own about where they came from.
 *
 * `icon` is a `data:` URL that is drawn only as an `<img>`, or null for the
 * generic icon. `note` is the small text beside the label (for a contributed
 * item, the name of the thing that added it). `title` is the state of the
 * item for a tooltip, or null when there is none to say.
 */

import type { ReactNode } from 'react'
import type { ItemView, MenuNodeView } from '../preview/loaderRoots'

export interface ExtraItem {
  id: string
  label: string
  note: string
  icon: string | null
  enabled: boolean
  title: string | null
  /** A small mark drawn after the label (a dot); no words. */
  mark?: ReactNode
}

export type ExtraMenuNode = (ExtraItem & { kind: 'item' }) | { kind: 'separator' } | { kind: 'submenu'; label: string; items: ExtraMenuNode[] }

/** One item view as an extra item, its note the name it is given by. */
export function extraItemFrom(item: ItemView): ExtraItem & { kind: 'item' } {
  return { kind: 'item', id: item.id, label: item.label, note: item.pluginName, icon: item.icon, enabled: item.enabled, title: item.blockedReason ?? item.title }
}

/** A list of menu nodes as extra menu nodes. */
export function extraMenuFrom(nodes: readonly MenuNodeView[]): ExtraMenuNode[] {
  return nodes.map((n): ExtraMenuNode => {
    if (n.kind === 'item') return extraItemFrom(n)
    if (n.kind === 'separator') return { kind: 'separator' }
    return { kind: 'submenu', label: n.label, items: extraMenuFrom(n.items) }
  })
}

/** The items of a list of extra menu nodes, submenus flattened in place and
 *  separators dropped. */
export function flattenExtra(nodes: readonly ExtraMenuNode[]): ExtraItem[] {
  return nodes.flatMap((n): ExtraItem[] => {
    if (n.kind === 'item') {
      const { kind: _kind, ...item } = n
      return [item]
    }
    if (n.kind === 'submenu') return flattenExtra(n.items)
    return []
  })
}

/** An extra item's tooltip: its label, its note, and its state when it has
 *  one, each on its own piece. */
export function extraTip(item: Pick<ExtraItem, 'label' | 'note' | 'title'>): string {
  return [item.label, item.note, item.title].filter((s): s is string => s !== null && s !== '').join(' — ')
}
