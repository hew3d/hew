/**
 * What reflective materials reflect: a small closed studio built in code,
 * Z-up like the model, and prefiltered once per WebGL context. Nothing in it
 * is ever drawn on screen.
 *
 * Imports three only, so the embeddable viewer may use it.
 */
/* oxlint-disable lingui/no-unlocalized-strings -- log text and three identifiers */
import * as THREE from 'three'

/** Half the side of the room; the capture camera sits at its center. */
const ROOM = 10
/** Gap between the light panel and the ceiling above it. */
const PANEL_DROP = 0.2

// Radiances in linear RGB, all gray. A white mirror facing the direction of
// each shows its sRGB encoding: about 240 up, 170 to the horizon, 70 down.
const PANEL_CENTER = 0.88
const PANEL_EDGE = 0.72
const CEILING = 0.5
const FLOOR = 0.062
/** How far below the center the floor lies. The floor meets the walls in a
 *  hard dark-to-mid line about 27 degrees down, where the walls of a model
 *  seen from above reflect. */
const FLOOR_DEPTH = 5.25
/** Wall radiance at the floor, at eye height and at the ceiling. The two
 *  pairs of walls differ a little, so a turn about Z shows on a mirror. */
const WALLS = {
  x: [0.3, 0.36, 0.5],
  y: [0.36, 0.44, 0.58],
} as const
/** Hard-edged upright light strips, two on each wall, mirrored about its
 *  middle: from `STRIP_NEAR` to `STRIP_FAR` along the wall. The middle stays
 *  bare, so a face seen square never reflects one. */
const STRIP = 0.85
const STRIP_NEAR = 2.1
const STRIP_FAR = 4.5
const STRIP_TOP = 7
/** Gap between a strip and its wall. */
const STRIP_DROP = 0.05

/** A rectangle facing the room's center, its color given at each vertex. */
function surface(
  width: number,
  height: number,
  color: (x: number, y: number) => number,
  place: (mesh: THREE.Mesh) => void,
): THREE.Mesh {
  const geometry = new THREE.PlaneGeometry(width, height, 8, 8)
  const position = geometry.getAttribute('position')
  const colors = new Float32Array(position.count * 3)
  for (let i = 0; i < position.count; i++) {
    colors.fill(color(position.getX(i), position.getY(i)), i * 3, i * 3 + 3)
  }
  geometry.setAttribute('color', new THREE.BufferAttribute(colors, 3))
  const mesh = new THREE.Mesh(
    geometry,
    new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.DoubleSide }),
  )
  place(mesh)
  return mesh
}

/** An upright rectangle on the wall that lies along `axis` at `sign`, its
 *  radiance running from `bottom` at the foot to `top`. */
function upright(
  axis: 'x' | 'y',
  sign: number,
  { along, width, low, high, inset }: { along: number; width: number; low: number; high: number; inset: number },
  [bottom, top]: readonly [number, number],
): THREE.Mesh {
  const height = high - low
  return surface(
    width,
    height,
    // The plane's own y becomes the world's z below.
    (_x, y) => bottom + (top - bottom) * (y / height + 0.5),
    // Stand the plane up (its y to the world's z), then turn it to face
    // along the wall's axis.
    (m) => {
      m.rotation.set(Math.PI / 2, 0, axis === 'x' ? Math.PI / 2 : 0, 'ZXY')
      const out = sign * (ROOM - inset)
      m.position.set(axis === 'x' ? out : along, axis === 'y' ? out : along, (low + high) / 2)
    },
  )
}

/** The studio itself. Exported for tests. */
export function buildStudioScene(): THREE.Scene {
  const scene = new THREE.Scene()
  const side = 2 * ROOM
  scene.add(
    surface(side, side, () => CEILING, (m) => m.position.set(0, 0, ROOM)),
    surface(side, side, () => FLOOR, (m) => m.position.set(0, 0, -FLOOR_DEPTH)),
    surface(
      side * 0.7,
      side * 0.7,
      (x, y) => {
        const out = Math.min(1, Math.max(Math.abs(x), Math.abs(y)) / (ROOM * 0.7))
        return PANEL_CENTER + (PANEL_EDGE - PANEL_CENTER) * out * out
      },
      (m) => m.position.set(0, 0, ROOM - PANEL_DROP),
    ),
  )
  for (const [axis, sign] of [['x', 1], ['x', -1], ['y', 1], ['y', -1]] as const) {
    const [foot, eye, head] = WALLS[axis]
    const wall = { along: 0, width: side, inset: 0 }
    scene.add(
      upright(axis, sign, { ...wall, low: -FLOOR_DEPTH, high: 0 }, [foot, eye]),
      upright(axis, sign, { ...wall, low: 0, high: ROOM }, [eye, head]),
    )
    for (const mirrored of [-1, 1]) {
      const strip = {
        along: (mirrored * (STRIP_NEAR + STRIP_FAR)) / 2,
        width: STRIP_FAR - STRIP_NEAR,
        low: -FLOOR_DEPTH,
        high: STRIP_TOP,
        inset: STRIP_DROP,
      }
      scene.add(upright(axis, sign, strip, [STRIP, STRIP]))
    }
  }
  return scene
}

function disposeScene(scene: THREE.Scene): void {
  scene.traverse((child) => {
    if (child instanceof THREE.Mesh) {
      child.geometry.dispose()
      ;(child.material as THREE.Material).dispose()
    }
  })
}

/** One renderer's prefiltered studio. */
export interface ReflectionEnvironment {
  /** The environment texture, built on first use. Null if it cannot be
   *  built; that answer is kept until `reset`. */
  get(): THREE.Texture | null
  /** Drop what was built (and any failure), so the next `get` builds afresh:
   *  for a restored WebGL context. */
  reset(): void
  /** Free the GPU memory. `get` answers null afterwards. */
  dispose(): void
}

export function createReflectionEnvironment(renderer: THREE.WebGLRenderer): ReflectionEnvironment {
  let target: THREE.WebGLRenderTarget | null = null
  let failed = false
  let disposed = false

  function build(): THREE.WebGLRenderTarget | null {
    let generator: THREE.PMREMGenerator | null = null
    const scene = buildStudioScene()
    try {
      generator = new THREE.PMREMGenerator(renderer)
      return generator.fromScene(scene, 0, 0.1, 100)
    } catch (err) {
      console.warn('[viewport] could not build the reflection environment:', err)
      return null
    } finally {
      generator?.dispose()
      disposeScene(scene)
    }
  }

  return {
    get() {
      if (target === null && !failed && !disposed) {
        target = build()
        failed = target === null
      }
      return target?.texture ?? null
    },
    reset() {
      target?.dispose()
      target = null
      failed = false
    },
    dispose() {
      target?.dispose()
      target = null
      disposed = true
    },
  }
}
