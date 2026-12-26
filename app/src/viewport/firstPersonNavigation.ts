import RAPIER from '@dimforge/rapier3d-compat'
import { Vector3, type BufferGeometry, type Matrix4 } from 'three'
import { horizontalBasis, type V3 } from '../tools/cameraWalkMath'
import type { FlyKey } from './flyNavigation'

const RADIUS = 0.225
const HEIGHT = 1.8
const EYE_HEIGHT = 1.65
const EYE_OFFSET = EYE_HEIGHT - HEIGHT / 2
const CROUCH_HEIGHT = 1.2
const CROUCH_TRANSITION_SPEED = 4
const CROUCH_SPEED = 1
const SKIN = 0.005
const MAX_SPAWN_ADJUSTMENT = 1
const MAX_STEP_HEIGHT = 0.5
const MIN_STEP_DEPTH = 0.15
const WALK_SPEED = 2
const GRAVITY = 9.81
const JUMP_SPEED = 4.3
const JUMP_BUFFER_SECONDS = 0.15
const MOVEMENT_EPSILON = 1e-5
const TERMINAL_SPEED = 30
const UP = { x: 0, y: 0, z: 1 }

let initialization: Promise<void> | undefined

export function initFirstPersonPhysics(): Promise<void> {
  initialization ??= RAPIER.init().catch((error: unknown) => {
    initialization = undefined
    throw error
  })
  return initialization
}

export type CollisionMesh = (geometry: BufferGeometry, matrix: Matrix4) => void

export class FirstPersonNavigation {
  private readonly world = new RAPIER.World({ x: 0, y: 0, z: 0 })
  private readonly controller = this.world.createCharacterController(SKIN)
  private readonly player: RAPIER.Collider
  private readonly standingShape = new RAPIER.Capsule(HEIGHT / 2 - RADIUS, RADIUS)
  private height = HEIGHT
  private readonly surfaces: RAPIER.Collider[] = []
  private verticalSpeed = 0
  private grounded = false
  private jumpBuffer = 0

  constructor() {
    this.player = this.world.createCollider(
      RAPIER.ColliderDesc.capsule(HEIGHT / 2 - RADIUS, RADIUS)
        .setRotation({ x: Math.SQRT1_2, y: 0, z: 0, w: Math.SQRT1_2 }),
    )
    this.controller.setUp(UP)
    this.controller.enableAutostep(MAX_STEP_HEIGHT, MIN_STEP_DEPTH, false)
    this.controller.enableSnapToGround(0.08)
  }

  updateSurfaces(visit: (add: CollisionMesh) => void, eye: V3): void {
    for (const surface of this.surfaces) this.world.removeCollider(surface, false)
    this.surfaces.length = 0
    const point = new Vector3()
    let floor = 0
    visit((geometry, matrix) => {
      const positions = geometry.getAttribute('position')
      if (!positions || positions.count < 3) return
      const vertices = new Float32Array(positions.count * 3)
      for (let i = 0; i < positions.count; i++) {
        point.fromBufferAttribute(positions, i).applyMatrix4(matrix)
        const offset = i * 3
        vertices[offset] = point.x
        vertices[offset + 1] = point.y
        vertices[offset + 2] = point.z
        floor = Math.min(floor, point.z)
      }
      const index = geometry.getIndex()
      const triangles = index
        ? Uint32Array.from(index.array)
        : Uint32Array.from({ length: positions.count }, (_, i) => i)
      if (triangles.length < 3) return
      this.surfaces.push(this.world.createCollider(RAPIER.ColliderDesc.trimesh(vertices, triangles)))
    })
    // At or below the lowest visible surface, so it cannot hide a real basement.
    floor = Math.min(floor, eye[2] - EYE_OFFSET - HEIGHT / 2 - SKIN)
    this.surfaces.push(this.world.createCollider(
      new RAPIER.ColliderDesc(new RAPIER.HalfSpace(UP)).setTranslation(0, 0, floor),
    ))
    this.world.updateSceneQueries()
  }

  spawn(eye: V3): V3 | null {
    this.grounded = false
    this.jumpBuffer = 0
    this.verticalSpeed = 0
    if (this.place(eye)) return eye
    // The orbit camera can leave the capsule slightly inside a floor or ceiling.
    // Try nearby heights in order of distance from the original eye.
    const [x, y, z] = eye
    for (let step = 1; step <= MAX_SPAWN_ADJUSTMENT / SKIN; step++) {
      const higher: V3 = [x, y, z + step * SKIN]
      if (this.place(higher)) return higher
      const lower: V3 = [x, y, z - step * SKIN]
      if (this.place(lower)) return lower
    }
    return null
  }

  private place(eye: V3): boolean {
    const position = { x: eye[0], y: eye[1], z: eye[2] - EYE_OFFSET }
    if (this.world.intersectionWithShape(
      position, this.player.rotation(), this.player.shape, undefined, undefined, this.player,
    ) !== null) return false
    this.player.setTranslation(position)
    this.world.updateSceneQueries()
    return true
  }

  requestJump(): void {
    this.jumpBuffer = JUMP_BUFFER_SECONDS
  }

  private updateStance(dt: number, crouch: boolean): void {
    const targetHeight = crouch ? CROUCH_HEIGHT : HEIGHT
    if (this.height === targetHeight) return

    const position = this.player.translation()
    if (!crouch) {
      const standingCenter = { ...position, z: position.z + (HEIGHT - this.height) / 2 }
      if (this.world.intersectionWithShape(
        standingCenter, this.player.rotation(), this.standingShape, undefined, undefined, this.player,
      ) !== null) return
    }

    const change = dt * CROUCH_TRANSITION_SPEED
    const nextHeight = crouch
      ? Math.max(CROUCH_HEIGHT, this.height - change)
      : Math.min(HEIGHT, this.height + change)
    this.player.setShape(nextHeight === HEIGHT
      ? this.standingShape
      : new RAPIER.Capsule(nextHeight / 2 - RADIUS, RADIUS))
    // Keep the bottom of the capsule fixed as its height changes.
    this.player.setTranslation({ ...position, z: position.z + (nextHeight - this.height) / 2 })
    this.height = nextHeight
  }

  step(dt: number, yaw: number, held: ReadonlySet<FlyKey>, sprint: boolean, crouch = false): V3 {
    this.updateStance(dt, crouch)
    const crouched = this.height < HEIGHT
    const forwardInput = Number(held.has('forward')) - Number(held.has('back'))
    const rightInput = Number(held.has('right')) - Number(held.has('left'))
    const { forward, right } = horizontalBasis(yaw)
    const speed = crouched ? CROUCH_SPEED : WALK_SPEED * (sprint ? 2 : 1)
    const stride = speed * dt / Math.max(1, Math.hypot(forwardInput, rightInput))
    const dx = (forwardInput * forward[0] + rightInput * right[0]) * stride
    const dy = (forwardInput * forward[1] + rightInput * right[1]) * stride

    // A press just before touchdown still jumps on the next grounded step.
    if (!crouched && this.grounded && this.jumpBuffer > 0) {
      this.jumpBuffer = 0
      this.verticalSpeed = JUMP_SPEED
    } else {
      this.jumpBuffer = Math.max(0, this.jumpBuffer - dt)
    }
    this.verticalSpeed = Math.max(-TERMINAL_SPEED, this.verticalSpeed - GRAVITY * dt)
    const dz = this.verticalSpeed * dt
    this.controller.computeColliderMovement(this.player, { x: dx, y: dy, z: dz })
    const movement = this.controller.computedMovement()
    this.grounded = dz <= 0 && this.controller.computedGrounded()
    if (this.grounded || (dz > 0 && movement.z < dz - MOVEMENT_EPSILON)) {
      this.verticalSpeed = 0
    }
    const position = this.player.translation()
    const next = { x: position.x + movement.x, y: position.y + movement.y, z: position.z + movement.z }
    this.player.setTranslation(next)
    this.world.updateSceneQueries()
    return [next.x, next.y, next.z + EYE_OFFSET + (this.height - HEIGHT) / 2]
  }

  dispose(): void {
    this.world.removeCharacterController(this.controller)
    this.world.free()
  }
}
