/**
 * Shop-boot locale seed for the length-unit format (design_handoff_shop_mode/
 * README.md "Decisions": "Default from locale (US/LR/MM -> Architectural,
 * else Meters), overridable, persisted per device").
 *
 * `settings/units.ts` is shared with the full desktop editor and its own
 * default is (and must stay) plain Meters regardless of locale — that
 * module's behavior is byte-identical whether Shop Mode exists or not. This
 * file is the ONE place that reaches in and, ONCE, ON SHOP MODE'S OWN BOOT
 * ONLY, writes an Architectural seed for a phone whose locale implies
 * imperial and that has never had a unit format persisted before (checked
 * via `hasPersistedLengthUnit()` — never overwrites an explicit choice, the
 * editor's own default, OR an earlier seed). Every other locale is left
 * alone: units.ts's own 'm' default already matches what the design wants
 * for them, so there's nothing to seed.
 */
import { hasPersistedLengthUnit, setLengthUnit } from '../settings/units'
import { lengthFormatForLocale } from '../units/localeUnit'

export { regionFromLocale } from '../units/localeUnit'

/** True when this browser profile / app data dir already holds any Hew
 *  setting or state (theme, recents, debug mode, …) — i.e. this is an
 *  upgrade, not a first launch. Storage failures read as "existing" so a
 *  seed never fires blind. */
function hasOtherHewState(): boolean {
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i)
      if (key !== null && key.startsWith('hew')) return true
    }
    return false
  } catch {
    return true
  }
}

/**
 * Seed the length format once, on first boot, if (a) this device has never
 * had a length format persisted, and (b) `locale` resolves to a region with
 * a known everyday unit: Architectural for US/LR/MM, Millimeters for JP. A
 * no-op in every other case — including every later call, once the first
 * seed (or any explicit user choice) has persisted something. Called from
 * Shop Mode's boot and from the editor's main-window entry (main.tsx).
 * `locale` defaults to `navigator.language`; parameterized so this stays a
 * pure, unit-testable function rather than reading `navigator` directly
 * in the common case.
 */
export function seedLocaleLengthUnit(locale: string | undefined = typeof navigator === 'undefined' ? undefined : navigator.language): void {
  if (hasPersistedLengthUnit()) return
  // An existing install that simply never changed units has been living
  // with Meters; only a profile with no Hew state at all is a first boot.
  if (hasOtherHewState()) return
  const format = lengthFormatForLocale(locale)
  if (format !== null) setLengthUnit(format)
}
