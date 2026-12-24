/**
 * Whether a hovered sketch is definition-owned by the component being edited:
 * its plane and curves are then answered in definition-local coordinates and
 * have to be posed through the edited instance.
 */
import type { EditContext } from './types'
import type { Scene as WasmScene } from '../wasm/loader'

/** The edited instance when `sketch` is a member of its definition, else null
 *  (a world sketch, or no component is open in context). */
export function memberSketchInstance(
  wasmScene: WasmScene,
  editContext: EditContext,
  sketch: bigint,
): bigint | null {
  if (editContext.kind !== 'instance' || typeof wasmScene.component_member_sketches !== 'function') return null
  for (const s of wasmScene.component_member_sketches(editContext.component)) {
    if (s === sketch) return editContext.id
  }
  return null
}
