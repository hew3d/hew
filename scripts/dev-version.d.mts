// The types of what app/ and shells/tauri take from dev-version.mjs.
/** The version for a build from the raw outputs of the two `git describe`
 *  commands, or `null` when nothing can be derived. */
export declare function deriveVersion(inputs: {
  preview: boolean
  pre: string | null
  release: string | null
}): string | null

/** Whether `v` has one of the four derived forms of the design's D5. */
export declare function isDerivedVersion(v: string): boolean

/** The derived version of this checkout, or the reason there is none. */
export declare function inspectDerived(options: { preview: boolean }): {
  version: string | null
  reason: string | null
}

/** The derived version of this checkout, or `null` when none can be derived. */
export declare function readDerivedVersion(options: { preview: boolean }): string | null
