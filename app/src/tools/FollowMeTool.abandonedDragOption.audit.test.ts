/**
 * A typed twist is applied at the press that starts a drag. A drag given up
 * with Escape or a cancelled pointer leaves no twist behind.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { pathAndProfile, pathRay, profileRay } from './followMeGesture.kit'
import { requiresPreview } from '../test/requiresPreview'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

describe('FollowMeTool: a typed twist and an abandoned drag', () => {
  it.for(['Escape', 'pointercancel'])('is dropped by %s', (how, ctx) => {
    requiresPreview(ctx, 'follow-me-twist')
    const scene = new Scene()
    pathAndProfile(scene, 3)
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), [])
    tool.onPointerDown(null, pathRay)
    for (const key of '45deg') tool.onKey({ key } as KeyboardEvent)
    tool.onPointerDown(null, profileRay)
    expect(tool.statusHint()).toContain('Drag along')
    if (how === 'Escape') tool.onKey({ key: how } as KeyboardEvent)
    else tool.onPointerCancel()
    expect(tool.statusHint()).not.toContain('45')
  })
})
