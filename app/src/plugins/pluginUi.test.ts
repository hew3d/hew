// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The seam a window draws plugin menus through: one object over the
 * contributions store, the toolbar settings and the host's action runner.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createContributionStore, type ContributionStore } from './contributionStore'
import { whenContextFrom, type WhenAppState } from './contributionView'
import { createPluginUi } from './pluginUi'
import { setToolbarShown } from './pluginUiState'

const ID = 'com.example.menus'

const app = (over: Partial<WhenAppState> = {}): WhenAppState => ({
  platform: 'web',
  selectionMirror: '[]',
  sessionStack: [],
  inContext: [],
  activeTool: 'select',
  documentSaved: true,
  ...over,
})

function publish(store: ContributionStore): void {
  store.publish({
    names: new Map([[ID, 'Menus']]),
    plugins: [
      {
        id: ID,
        state: 'enabled',
        blocked: null,
        icons: new Map(),
        manifest: {
          id: ID,
          name: 'Menus',
          version: '1.0.0',
          contributes: {
            actions: [{ id: 'mark', label: 'Mark', command: 'mark', when: 'selection.count == 1' }],
            toolbars: [{ id: 'main', label: 'Bar', items: ['mark'] }],
            menus: { tools: ['mark'] },
          },
        },
      },
    ],
  })
}

describe('the plugin UI of a window', () => {
  beforeEach(() => localStorage.clear())

  function make() {
    const store = createContributionStore()
    const runAction = vi.fn(async () => 'ran' as const)
    const ui = createPluginUi({ store, host: { runAction } })
    return { store, runAction, ui }
  }

  it('gives a new revision for each change to the store or a toolbar setting, and the same one otherwise', () => {
    const { store, ui } = make()
    const changed = vi.fn()
    const stop = ui.subscribe(changed)
    const first = ui.revision()
    expect(ui.revision()).toBe(first)
    publish(store)
    expect(changed).toHaveBeenCalledTimes(1)
    const second = ui.revision()
    expect(second).not.toBe(first)
    ui.setToolbarShown(`${ID}/main`, false)
    expect(changed).toHaveBeenCalledTimes(2)
    expect(ui.revision()).not.toBe(second)
    stop()
    setToolbarShown(ID, 'main', true)
    expect(changed).toHaveBeenCalledTimes(2)
  })

  it("views the store from the app's state, with each toolbar's setting", () => {
    const { store, ui } = make()
    publish(store)
    const view = ui.view({ app: app(), locale: 'en', theme: 'light' })
    expect(view.roots.tools).toMatchObject([{ kind: 'item', label: 'Mark', enabled: false }])
    expect(view.toolbars).toMatchObject([{ key: `${ID}/main`, shown: true }])
    ui.setToolbarShown(`${ID}/main`, false)
    const next = ui.view({ app: app({ selectionMirror: '[{"kind":"object","id":"7"}]' }), locale: 'en', theme: 'light' })
    expect(next.roots.tools).toMatchObject([{ enabled: true }])
    expect(next.toolbars).toMatchObject([{ shown: false }])
  })

  it("runs a clicked item with the `when` context of the app's state at the click", async () => {
    const { store, ui, runAction } = make()
    publish(store)
    const state = app({ selectionMirror: '[{"kind":"object","id":"7"}]' })
    expect(await ui.run(`plugin:${ID}:mark`, state)).toBe('ran')
    expect(runAction).toHaveBeenCalledWith(ID, 'mark', whenContextFrom(state))
  })

  it('runs nothing for an id that is not an action', async () => {
    const { ui, runAction } = make()
    for (const id of ['edit-group', `plugin:${ID}:tool:pick`, `plugin-toolbar:${ID}/main`, 'plugin:']) {
      expect(await ui.run(id, app()), id).toBe('disabled')
    }
    expect(runAction).not.toHaveBeenCalled()
  })

  it("badges a plugin's history entries with its name", () => {
    const { store, ui } = make()
    publish(store)
    expect(ui.originBadge(`plugin:${ID}`, 'en')?.text).toBe('Menus')
    expect(ui.originBadge('live:3', 'en')).toBeNull()
  })
})
