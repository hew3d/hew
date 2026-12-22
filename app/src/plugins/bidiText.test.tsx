import { beforeEach, describe, expect, it } from 'vitest'
import { render } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { ConsentSheet } from './ConsentSheet'
import { PathText } from './pathText'
import type { ConsentPayload } from './types'

// Plugin-supplied text that begins in Arabic and ends in English punctuation:
// in a right-to-left UI the final period must stay at the end of the English
// run, so each value is isolated in a <bdi>.
const rtlName = '\u0627\u0644\u0639\u0631\u0628\u064a\u0629 Parts Lister.'
const rtlPermission = '\u0627\u0644\u0648\u0635\u0648\u0644 Connect to api.example.com.'

const consent: ConsentPayload = {
  id: 'com.example.rtl',
  name: rtlName,
  version: '1.0.0',
  permissions: [{ name: 'network:api.example.com', text: rtlPermission }],
  optional: [],
  warnings: [],
  on_startup: false,
  activation_reason: null,
  signer: null,
  unsigned: true,
  source: { kind: 'file', name: 'parts.hewplugin' },
  replaces: null,
  update: null,
}

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

describe('plugin-supplied text is isolated for bidi', () => {
  it('wraps a permission fallback in bdi on the consent sheet', () => {
    render(<ConsentSheet consent={consent} onInstall={() => {}} onCancel={() => {}} />)
    const line = document.querySelector<HTMLElement>('[data-permission="network:api.example.com"]')
    expect(line?.querySelector('bdi')?.textContent).toBe(rtlPermission)
  })

  it('wraps a path value in bdi', () => {
    const { container } = render(<PathText label="Plugin" value={rtlName} />)
    expect(container.querySelector('code bdi')?.textContent).toBe(rtlName)
  })
})
