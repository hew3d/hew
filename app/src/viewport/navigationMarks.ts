/**
 * navigationMarks — what shows while a navigation device moves the view: a
 * ball on the pivot, and a crosshair at the middle of the view, where the ray
 * that finds the pivot starts. Either can be hidden in Settings.
 *
 * Both are in Hew's accent blue (theme/tokens.css: --accent-strong in light,
 * --accent-base in dark), not the selection's orange.
 */

import * as THREE from 'three'
import type { V3 } from '../input/navigationDevice'

type Theme = 'light' | 'dark'

const COLOR: Record<Theme, number> = { dark: 0x5b8cff, light: 0x3462dc }
/** The crosshair's outline, which keeps it readable over any face. */
const HALO: Record<Theme, string> = { dark: 'rgba(0,0,0,0.55)', light: 'rgba(255,255,255,0.75)' }
/** Radius of the ball on screen, in pixels. */
const BALL_PX = 6

export interface NavigationMarksOptions {
  theme: () => Theme
  shown: () => { pivot: boolean; crosshair: boolean }
  /** World meters per pixel at a world point's depth. */
  worldPerPixelAt: (point: THREE.Vector3) => number
}

export interface NavigationMarks {
  /** The ball, to add to the scene; feedback, not part of the model. */
  readonly group: THREE.Group
  /** Shows the marks for a pivot, or hides them. */
  show: (pivot: V3 | null) => void
  /** The theme or the settings changed. */
  refresh: () => void
  dispose: () => void
}

function makeCrosshair(): SVGSVGElement {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  const arm = 7
  const gap = 3
  const size = 2 * (arm + gap) + 4
  const c = size / 2
  svg.setAttribute('width', String(size))
  svg.setAttribute('height', String(size))
  svg.setAttribute('viewBox', `0 0 ${size} ${size}`)
  svg.setAttribute('aria-hidden', 'true')
  Object.assign(svg.style, {
    position: 'absolute',
    left: '50%',
    top: '50%',
    transform: 'translate(-50%, -50%)',
    pointerEvents: 'none',
    display: 'none',
  })
  // oxlint-disable lingui/no-unlocalized-strings -- SVG path data
  const d = [
    `M${c} ${c - gap - arm}V${c - gap}`,
    `M${c} ${c + gap}V${c + gap + arm}`,
    `M${c - gap - arm} ${c}H${c - gap}`,
    `M${c + gap} ${c}H${c + gap + arm}`,
  ].join('')
  // oxlint-enable lingui/no-unlocalized-strings
  for (const [part, width] of [['halo', 4], ['line', 2]] as const) {
    const path = document.createElementNS('http://www.w3.org/2000/svg', 'path')
    path.setAttribute('d', d)
    path.setAttribute('fill', 'none')
    path.setAttribute('stroke-width', String(width))
    path.setAttribute('stroke-linecap', 'square')
    path.dataset.part = part
    svg.appendChild(path)
  }
  return svg
}

export function createNavigationMarks(overlay: HTMLElement, options: NavigationMarksOptions): NavigationMarks {
  // A ball of a constant size on screen, solid where it is in front of the
  // model and faint where the model hides it, lit by the scene's lights.
  const group = new THREE.Group()
  group.visible = false
  const geometry = new THREE.SphereGeometry(1, 24, 16)
  const solid = new THREE.MeshPhongMaterial()
  const ghost = new THREE.MeshPhongMaterial({ transparent: true, opacity: 0.25, depthTest: false, depthWrite: false })
  const ghostBall = new THREE.Mesh(geometry, ghost)
  ghostBall.renderOrder = 1000
  group.add(ghostBall, new THREE.Mesh(geometry, solid))

  const crosshair = makeCrosshair()
  overlay.appendChild(crosshair)

  let pivot: V3 | null = null

  function refresh(): void {
    const shown = options.shown()
    group.visible = pivot !== null && shown.pivot
    crosshair.style.display = pivot !== null && shown.crosshair ? '' : 'none'
    if (pivot === null) return
    const theme = options.theme()
    group.position.set(...pivot)
    group.scale.setScalar(options.worldPerPixelAt(group.position) * BALL_PX)
    solid.color.setHex(COLOR[theme])
    ghost.color.setHex(COLOR[theme])
    const line = `#${COLOR[theme].toString(16).padStart(6, '0')}`
    for (const path of crosshair.querySelectorAll('path')) {
      path.setAttribute('stroke', path.dataset.part === 'halo' ? HALO[theme] : line)
    }
  }

  return {
    group,
    show(next) {
      pivot = next
      refresh()
    },
    refresh,
    dispose() {
      group.removeFromParent()
      geometry.dispose()
      solid.dispose()
      ghost.dispose()
      crosshair.remove()
    },
  }
}
