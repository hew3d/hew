// The `#settings` hash (D38).
import { describe, expect, it } from 'vitest'
import { isAboutWindowRoute, isSettingsWindowRoute } from './settingsRoute'

describe('the #settings route', () => {
  it.each([
    ['the macOS desktop', '#settings', true, true, true],
    ['the web in a browser on a Mac', '#settings', false, true, false],
    ['the web elsewhere', '#settings', false, false, false],
    ['the Windows or Linux desktop', '#settings', true, false, false],
    ['the macOS desktop with another hash', '#library', true, true, false],
  ])('on %s', (_n, hash, desktop, mac, expected) => {
    expect(isSettingsWindowRoute(hash, desktop, mac)).toBe(expected)
  })
})

describe('the #about route', () => {
  it.each([
    ['the macOS desktop', '#about', true, true, true],
    ['the web in a browser on a Mac', '#about', false, true, false],
    ['the web elsewhere', '#about', false, false, false],
    ['the Windows or Linux desktop', '#about', true, false, false],
    ['the macOS desktop with another hash', '#settings', true, true, false],
  ])('on %s', (_n, hash, desktop, mac, expected) => {
    expect(isAboutWindowRoute(hash, desktop, mac)).toBe(expected)
  })
})
