import type { NodeRef } from '../panels/nodeModel'

/**
 * The triangle count of boolean operands: every object under each operand
 * (through nested groups), counted by `objectTriangles`. Each operand is
 * walked on its own, so an operand passed twice in `nodes` counts twice.
 *
 * Explicit stack: groups can nest 100,000 deep (the sum is order-free).
 * Each group is expanded once per operand: a tree never needs more, a
 * group parent cycle in malformed data would otherwise loop forever, and a
 * group listed under two parents inside one operand counts once (as the
 * kernel's own walks count it).
 *
 * Pure — the caller supplies `getGroupMembers` (the wasm `group_members`
 * call) and `objectTriangles` (the rendered mesh's count).
 */
export function operandTriangles(
  nodes: readonly NodeRef[],
  getGroupMembers: (groupId: bigint) => NodeRef[],
  objectTriangles: (objectId: bigint) => number,
): number {
  let total = 0
  for (const root of nodes) {
    const expanded = new Set<bigint>()
    const stack: NodeRef[] = [root]
    while (stack.length > 0) {
      const n = stack.pop() as NodeRef
      if (n.kind === 'group') {
        if (expanded.has(n.id)) continue
        expanded.add(n.id)
        for (const m of getGroupMembers(n.id)) stack.push(m)
      } else if (n.kind === 'object') {
        total += objectTriangles(n.id)
      }
    }
  }
  return total
}
