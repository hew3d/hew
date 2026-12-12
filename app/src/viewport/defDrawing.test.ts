/**
 * The line patch of `defDrawing.ts` rewrites three's own fat-line shaders by
 * substring, so it holds only while three words them this way.
 */
import { describe, expect, it } from 'vitest'
import { ShaderLib } from 'three'
import 'three/examples/jsm/lines/LineMaterial.js'
import { LINE_FRAGMENT_PATCHES, LINE_VERTEX_PATCHES } from './defDrawing'

describe('definition drawing line shader patch', () => {
  const line = (ShaderLib as unknown as Record<string, { vertexShader: string; fragmentShader: string }>).line

  it.each(LINE_VERTEX_PATCHES.map(([from]) => [from]))('finds %j once in the line vertex shader', (from) => {
    expect(line.vertexShader.split(from)).toHaveLength(2)
  })

  it.each(LINE_FRAGMENT_PATCHES.map(([from]) => [from]))('finds %j once in the line fragment shader', (from) => {
    expect(line.fragmentShader.split(from)).toHaveLength(2)
  })

  it('leaves no read of the per-segment attributes the batch does not have', () => {
    const patched = LINE_VERTEX_PATCHES.reduce((out, [from, to]) => out.replace(from, () => to), line.vertexShader)
    expect(patched).not.toMatch(/\binstance(Start|End)\b/)
  })
})
