/**
 * The face material of a reflective palette material: three's standard
 * material, changed in three ways.
 *
 * - The environment adds reflection only. Diffuse light comes from the light
 *   rig, as on a plain (Phong) face.
 * - The material's own opacity dims its diffuse light but not its reflection,
 *   as on glass and water. The view's factors (`userData.viewFade`: x-ray,
 *   dimming, fades) dim both.
 * - A material near the plain one (metallic 0, roughness 1) blends into the
 *   plain face's shading, so the change of material class cannot be seen.
 *
 * A subclass, not an `onBeforeCompile` assigned to an instance, so that
 * `clone()` (tool ghosts) keeps the shader.
 *
 * Imports three only, so the embeddable viewer may use it.
 */
/* oxlint-disable lingui/no-unlocalized-strings -- shader source */
import * as THREE from 'three'

const INDIRECT_DIFFUSE = 'vec3 indirectDiffuse = diffuse * cosineWeightedIrradiance;'

const TOTAL_SPECULAR = 'vec3 totalSpecular = reflectedLight.directSpecular + reflectedLight.indirectSpecular;'

/**
 * `hewPlainness` is 1 at metallic 0, roughness 1, and 0 at roughness 0.5 and
 * below or at metallic 1. At 1 the diffuse and specular light are those of
 * the plain (Phong) face with no physically based properties: its highlight,
 * with `_applyPbrLook`'s color (#111111) and shininess (30), and nothing from
 * the environment.
 */
const BLEND_TO_PLAIN = /* glsl */ `
	float hewPlainness = smoothstep( 0.5, 1.0, roughnessFactor ) * ( 1.0 - metalnessFactor );
	{
		vec3 hewPlainIrradiance = vec3( 0.0 );
		vec3 hewPlainSpecular = vec3( 0.0 );
		#if ( NUM_DIR_LIGHTS > 0 )
			for ( int i = 0; i < NUM_DIR_LIGHTS; i ++ ) {
				vec3 hewLight = directionalLights[ i ].direction;
				vec3 hewIrradiance = saturate( dot( geometryNormal, hewLight ) ) * directionalLights[ i ].color;
				hewPlainIrradiance += hewIrradiance;
				hewPlainSpecular += hewIrradiance * BRDF_BlinnPhong( hewLight, geometryViewDir, geometryNormal, vec3( 17.0 / 255.0 ), 30.0 );
			}
		#endif
		// irradiance is the rig's ambient light, as the standard material gathered it.
		vec3 hewPlainDiffuse = ( hewPlainIrradiance + irradiance ) * BRDF_Lambert( diffuseColor.rgb );
		totalDiffuse = mix( totalDiffuse, hewPlainDiffuse, hewPlainness );
		totalSpecular = mix( totalSpecular, hewPlainSpecular, hewPlainness );
	}
`

/**
 * The output is premultiplied. With `a` the alpha three would have written,
 * `f` the view factor (times the texture's alpha, on a textured face) and `r` the reflection alone: the face's own color
 * counts `a` times, and the reflection makes up the rest of `f`. The
 * reflection also covers what is behind by its own brightness, so it cannot
 * push a translucent face over a light background to pure white. The plainer
 * the material, the less of this: a plain face's opacity dims all its light.
 */
const COMPOSITE = /* glsl */ `
	{
		vec3 hewReflection = linearToOutputTexel( vec4( totalSpecular, 1.0 ) ).rgb;
		float hewCoverage = 1.0;
		#ifdef USE_MAP
			// A texture's transparent holes are not surface: nothing reflects there.
			hewCoverage = sampledDiffuseColor.a;
		#endif
		float hewUndimmed = max( hewViewFade * hewCoverage - gl_FragColor.a, 0.0 ) * ( 1.0 - hewPlainness );
		// A plain face is blended after its color is clamped to 1, so one near
		// plain is clamped before the premultiply too.
		gl_FragColor.rgb = mix( gl_FragColor.rgb, min( gl_FragColor.rgb, vec3( 1.0 ) ), hewPlainness );
		gl_FragColor.rgb = gl_FragColor.rgb * gl_FragColor.a + hewReflection * hewUndimmed;
		gl_FragColor.a += hewUndimmed * min( max( hewReflection.r, max( hewReflection.g, hewReflection.b ) ), 1.0 );
	}
`

/** `source` with `from` replaced, which must be there: a three upgrade that
 *  renames it must not pass silently. */
function replaced(source: string, from: string, to: string): string {
  if (!source.includes(from)) throw new Error(`Shader source has no "${from}"`)
  return source.replace(from, to)
}

/** The standard material's fragment shader as this material compiles it. */
export function reflectiveFragmentShader(source: string): string {
  let out = replaced(
    source,
    '#include <lights_physical_pars_fragment>',
    replaced(THREE.ShaderChunk.lights_physical_pars_fragment, INDIRECT_DIFFUSE, 'vec3 indirectDiffuse = vec3( 0.0 );'),
  )
  out = replaced(out, '#include <lights_pars_begin>', '#include <lights_pars_begin>\n#include <bsdfs>')
  out = replaced(out, TOTAL_SPECULAR, TOTAL_SPECULAR + BLEND_TO_PLAIN)
  out = replaced(out, '#include <premultiplied_alpha_fragment>', COMPOSITE)
  return replaced(out, 'void main() {', 'uniform float hewViewFade;\nvoid main() {')
}

export class ReflectiveMaterial extends THREE.MeshStandardMaterial {
  constructor(parameters?: THREE.MeshStandardMaterialParameters) {
    super(parameters)
    // For the blend function: the shader writes premultiplied color.
    this.premultipliedAlpha = true
  }

  override onBeforeCompile(shader: THREE.WebGLProgramParametersWithUniforms): void {
    // Read at each upload, so a fade needs no recompile.
    const viewFade = (): number => (this.userData.viewFade as number | undefined) ?? 1
    shader.uniforms.hewViewFade = {
      get value() {
        return viewFade()
      },
    }
    shader.fragmentShader = reflectiveFragmentShader(shader.fragmentShader)
  }

  override customProgramCacheKey(): string {
    return 'hew-reflective'
  }
}
