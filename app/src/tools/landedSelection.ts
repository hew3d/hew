/**
 * Whether the selection is still what a Move, Rotate or Scale just changed.
 * A typed value redoes that commit, so it stops being taken once the person
 * has selected something else.
 */

import { nodeKey, type NodeRef } from '../panels/treeModel'

const sameSet = (a: readonly string[], b: readonly string[]): boolean => {
  const set = new Set(a)
  return set.size === new Set(b).size && b.every((k) => set.has(k))
}

export class LandedSelection {
  private nodes: string[] = []
  private guides: string[] = []
  /** The host has pushed a selection since the landing; until then it has
   *  said nothing about it. */
  private pushed = false

  /** A commit landed, leaving these selected. */
  landed(nodes: readonly NodeRef[], guides: readonly bigint[]): void {
    this.nodes = nodes.map(nodeKey)
    this.guides = guides.map(String)
    this.pushed = false
  }

  /** The host pushed a selection. */
  push(): void {
    this.pushed = true
  }

  /** Whether `nodes` and `guides`, as the tool holds them now, are another
   *  selection than the one the commit left. */
  changed(nodes: readonly NodeRef[], guides: readonly bigint[]): boolean {
    return this.pushed && !(sameSet(this.nodes, nodes.map(nodeKey)) && sameSet(this.guides, guides.map(String)))
  }
}
