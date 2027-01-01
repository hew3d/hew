// Every command the Keyboard shortcuts page lists has a category (D33), on
// desktop and on the web.

import { describe, expect, it, vi } from 'vitest'

const env = vi.hoisted(() => ({ desktop: true }))

vi.mock('../io/fileHost', async (original) => ({
  ...(await original<typeof import('../io/fileHost')>()),
  get isTauri() {
    return env.desktop
  },
}))

import { CATEGORY_COMMANDS, SHORTCUT_CATEGORIES, categoryOf } from './shortcutCategories'
import { listedCommands } from './shortcuts'

const resolve = (d: { message?: string; id?: string }) => d.message ?? d.id ?? ''

describe('shortcut categories', () => {
  it('has the nine categories in order', () => {
    expect(SHORTCUT_CATEGORIES.map((c) => c.id)).toEqual([
      'draw', 'modify', 'inspect', 'camera', 'file', 'edit', 'view', 'window', 'help',
    ])
  })

  it('puts no command in two categories', () => {
    const all = SHORTCUT_CATEGORIES.flatMap((c) => CATEGORY_COMMANDS[c.id])
    expect(all.filter((id, i) => all.indexOf(id) !== i)).toEqual([])
  })

  it.each([true, false])('gives every listed command a category (desktop: %s)', (desktop) => {
    env.desktop = desktop
    const listed = listedCommands(resolve)
    expect(listed.length).toBeGreaterThan(100)
    expect(listed.filter((e) => categoryOf(e.id) === undefined).map((e) => e.id)).toEqual([])
  })

  it('lists Close Window on desktop only', () => {
    env.desktop = true
    expect(listedCommands(resolve).map((e) => e.id)).toContain('close')
    env.desktop = false
    expect(listedCommands(resolve).map((e) => e.id)).not.toContain('close')
    expect(listedCommands(resolve).map((e) => e.id)).toContain('open-palette')
  })
})
