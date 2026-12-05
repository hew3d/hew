/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * What the view of contributions draws once it reaches a shared component:
 * the `context` menu root has no menu of its own and shows in the dock.
 */

import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ContextualDock } from '../panels/ContextualDock'
import { viewContributions, whenContextFrom } from './contributionView'

const ID = 'com.example.menus'

describe('the context root', () => {
  it('renders in the contextual dock, with the plugin name beside it', () => {
    const view = viewContributions(
      {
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
              contributes: { actions: [{ id: 'only', label: 'Context only', command: 'read' }], menus: { context: ['only'] } },
            },
          },
        ],
      },
      {
        when: whenContextFrom({ platform: 'web', selectionMirror: '[]', sessionStack: [], inContext: [], activeTool: 'Select', documentSaved: true }),
        locale: 'en',
        theme: 'light',
        toolbarShown: () => true,
      },
    )
    const onRun = vi.fn()
    render(<ContextualDock selectedIds={[{ kind: 'object', id: 1n }]} onRun={onRun} extraVerbs={view.dockVerbs.map((i) => ({ ...i, note: i.pluginName }))} />)
    const chip = screen.getByRole('button', { name: /context only/i })
    expect(chip).toHaveTextContent('Menus')
    fireEvent.click(chip)
    expect(onRun).toHaveBeenCalledWith(`plugin:${ID}:only`)
  })
})
