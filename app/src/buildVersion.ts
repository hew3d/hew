/**
 * Build-time version stamping, imported by `vite.config.ts` (and unit-tested).
 *
 * A build with `HEW_RELEASE_VERSION` takes that version. Any other build takes
 * the derived "now" version from git (`HEW_DERIVED_VERSION`, computed by
 * scripts/dev-version.mjs), and
 * a build with neither takes package.json's version. Only the CI job that
 * deploys the beta web app sets `HEW_BETA_SHA`; it flips the beta flag and
 * leaves the version string alone.
 */

/** A release version: `1.5.0` or `1.5.0-pre.2`, no build metadata and no
 *  leading zeros in the numbers (the kernel's semver parser refuses them). */
const RELEASE_RE = /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/
const U64_MAX = 18446744073709551615n

/** Whether every number of the core fits a u64, as the Rust build-version
 *  grammar and the release tag guard require. */
function coreFitsU64(version: string): boolean {
  const core = version.split('-')[0] ?? ''
  return core.split('.').every((n) => BigInt(n) <= U64_MAX)
}

/* oxlint-disable lingui/no-unlocalized-strings -- regex source fragments, not copy */
const NUM = '(?:0|[1-9]\\d*)'
const CORE = `${NUM}\\.${NUM}\\.${NUM}`
// One identifier, no dots: the grammar of release.yml and the Rust twin.
const LABEL = '(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)'
const SHA = '[0-9a-f]{8,}'

/** The four derived forms of D5: `X.Y.Z`, `X.(Y+1).0-dev.N.g<sha>`,
 *  `X.Y.Z-pre.LABEL` and `X.Y.Z-pre.LABEL.dev.N.g<sha>`. */
const DERIVED_RE = new RegExp(
  `^(?:${CORE}` +
    `|${NUM}\\.${NUM}\\.0-dev\\.[1-9]\\d*\\.g${SHA}` +
    `|${CORE}-pre\\.${LABEL}` +
    `|${CORE}-pre\\.${LABEL}\\.dev\\.[1-9]\\d*\\.g${SHA})$`,
)

/** A pre-release label may not hold an all-digit identifier with a leading zero. */
function labelOk(version: string): boolean {
  const at = version.indexOf('-pre.')
  if (at < 0) return true
  const label = version.slice(at + 5).replace(/\.dev\.[1-9]\d*\.g[0-9a-f]+$/, '')
  return label.split('.').every((id) => !/^\d+$/.test(id) || /^(?:0|[1-9]\d*)$/.test(id))
}

/** The beta SHA is checked against [0-9A-Za-z-], the identifier characters of semver build metadata. */
const SHA_RE = /^[0-9A-Za-z-]+$/

export interface BuildStamp {
  /** The value for `__HEW_VERSION__`. */
  version: string
  /** The value for `__HEW_BETA__`. */
  beta: boolean
}

/**
 * Resolves the version string and beta flag. The release version wins, then
 * the derived version, then package.json's version. Unset, empty and
 * whitespace-only all mean "not set". A malformed release or derived version
 * throws so the build fails instead of emitting an invalid version. The raw
 * `HEW_BETA_SHA` value (unset, empty and whitespace-only all mean "not a beta
 * build") must be a valid build-metadata identifier; it only sets the flag.
 */
export function resolveBuildStamp(
  pkgVersion: string,
  betaSha: string | undefined,
  releaseVersion?: string,
  derivedVersion?: string,
): BuildStamp {
  // The release workflow stamps the tag's version (`HEW_RELEASE_VERSION`),
  // because a preview tag does not edit package.json: without it a
  // `1.5.0-pre.2` build would report the last release's version, and the
  // plugin host would refuse every plugin written for the preview.
  const stamped = releaseVersion?.trim() ?? ''
  const derived = derivedVersion?.trim() ?? ''
  let version = pkgVersion
  if (stamped !== '') {
    if (!RELEASE_RE.test(stamped) || !coreFitsU64(stamped)) {
      throw new Error(
        `HEW_RELEASE_VERSION must look like 1.5.0 or 1.5.0-pre.2 (got ${JSON.stringify(stamped)}).`,
      )
    }
    version = stamped
  } else if (derived !== '') {
    if (!DERIVED_RE.test(derived) || !labelOk(derived)) {
      throw new Error(
        `HEW_DERIVED_VERSION must be a derived version such as 1.6.0-dev.29.gf21768dd ` +
          `or 1.6.0-pre.4.dev.1.gf21768dd (got ${JSON.stringify(derived)}).`,
      )
    }
    version = derived
  }
  const sha = betaSha?.trim() ?? ''
  if (sha === '') return { version, beta: false }
  if (!SHA_RE.test(sha)) {
    throw new Error(
      `HEW_BETA_SHA must contain only letters, digits and hyphens (got ${JSON.stringify(sha)}); ` +
        'it is checked as build metadata, so no dot, space or other character is allowed.',
    )
  }
  return { version, beta: true }
}
