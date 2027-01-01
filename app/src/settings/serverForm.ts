/**
 * useServerSettingForm — the state machine behind the server block
 * (`page/serverBlock.tsx`), in the Settings page and in the Mac window:
 *
 *   - the persisted setting comes from `settings/server.ts` (Rust-held);
 *   - the pane edits a DRAFT: the mode radio persists immediately when it
 *     is *cloud* (nothing to validate), while *self-hosted* only persists
 *     once the origin field commits (blur / Enter) and passes Rust's
 *     validation — an empty or half-typed address stays a draft with the
 *     error shown inline, and the persisted mode stays whatever it was;
 *   - *Test connection* commits the draft first (the Rust probe reads the
 *     PERSISTED setting), then calls `relay_identity` and reports the
 *     answer or the specific failure;
 *   - a field still uncommitted when the form goes away (Settings closing)
 *     is committed as on blur, and an invalid one is discarded.
 *
 * Every relay request still happens in Rust; this hook only moves the
 * setting and words the results.
 */

import { t } from '@lingui/core/macro'
import { useCallback, useEffect, useRef, useState } from 'react'
import { formatNumber } from '../i18n/format'
import { RelayError, relayIdentity, toRelayError, type RelayIdentity } from '../io/relayClient'
import {
  CLOUD_ORIGIN,
  DEFAULT_SERVER_SETTING,
  getServerSetting,
  serverSettingAvailable,
  setServerSetting,
  subscribe,
  type ServerMode,
  type ServerSetting,
} from './server'

export type TestState =
  | { kind: 'idle' }
  | { kind: 'testing' }
  | { kind: 'ok'; identity: RelayIdentity }
  | { kind: 'fail'; message: string }

export interface ServerSettingForm {
  /** False in the browser build — the pane renders its read-only note. */
  available: boolean
  /** The draft being edited (mirrors the persisted value until touched). */
  draft: ServerSetting
  /** Inline validation/persist error for the origin/key fields. */
  error: string | null
  test: TestState
  /** False while a test runs and, in Self-hosted, while the address is empty
   *  or not a bare http(s) origin. */
  canTest: boolean
  setMode: (mode: ServerMode) => void
  setOriginDraft: (origin: string) => void
  setUploadKeyDraft: (key: string) => void
  /** Persist the current draft (origin/key blur, Enter). Resolves to
   *  whether it was accepted. */
  commit: () => Promise<boolean>
  testConnection: () => Promise<void>
}

/** Whether `input` reads as a server origin, by the shell's rules
 *  (`canonical_origin`), which have the last word on commit. */
export function isPlausibleOrigin(input: string): boolean {
  try {
    const url = new URL(input.trim())
    return (
      (url.protocol === 'https:' || url.protocol === 'http:') &&
      url.hostname !== '' &&
      url.username === '' &&
      url.password === '' &&
      url.search === '' &&
      url.hash === '' &&
      url.pathname === '/'
    )
  } catch {
    return false
  }
}

/** Words a failed `relay_identity` for the pane. */
export function describeTestFailure(err: unknown, origin: string): string {
  const e = err instanceof RelayError ? err : toRelayError(err)
  const host = (() => {
    try {
      return new URL(origin).host
    } catch {
      return origin
    }
  })()
  switch (e.kind) {
    case 'unreachable':
      return t`Could not reach ${host} — check the address, your connection, and that the server is up.`
    case 'tls':
      return t`Reachable, but the server's certificate isn't trusted by this computer — install its certificate authority in the system keychain.`
    case 'notARelay':
      return t`Reachable, but ${host} isn't serving a Hew relay at /relay/.`
    case 'unauthorized':
      return t`The server rejected the upload key.`
    case 'status':
      const status = e.status ?? '?'
      return t`Unexpected answer from ${host} (status ${status}).`
    case 'invalidOrigin':
    case 'io':
    case 'full':
    case 'tooLarge':
      return e.message
  }
}

/** Words a successful probe for the pane. */
export function describeIdentity(identity: RelayIdentity): string {
  const maxMb = formatNumber(Math.floor(identity.maxBytes / (1024 * 1024)))
  const ttlMin = formatNumber(Math.round(identity.ttlMs / 60_000))
  const cap = t`${maxMb} MB max`
  const ttl = t`${ttlMin} min TTL`
  const auth = identity.auth === 'bearer' ? t`upload key required` : t`open uploads`
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- service name and contract version are identifiers, joined with separators
  return `${identity.service} v${identity.contract} · ${cap} · ${ttl} · ${auth}`
}

export function useServerSettingForm(): ServerSettingForm {
  const available = serverSettingAvailable()
  const [draft, setDraft] = useState<ServerSetting>(DEFAULT_SERVER_SETTING)
  const [error, setError] = useState<string | null>(null)
  const [test, setTest] = useState<TestState>({ kind: 'idle' })
  // The latest draft, readable from event handlers without a stale
  // closure — `setMode` builds its next value from it OUTSIDE the state
  // updater (React double-invokes updaters under StrictMode, so an
  // `invoke` from inside one would fire twice).
  const draftRef = useRef(draft)
  draftRef.current = draft
  // Whether a field was edited since the draft was last sent or loaded.
  const dirty = useRef(false)
  // Several persists can be in flight at once (a blur-commit racing a radio
  // click). Two guards: they are QUEUED so Rust receives them strictly in
  // the order the user acted (the last one issued is the one that ends up
  // on disk), and only the LATEST one is allowed to write its answer back
  // into the draft, so an older write can never revert what the user did
  // afterwards.
  const persistGen = useRef(0)
  const persistQueue = useRef<Promise<unknown>>(Promise.resolve())

  // Load once, then follow external changes (the other window).
  useEffect(() => {
    if (!available) return
    let cancelled = false
    const refresh = (): void => {
      getServerSetting()
        .then((s) => {
          if (cancelled) return
          dirty.current = false
          setDraft(s)
        })
        .catch(() => {
          /* leave the draft as is */
        })
    }
    refresh()
    const unsubscribe = subscribe(refresh)
    return () => {
      cancelled = true
      unsubscribe()
    }
  }, [available])

  const persist = useCallback(
    async (next: ServerSetting): Promise<boolean> => {
      const gen = ++persistGen.current
      dirty.current = false
      const run = persistQueue.current.then(() => setServerSetting(next))
      persistQueue.current = run.catch(() => undefined)
      try {
        const saved = await run
        if (gen === persistGen.current) {
          setDraft(saved)
          setError(null)
        }
        return true
      } catch (err) {
        if (gen === persistGen.current) setError(toRelayError(err).message)
        return false
      }
    },
    [],
  )

  const setMode = useCallback(
    (mode: ServerMode) => {
      setTest({ kind: 'idle' })
      const d = draftRef.current
      // The stored default origin IS the cloud origin; a fresh self-hosted
      // draft should start empty, not pre-filled with app.hew3d.com.
      const origin = mode === 'self-hosted' && d.origin === CLOUD_ORIGIN ? '' : d.origin
      const next = { ...d, mode, origin }
      setDraft(next)
      // Cloud needs no validation — persist right away. Self-hosted waits
      // for the origin to commit (it may be empty right now).
      if (mode === 'cloud') void persist(next)
      else setError(null)
    },
    [persist],
  )

  const setOriginDraft = useCallback((origin: string) => {
    setTest({ kind: 'idle' })
    dirty.current = true
    setDraft((d) => ({ ...d, origin }))
  }, [])

  const setUploadKeyDraft = useCallback((uploadKey: string) => {
    setTest({ kind: 'idle' })
    dirty.current = true
    setDraft((d) => ({ ...d, uploadKey }))
  }, [])

  const commit = useCallback(async (): Promise<boolean> => {
    if (!available) return false
    return persist(draft)
  }, [available, draft, persist])

  // An edit the fields never committed; a refused one is simply dropped.
  useEffect(
    () => () => {
      if (dirty.current) void persist(draftRef.current)
    },
    [persist],
  )

  const testConnection = useCallback(async () => {
    if (!available) return
    setTest({ kind: 'testing' })
    const ok = await persist(draft)
    if (!ok) {
      setTest({ kind: 'idle' })
      return
    }
    try {
      const identity = await relayIdentity()
      if (identity.keyAccepted === false) {
        setTest({ kind: 'fail', message: t`Reachable, but the server rejected the upload key.` })
        return
      }
      if (identity.auth === 'bearer' && draft.mode === 'self-hosted' && draft.uploadKey.trim() === '') {
        setTest({ kind: 'fail', message: t`Reachable, but this server requires an upload key — enter the one its admin gave you.` })
        return
      }
      setTest({ kind: 'ok', identity })
    } catch (err) {
      setTest({ kind: 'fail', message: describeTestFailure(err, draft.mode === 'cloud' ? DEFAULT_SERVER_SETTING.origin : draft.origin) })
    }
  }, [available, draft, persist])

  const canTest = test.kind !== 'testing' && (draft.mode === 'cloud' || isPlausibleOrigin(draft.origin))

  return { available, draft, error, test, canTest, setMode, setOriginDraft, setUploadKeyDraft, commit, testConnection }
}
