/**
 * The server block: which server Open on Phone talks to. State and rules are
 * `useServerSettingForm`'s. On the web there is nothing to set, only the note.
 */

import { useState, type KeyboardEvent } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import { isComposingKey } from '../../input/keyboard'
import { CLOUD_ORIGIN } from '../server'
import { describeIdentity, useServerSettingForm } from '../serverForm'
import type { BlockProps } from './blocks'
import { Button, Card, Dropdown, Expander, MessageBar, PasswordBox, Row, TextBox } from './primitives'

export function ServerBlock({ id }: BlockProps) {
  const { t } = useLingui()
  const form = useServerSettingForm()
  const [expanded, setExpanded] = useState(true)

  if (!form.available) {
    return (
      <div className="hws-stack" id={id}>
        <Card
          icon="server"
          title={t`Server`}
          description={
            <Trans>
              In the browser, Hew talks to the server it was loaded from — there is nothing to configure here.
              The desktop app can be pointed at a self-hosted server under Settings ▸ Server.
            </Trans>
          }
          control={
            <span className="hws-mono" data-testid="settings-server-readonly">
              {window.location.origin}
            </span>
          }
        />
      </div>
    )
  }

  const cloudHost = CLOUD_ORIGIN.replace(/^https:\/\//, '')
  const selfHosted = form.draft.mode === 'self-hosted'
  const testing = form.test.kind === 'testing'
  const reachableHost = form.test.kind === 'ok' ? new URL(form.test.identity.origin).host : ''
  const reachableDetails = form.test.kind === 'ok' ? describeIdentity(form.test.identity) : ''
  const commitOnEnter = (e: KeyboardEvent<HTMLInputElement>): void => {
    if (isComposingKey(e)) return
    if (e.key === 'Enter') {
      e.preventDefault()
      void form.commit()
    }
  }

  return (
    <div className="hws-stack" id={id}>
      <Card
        icon="cloud"
        title={t`Server`}
        titleId="settings-server-mode-label"
        control={
          <Dropdown
            id="settings-server-mode"
            part="server"
            labelledBy="settings-server-mode-label"
            value={form.draft.mode}
            options={[
              { value: 'cloud', label: t`Hew cloud (${cloudHost})` },
              { value: 'self-hosted', label: t`Self-hosted` },
            ]}
            onChange={(v) => form.setMode(v === 'self-hosted' ? 'self-hosted' : 'cloud')}
          />
        }
      />
      {selfHosted && (
        <Expander
          icon="server"
          title={t`Self-hosted`}
          titleId="settings-server-self-hosted-label"
          open={expanded}
          onToggle={setExpanded}
        >
          <Row
            className="hws-sub"
            title={t`Address`}
            titleId="settings-server-origin-label"
            control={
              <TextBox
                id="settings-server-origin"
                data-settings-part="address"
                type="url"
                inputMode="url"
                dir="ltr"
                aria-labelledby="settings-server-origin-label"
                aria-invalid={form.error !== null}
                placeholder="https://hew.example.org"
                value={form.draft.origin === CLOUD_ORIGIN ? '' : form.draft.origin}
                onChange={(e) => form.setOriginDraft(e.target.value)}
                onBlur={() => void form.commit()}
                onKeyDown={commitOnEnter}
              />
            }
          />
          <Row
            className="hws-sub"
            title={t`Upload key`}
            titleId="settings-server-upload-key-label"
            description={
              <Trans>
                Only needed if the server's admin set one. Stored on this computer in plain text and only ever sent
                to the address above — never to the Hew cloud.
              </Trans>
            }
            control={
              <PasswordBox
                id="settings-server-upload-key"
                data-settings-part="upload-key"
                aria-labelledby="settings-server-upload-key-label"
                placeholder={t`none`}
                value={form.draft.uploadKey}
                onChange={(e) => form.setUploadKeyDraft(e.target.value)}
                onBlur={() => void form.commit()}
                onKeyDown={commitOnEnter}
              />
            }
          />
        </Expander>
      )}
      {form.error !== null && (
        <MessageBar tone="error" data-testid="settings-server-error">
          {form.error}
        </MessageBar>
      )}
      <Card
        icon="check"
        title={t`Test connection`}
        control={
          <Button data-settings-part="test-connection" disabled={!form.canTest} onClick={() => void form.testConnection()}>
            {testing ? t`Testing…` : t`Test connection`}
          </Button>
        }
      />
      {form.test.kind === 'ok' && (
        <MessageBar tone="ok" data-testid="settings-server-test-ok">
          <Trans>Reachable: {reachableHost} — {reachableDetails}</Trans>
        </MessageBar>
      )}
      {form.test.kind === 'fail' && (
        <MessageBar tone="error" data-testid="settings-server-test-fail">
          {form.test.message}
        </MessageBar>
      )}
      <p className="hws-intro">
        <Trans>
          A self-hosted server must serve the Hew web app too — the QR code points your phone at it — with the relay
          under <code>/relay/</code> (see the self-hosting guide). If it uses a certificate from your own authority,
          trust that authority on this computer and on the phone. Over plain <code>http://</code> the phone's in-app
          scanner can't open the camera; scan with the camera app instead.
        </Trans>
      </p>
    </div>
  )
}
