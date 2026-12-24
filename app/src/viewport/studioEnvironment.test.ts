import * as THREE from 'three'
import { describe, expect, it, vi } from 'vitest'
import { ReflectiveMaterial, reflectiveFragmentShader } from './reflectiveMaterial'
import { createReflectionEnvironment } from './studioEnvironment'

describe('reflective shader', () => {
  it('applies to the installed three standard shader', () => {
    const out = reflectiveFragmentShader(THREE.ShaderLib.physical.fragmentShader)
    expect(out).toContain('vec3 indirectDiffuse = vec3( 0.0 );')
    expect(out).toContain('hewViewFade')
    expect(out).not.toContain('#include <premultiplied_alpha_fragment>')
  })

  it('scales the reflection by the texture sample three declares', () => {
    expect(THREE.ShaderChunk.map_fragment).toContain('vec4 sampledDiffuseColor')
    expect(reflectiveFragmentShader(THREE.ShaderLib.physical.fragmentShader)).toContain(
      'hewCoverage = sampledDiffuseColor.a;',
    )
  })

  it('keeps its shader when cloned', () => {
    const copy = new ReflectiveMaterial().clone()
    expect(copy).toBeInstanceOf(ReflectiveMaterial)
    expect(copy.premultipliedAlpha).toBe(true)
  })
})

describe('createReflectionEnvironment', () => {
  it('remembers a failure until reset', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const environment = createReflectionEnvironment({} as THREE.WebGLRenderer)
    expect(environment.get()).toBeNull()
    expect(environment.get()).toBeNull()
    expect(warn).toHaveBeenCalledTimes(1)
    environment.reset()
    expect(environment.get()).toBeNull()
    expect(warn).toHaveBeenCalledTimes(2)
    environment.dispose()
    expect(environment.get()).toBeNull()
    expect(warn).toHaveBeenCalledTimes(2)
    warn.mockRestore()
  })
})
