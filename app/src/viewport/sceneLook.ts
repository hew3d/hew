/**
 * How a model is lit and what it is drawn against, by theme. The main
 * viewport and the model viewer (`viewer/ModelViewer.ts`) share it, so a
 * model looks the same in both. Pure data.
 */

/** Canvas clear color. Matches --surface-canvas-page: dark is the exact
 * token hex; light approximates the CSS gradient with its middle stop
 * (a flat WebGL clear color can't reproduce a gradient).
 * "Sky": lighter than the ground plane's own tint (GROUND_TINT) in both
 * themes, so there's a visible horizon even where the grid has no lines.
 * Dark sky reuses --surface-window (a shade lighter than
 * --surface-canvas-page); light sky is the lightest stop of the CSS
 * gradient token. */
export const CANVAS_CLEAR_COLOR: Record<'light' | 'dark', number> = { dark: 0x15181d, light: 0xf2f5f9 }

// Lights — theme-aware intensities. Dark keeps the original dim rig: its
// low floor is what makes the dark viewport read as deliberately muted.
// Light is tuned so a face square to the sun totals a surface multiplier
// of ~1.0 — it renders its authored material color at full value
// (SketchUp's look: white is 255, not grey) — with a high ambient floor
// so no face falls into murk.
//
// The ×π: three r155+ interprets light intensity in physical units — the
// Lambert BRDF divides irradiance by π — so an intensity of 1 lights a
// white face to only 1/π (~0.32, i.e. 153 grey). Scaling by π makes each
// value below read as the effective surface multiplier it produces;
// verified against screen pixels with the Digital Color Meter approach
// (a white face square to the sun measures 255, a shaded one ~221).
// Dark's values stay raw (sub-physical) on purpose — that IS its mute.
export const MODEL_LIGHT_RIG: Record<'light' | 'dark', { ambient: number; directional: number }> = {
  dark: { ambient: 0.4, directional: 0.9 },
  light: { ambient: 0.72 * Math.PI, directional: 0.55 * Math.PI },
}

/** How strongly reflective materials reflect their environment. Dark takes
 * the ratio of the two themes' directional lights. */
export const REFLECTION_STRENGTH: Record<'light' | 'dark', number> = { dark: 0.52, light: 1 }

/** Where the directional light comes from. */
export const MODEL_SUN_POSITION: [number, number, number] = [3, -5, 8]
