import { describe, expect, it } from 'vitest'
import { collectNonSolidObjects, type SolidQueryScene } from './solidGating'

describe('collectNonSolidObjects', () => {
  it('does not name what is hidden, since the export leaves it out', () => {
    const scene: SolidQueryScene = {
      object_ids: () => BigUint64Array.from([1n, 2n]),
      instance_ids: () => BigUint64Array.from([10n, 11n]),
      instance_expanded_members: (i) => BigUint64Array.from(i === 10n ? [3n, 4n] : [5n]),
      object_solid: () => false,
      object_name: (id) => `Part ${id}`,
      node_effectively_hidden: (kind, id) => (kind === 0 && id === 2n) || (kind === 2 && id === 11n),
      instance_expanded_shown: (i) => Uint8Array.from(i === 10n ? [1, 0] : [1]),
    }
    expect(collectNonSolidObjects(scene).map((o) => o.id)).toEqual([1n, 3n])
  })
})
