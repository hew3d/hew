// The types of what vite.viewer.config.ts takes from viewer-licensing.mjs.
export declare const NOTICES_FILE: string
/** The comment at the top of hew-viewer.js. */
export declare function banner(): string
/** THIRD-PARTY-NOTICES.txt for a script whose module graph is `moduleIds`.
 *  Throws when something that ships has no license text to give. */
export declare function thirdPartyNotices(moduleIds: readonly string[]): { text: string; fallbacks: string[] }
