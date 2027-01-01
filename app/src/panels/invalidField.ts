import type { CSSProperties } from 'react'

/** A text field whose text cannot be read, over the field's own style. Pair
 *  it with `aria-invalid`. */
export const INVALID_FIELD_STYLE: CSSProperties = {
  border: '1px solid var(--danger-base, #e5484d)',
  color: 'var(--danger-base, #e5484d)',
}
