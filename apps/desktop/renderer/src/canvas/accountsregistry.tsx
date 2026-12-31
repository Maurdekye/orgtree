/** Account management belongs to each provider; usage belongs to Usage. */
import { useCallback, useEffect, useRef, useState } from 'react'
import { req } from '../api'
import { useIsWindowsHost } from '../hostos'
import { useAppValue } from '../appfeed'
import { accountTint } from '../accounttint'
import { accountDisplayId, accountIdentity } from '../accountidentity'
import { THEMES } from '../themes'
import { pickFolder } from '../picker'
import { ProviderSignIn } from './accounts'
import { MUSE_COLOR } from './shared'
import { PinFrame } from './modalpin'
import { SetToggle } from './settingskit'
import type { LoginProvider } from '../../../../../packages/contracts'
import type { ToastFn } from '../types'

export type AccountProvider = 'claude' | 'openai' | 'google' | 'muse'
type AccountRow = {
  id: string; provider: string; label: string; name?: string; ambient?: boolean
  credential: { kind: string; path?: string; default_config?: boolean }
  /** 'apikey' = a metered API-key account (absent = subscription) */
  mode?: string; enabled?: boolean
  identity: Record<string, string>; tint_ordinal: number; origin_org?: string
  standing: { auth: string; state?: string }
  bound: { org: string; node: string; state: string }[]
  /** Which agents use the account is not shown to this computer: a hosting engine sends a remote
   *  member `bound: []` with this (engine remote_access/shown.rs), and a row that came without
   *  the list at all is read the same way. An empty `bound` then says nothing about its use. */
  bound_hidden?: boolean
}

const isRecord = (value: unknown): value is Record<string, unknown> => !!value && typeof value === 'object' && !Array.isArray(value)

/** The rows of an account list, each made whole before anything reads it.
 *
 *  Both inputs of the registry pass here: GET /api/accounts and the pushed `accounts` value. A
 *  row is not trusted to hold every member: a hosting engine takes some away before it answers a
 *  remote member, and an engine of another version may know others. What has no id is no row; a
 *  missing list is empty; a missing member reads as unknown. A row without its list of uses is
 *  marked `bound_hidden`, so nothing takes it for an unused account (report 2026-11-24: a 4.6.9
 *  window on a hosting 4.7.0-alpha.1 failed at `row.bound.length`). */
export function normalizeAccountRows(input: unknown): AccountRow[] {
  if (!Array.isArray(input)) return []
  const rows: AccountRow[] = []
  for (const item of input) {
    if (!isRecord(item) || typeof item.id !== 'string' || !item.id) continue
    const listed = Array.isArray(item.bound)
    const row = { ...item,
      provider: typeof item.provider === 'string' ? item.provider : '',
      label: typeof item.label === 'string' ? item.label : item.id,
      credential: isRecord(item.credential) && typeof item.credential.kind === 'string' ? item.credential : { kind: 'unknown' },
      identity: isRecord(item.identity) ? item.identity : {},
      tint_ordinal: typeof item.tint_ordinal === 'number' ? item.tint_ordinal : 0,
      standing: isRecord(item.standing) && typeof item.standing.auth === 'string' ? item.standing : { auth: 'unknown' },
      bound: listed ? (item.bound as unknown[]).filter(isRecord) : [],
    } as unknown as AccountRow
    if (!listed) row.bound_hidden = true
    rows.push(row)
  }
  return rows
}

const BOUND_HIDDEN = 'Which agents use this account is not shown to this computer'

/** One stored capacity mark, as GET /api/accounts/{id}/marks reports it.
 *  `account` and `source` are what a clear must name; `expected` is the
 *  exact mark the dialog showed, so a mark rewritten since is refused. */
export type MarkEntry = {
  account: string; source: 'registry' | 'legacy-roster'; pool: string
  state: 'active' | 'expired'; until: number; remaining_s: number
  observed_at: number | null; age_s: number | null
  provenance: string; window: string; expected: Record<string, unknown>
  companion?: { pool: string; cleared_with_this: boolean; expected: Record<string, unknown> }
}
type MarkClearResult = {
  result: 'cleared' | 'changed' | 'missing' | 'expired'
  kept?: Record<string, unknown>
}

const POOL_LABELS: Record<string, string> = {
  pooled: 'Haiku/Sonnet/Opus', fable: 'Fable',
  'openai:plan': 'Codex plan', 'openai:reserve': 'Codex reserve',
}
const poolLabel = (pool: string) => POOL_LABELS[pool] ?? pool

/** "2h 10m" — a plain duration for "in …" and "… ago". */
export function spanText(seconds: number): string {
  const s = Math.max(0, Math.round(seconds))
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60)
  if (d) return `${d}d ${h}h`
  if (h) return `${h}h ${m}m`
  return m ? `${m}m` : `${s}s`
}

const provenanceText = (m: MarkEntry) =>
  m.provenance === 'observed' ? 'measured from the provider'
    : m.provenance === 'inferred' ? 'inferred, not measured'
      : 'how it was recorded is not stored'

/** A row may carry marks in the registry (a live `limited` standing) or,
 *  for the default Claude login and old setup-token keys, in the older
 *  account list the standing does not show. Only those rows are read. */
const mayHaveMarks = (row: AccountRow) => row.standing.state === 'limited'
  || (row.provider === 'claude' && (!!row.ambient || row.credential.kind === 'token'))

function AccountMarks({ row, toast }: { row: AccountRow; toast: ToastFn }) {
  const [marks, setMarks] = useState<MarkEntry[]>([])
  const [confirm, setConfirm] = useState<MarkEntry | null>(null)
  const want = mayHaveMarks(row)
  const load = useCallback(async () => {
    if (!want) { setMarks([]); return [] }
    try {
      const data = await req<{ marks?: MarkEntry[] }>(`/api/accounts/${encodeURIComponent(row.id)}/marks`)
      const active = Array.isArray(data?.marks) ? data.marks.filter(m => m.state === 'active') : []
      setMarks(active)
      return active
    } catch { setMarks([]); return [] }
  }, [row.id, want])
  useEffect(() => { void load() }, [load, row.standing.state])
  if (!marks.length) return null
  return <div className="account-marks">
    {marks.map(m => <p key={m.source + m.pool} className="dim account-mark">
      {poolLabel(m.pool)} limited until {new Date(m.until * 1000).toLocaleString()} (in {spanText(m.remaining_s)})
      {' · '}{m.provenance === 'inferred' ? 'inferred' : m.provenance === 'observed' ? 'observed' : 'provenance not recorded'}
      {m.age_s !== null ? ` · recorded ${spanText(m.age_s)} ago` : ''}
      {' '}<button onClick={() => setConfirm(m)}>Clear…</button>
    </p>)}
    {confirm && <ClearMarkDialog row={row} mark={confirm} toast={toast} reload={load}
      close={() => setConfirm(null)} />}
  </div>
}

/** THE DELIBERATE CONFIRMATION. It names the exact account, pool, reset
 *  time and provenance, what else goes with it, and what clearing does NOT
 *  do. The request carries the mark exactly as shown; if it changed in the
 *  meantime nothing is cleared and the dialog shows the new state instead,
 *  asking again. */
export function ClearMarkDialog({ row, mark, toast, reload, close }: {
  row: AccountRow; mark: MarkEntry; toast: ToastFn
  reload: () => Promise<MarkEntry[]>; close: () => void
}) {
  const [shown, setShown] = useState<MarkEntry | null>(mark)
  const [notice, setNotice] = useState('')
  const [reason, setReason] = useState('')
  const [busy, setBusy] = useState(false)
  const who = accountIdentity(accountDisplayId(row), row.identity?.email, row.mode === 'apikey')
  const submit = async () => {
    if (!shown || busy) return
    setBusy(true); setNotice('')
    try {
      const out = await req<MarkClearResult>(
        `/api/accounts/${encodeURIComponent(shown.account)}/marks/clear`, {
          method: 'POST', headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ source: shown.source, pool: shown.pool, expected: shown.expected,
            ...(shown.companion ? { companion_expected: shown.companion.expected } : {}),
            reason: reason.trim() }) })
      if (out.result === 'cleared') {
        toast([`${who}: ${poolLabel(shown.pool)} mark cleared. Frozen agents still need to be resumed.`])
        await reload()
        close()
        return
      }
      const fresh = (await reload()).find(m => m.source === shown.source && m.pool === shown.pool) ?? null
      setShown(fresh)
      setNotice(fresh
        ? 'This mark changed since you opened this dialog. Nothing was cleared. Check the new details and confirm again.'
        : 'This mark is no longer active. Nothing was cleared.')
    } catch (e) { setNotice(e instanceof Error ? e.message : 'Could not clear the mark') }
    finally { setBusy(false) }
  }
  const companion = shown?.companion
  return <PinFrame kind="clear-account-mark" title="Clear capacity mark" panel="settings clear-mark-dialog"
    close={close} onEsc={close} pinnable={false} dialogLabel="Clear capacity mark">
    <h3>Clear capacity mark</h3>
    {notice && <p className="clear-mark-notice" role="status">{notice}</p>}
    {shown && <>
      <dl className="clear-mark-details">
        <dt>Account</dt><dd>{who}</dd>
        <dt>Pool</dt><dd>{poolLabel(shown.pool)}</dd>
        <dt>Limited until</dt><dd>{new Date(shown.until * 1000).toLocaleString()} (in {spanText(shown.remaining_s)})</dd>
        <dt>Recorded</dt><dd>{provenanceText(shown)}{shown.age_s !== null ? `, ${spanText(shown.age_s)} ago` : ''}</dd>
        <dt>Stored in</dt><dd>{shown.source === 'registry' ? 'account list' : 'older account list (default Claude login)'}</dd>
      </dl>
      {companion && (companion.cleared_with_this
        ? <p>This also clears the inferred Fable mark that was added with it (same reset time).</p>
        : <p>The Fable mark on this account stays; it was recorded separately.</p>)}
      {shown.source === 'legacy-roster' && shown.pool === 'pooled'
        && <p>Any Fable mark on this account stays; clear it separately if needed.</p>}
      <p className="clear-mark-warning">Clearing does not add capacity. If the provider still refuses, the account is marked again. Frozen agents stay frozen until you resume them.</p>
      <label>Reason (optional, kept in the audit record)
        <input value={reason} maxLength={500} onChange={e => setReason(e.target.value)} /></label>
    </>}
    <div className="dialog-actions">
      {shown && <button onClick={close} disabled={busy}>Cancel</button>}
      {shown && <button className="danger" disabled={busy} onClick={() => { void submit() }}>
        Clear {poolLabel(shown.pool)} mark on {accountDisplayId(row)}</button>}
    </div>
  </PinFrame>
}
const LABELS: Record<AccountProvider, string> = { claude: 'Claude', openai: 'Codex', google: 'Antigravity',
  muse: 'Muse' }
const ANTIGRAVITY_ACCOUNT_PROFILE_ISSUE =
  'https://github.com/google-antigravity/antigravity-cli/issues/381'
const MIN_AGY_MULTI_ACCOUNT_VERSION: readonly [number, number, number] = [1, 5, 30]

/** Antigravity CLI >= 1.5.30 supports isolated file-based secondary accounts
 *  (probe 2026-12-14). Unknown or older versions keep the measured one-sign-in
 *  notice and API-key-only flow. */
export function agyMultiAccountSupported(version?: string | null): boolean {
  if (!version) return false
  const parts = version.split(/[^0-9]+/).filter(Boolean).slice(0, 3).map(Number)
  if (parts.length < 3 || parts.some(n => !Number.isFinite(n))) return false
  const [a, b, c] = parts
  const [ma, mb, mc] = MIN_AGY_MULTI_ACCOUNT_VERSION
  return a > ma || (a === ma && (b > mb || (b === mb && c >= mc)))
}
/** The measured limit (docket antigravity-multi-account-support-via-isolated-p,
 *  two user-approved probes on Antigravity CLI 1.3.5, 2026-10-16): AGY keeps
 *  its sign-in in the Windows Credential Manager under one fixed entry, so a
 *  separate profile folder still reads the default sign-in. No second
 *  subscription sign-in is offered: signing in again would REPLACE the
 *  default one. The engine refuses any such row whose sign-in is not its own. */
const ANTIGRAVITY_ONE_SIGNIN = [
  'Antigravity keeps one Google sign-in per Windows user, in the Windows Credential Manager. '
    + 'A separate profile folder still uses that same sign-in (measured on Antigravity CLI 1.3.5), '
    + 'so a second Google account cannot run beside your default one.',
  'Signing in to Antigravity again would replace your default Antigravity sign-in for every agent. '
    + 'For a second Antigravity account, use an API key below.',
]
const ANTIGRAVITY_ONE_SIGNIN_NON_WINDOWS = [
  'Orgtree currently allows one Antigravity Google subscription sign-in per user. '
    + 'Depending on the platform and Antigravity CLI version, sign-in storage is shared outside the profile folder '
    + 'or falls back to a single user token file without profile isolation, so a second Google account cannot run beside your default one.',
  'Signing in to Antigravity again would replace your default Antigravity sign-in for every agent. '
    + 'For a second Antigravity account, use an API key below.',
]
const ANTIGRAVITY_ONE_SIGNIN_ROW = 'Antigravity keeps one Google sign-in per Windows user: this account runs '
  + 'only when Antigravity confirms it is signed in separately from your default account.'
const ANTIGRAVITY_ONE_SIGNIN_ROW_NON_WINDOWS = 'Orgtree allows one default Antigravity Google sign-in per user: '
  + 'this account runs only when Antigravity confirms it is signed in separately from your default account.'
const COLORS: Record<AccountProvider, string> = {
  claude: THEMES.claude.accent, openai: THEMES.codex.accent, google: THEMES.antigravity.accent,
  // Muse's provider color (styles.css --prov-muse): no visual theme of its own
  muse: MUSE_COLOR,
}

export function useAccountRegistry() {
  const [rows, setRows] = useState<AccountRow[]>([])
  const [error, setError] = useState<string | null>(null)
  const serial = useRef(0)
  const pushed = useAppValue<{ accounts: AccountRow[] }>('accounts')
  useEffect(() => {
    if (!pushed) return
    serial.current++
    if (Array.isArray(pushed.accounts)) { setRows(normalizeAccountRows(pushed.accounts)); setError(null) }
    else setError('the backend answered without an account list')
  }, [pushed])
  const reload = useCallback(async () => {
    const request = ++serial.current
    try {
      const data = await req<{ accounts: AccountRow[] }>('/api/accounts')
      if (!Array.isArray(data?.accounts)) throw new Error('the backend answered without an account list')
      if (request === serial.current) { setRows(normalizeAccountRows(data.accounts)); setError(null) }
    } catch (e) {
      if (request === serial.current) setError(e instanceof Error ? e.message : 'request failed')
    }
  }, [])
  useEffect(() => { void reload(); return () => { serial.current++ } }, [reload])
  return { rows, error, reload }
}
export type AccountRegistry = ReturnType<typeof useAccountRegistry>

/** The provider's own sign-in (`default`): the CLI's login, with or without
 *  a registry row. Its checkbox is the provider's native-subscription switch. */
export type NativeLogin = {
  installed: boolean
  connected?: boolean | null
  email?: string | null
  /** undefined: the engine has no such switch (no checkbox) */
  active?: boolean
  busy: boolean
  onActive: (active: boolean) => void
  onRefresh?: () => void
}

/** EVERY ACCOUNT HAS ITS OWN ACTIVE CHECKBOX (user 2026-10-06): the native
 *  subscription and each secondary account. An inactive account serves no
 *  new turn; a running turn finishes, and its agents' mail waits until it is
 *  active again or they move to another account. */
function ActiveBox({ active, disabled, who, onChange }: {
  active: boolean; disabled: boolean; who: string; onChange: (active: boolean) => void
}) {
  return <SetToggle label={`${who} active`} labelContent="Active" checked={active} disabled={disabled}
    onChange={onChange} title={active
    ? 'Active: serves turns. Clear it and this account serves no new turns.'
    : 'Inactive: serves no new turns. Check it to use this account again.'} />
}

const signInText = (auth: string | undefined) => auth === 'authenticated' ? 'Signed in'
  : auth === 'unauthenticated' ? 'Sign-in required' : 'Sign-in not verified'

const INACTIVE_NOTE = 'Inactive: its agents wait until it is active again or they move to another account.'

export function AccountRegistrySection({ provider, registry, toast, native, cliVersion }: {
  provider: AccountProvider; registry: AccountRegistry; toast: ToastFn; native?: NativeLogin; cliVersion?: string | null
}) {
  const windowsHost = useIsWindowsHost()
  const agyMulti = provider === 'google' && agyMultiAccountSupported(cliVersion)
  const [busy, setBusy] = useState<string | null>(null)
  const setActive = async (row: AccountRow, active: boolean) => {
    setBusy(row.id)
    try {
      await req(`/api/accounts/${encodeURIComponent(row.id)}/enabled`, {
        method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ enabled: active }) })
      await registry.reload()
    } catch (e) { toast([e instanceof Error ? e.message : 'Could not change the account']) }
    finally { setBusy(null) }
  }
  const refresh = async (row: AccountRow) => {
    setBusy(row.id)
    try {
      const result = await req<{ auth: string }>(`/api/accounts/${row.id}/identity`)
      toast([`${accountIdentity(accountDisplayId(row), row.identity?.email, row.mode === 'apikey')}: ${result.auth}`])
      await registry.reload()
    } catch (e) { toast([e instanceof Error ? e.message : 'Could not refresh account']) }
    finally { setBusy(null) }
  }
  /** Removing an account MOVES ITS AGENTS: the backend rebinds every stored
   *  binding — live, halted, frozen and archived alike — to the provider's
   *  primary account (a live Muse agent to a login whose own catalog offers
   *  its model, else it waits frozen) and only then removes the row. The reload is what makes
   *  the removed account disappear and the moved agents show `default`; the
   *  toast says how many moved, because a button that silently relocates
   *  agents would be a worse surprise than the refusal it replaces. */
  const remove = async (row: AccountRow) => {
    setBusy(row.id)
    try {
      const out = await req<{ removed: string; rebound?: { org: string; node: string; account?: string | null; frozen?: boolean }[] }>(
        `/api/accounts/${row.id}`, { method: 'DELETE' })
      await registry.reload()
      // a Muse seat goes to a login that offers its model (the signed-in one
      // first, else another subscription login); with none it waits frozen
      // until it is continued on one that does
      const rebound = out?.rebound ?? []
      const toDefault = (r: { account?: string | null }) => !r.account || r.account.endsWith('/primary')
      const frozen = rebound.filter((r) => r.frozen).length
      const moved = rebound.filter((r) => !r.frozen && toDefault(r)).length
      const elsewhere = rebound.filter((r) => !r.frozen && !toDefault(r))
      const who = accountIdentity(accountDisplayId(row), row.identity?.email, row.mode === 'apikey')
      toast([[`${who} removed`,
        moved > 0 ? `${moved} agent(s) moved to ${LABELS[provider]} default` : '',
        elsewhere.length > 0 ? `${elsewhere.length} agent(s) moved to ${[...new Set(elsewhere.map((r) => r.account))].join(', ')}` : '',
        frozen > 0 ? `${frozen} agent(s) wait frozen: no ${LABELS[provider]} login they may use can run their model now` : '',
      ].filter(Boolean).join(' — ')])
    }
    catch (e) { toast([e instanceof Error ? e.message : 'Could not remove account']) }
    finally { setBusy(null) }
  }
  const rows = registry.rows.filter(row => row.provider === provider)
  // the sign-in usually has no registry row; when one points at it, that row is the native one
  const nativeRow = rows.some(row => row.ambient)
  const nativeActive = native?.active
  return <div className="provider-accounts" aria-label={`${LABELS[provider]} accounts`}>
    {native?.installed && !nativeRow &&
      <div className={'account-row native-login' + (nativeActive === false ? ' inactive' : '')}>
        <div className="account-identity">
          <span className={'account-swatch swatch-' + provider} aria-hidden="true" style={{ background: COLORS[provider] }} />
          <strong>{accountIdentity('default', native.email)}</strong>
          <span className="dim">Signed-in subscription · {native.connected === true ? 'Signed in'
            : native.connected === false ? 'Sign-in required' : 'Sign-in not verified'}</span>
        </div>
        {nativeActive !== undefined && <ActiveBox active={nativeActive} disabled={native.busy}
          who={`Signed-in ${LABELS[provider]} subscription`} onChange={native.onActive} />}
        {nativeActive === false && <div className="dim account-note">{INACTIVE_NOTE}</div>}
        {provider === 'openai' && <ProviderSignIn provider="codex" connected={native.connected === true}
          toast={toast} onRefresh={() => native.onRefresh?.()} />}
        {provider === 'google' && native.onRefresh &&
          <div className="account-management">
            <button disabled={native.busy} onClick={() => native.onRefresh?.()}>Refresh</button>
          </div>}
      </div>}
    {rows.map(row => {
      // a key account has no sign-in: no Sign in button, no sign-in status (USER 2026-11-08 ma8580cbc0ddb)
      const keyRow = row.mode === 'apikey'
      const login: LoginProvider | null = row.credential.kind === 'token' || keyRow ? null
        : provider === 'claude' ? 'claude' : provider === 'openai' ? 'codex'
          : provider === 'google' && agyMulti && !row.ambient ? 'antigravity'
          // a Muse API-key row has no sign-in; a managed one runs `muse login`
          : provider === 'muse' && row.mode !== 'apikey' ? 'muse' : null
      const who = accountIdentity(accountDisplayId(row), row.identity?.email, row.mode === 'apikey')
      const active = row.ambient ? nativeActive : row.enabled !== false
      return <div key={row.id} className={'account-row' + (active === false ? ' inactive' : '')}>
        <div className="account-identity">
          <span className={'account-swatch swatch-' + provider} aria-hidden="true" style={{ background: accountTint(COLORS[provider], row.tint_ordinal) }} />
          <strong>{who}</strong>
          {!keyRow && <span className="dim">{row.ambient ? 'Signed-in subscription · ' : ''}{signInText(row.standing.auth)}</span>}
        </div>
        {active !== undefined && (row.ambient
          ? <ActiveBox active={active} disabled={!native || native.busy} who={who} onChange={v => native?.onActive(v)} />
          : <ActiveBox active={active} disabled={busy !== null} who={who} onChange={v => { void setActive(row, v) }} />)}
        {active === false && <div className="dim account-note">{INACTIVE_NOTE}</div>}
        <div className="account-management">
          {row.bound_hidden === true ? <span className="dim" title={BOUND_HIDDEN}>Agents not shown</span>
            : row.bound.length > 0 && <span className="dim" title={row.bound.map(b => `${b.org}/${b.node}`).join(', ')}>{row.bound.length} agent(s)</span>}
          {login && <ProviderSignIn provider={login} connected={row.standing.auth === 'authenticated'} toast={toast}
            profileDir={row.credential.default_config ? undefined : row.credential.path} accountId={row.id}
            onRefresh={() => { void refresh(row) }} />}
          <button disabled={busy !== null} onClick={() => { void refresh(row) }}>Refresh</button>
          {/* ⚠ NO LONGER DISABLED BY ITS BINDINGS (user ticket 2026-09-21).
              Requiring every agent to be reassigned by hand first made this
              control unusable — the bindings to clear included archived
              agents no surface lists. The primary account itself stays
              unremovable: it is what everything else is moved back to. */}
          {/* A removal moves the account's agents, and says how many. Where they are not shown
              (a remote member's view) there is nothing true to say, so it is not offered. */}
          <button disabled={busy !== null || !!row.ambient || row.bound_hidden === true}
            title={row.ambient ? `The ${LABELS[provider]} default account cannot be removed`
              : row.bound_hidden === true ? `${BOUND_HIDDEN}, so it cannot be removed from here`
              : row.bound.length > 0
                ? provider === 'muse'
                  ? `Remove this account and move its ${row.bound.length} agent(s) to a Muse login that offers their model (the default account first); one no login can run waits frozen`
                  : `Remove this account and move its ${row.bound.length} agent(s) to the ${LABELS[provider]} default account`
                : 'Remove this account'}
            onClick={() => { void remove(row) }}>Remove</button>
        </div>
        <AccountMarks row={row} toast={toast} />
        {row.origin_org && <div className="dim">Available only to {row.origin_org}</div>}
        {provider === 'google' && !agyMulti && row.mode !== 'apikey' && !row.ambient &&
          <div className="dim account-note agy-one-signin">{windowsHost ? ANTIGRAVITY_ONE_SIGNIN_ROW : ANTIGRAVITY_ONE_SIGNIN_ROW_NON_WINDOWS}</div>}
      </div>
    })}
  </div>
}

export function AddAccountDialog({ provider, onAdded, close, cliVersion }: {
  provider: AccountProvider; onAdded: () => Promise<void>; close: () => void; cliVersion?: string | null
}) {
  const windowsHost = useIsWindowsHost()
  const agyMulti = provider === 'google' && agyMultiAccountSupported(cliVersion)
  const [path, setPath] = useState('')
  const [copyCreds, setCopyCreds] = useState(true)
  const [key, setKey] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const lock = useRef(false)
  const dismiss = () => { if (!lock.current) close() }
  const create = async (kind: 'managed' | 'imported' | 'apikey') => {
    if (lock.current || (kind === 'imported' && !path.trim())
      || (kind === 'apikey' && !key.trim())) return
    lock.current = true; setBusy(true); setError('')
    try {
      const created = await req<{ id?: string; account?: { credential?: { path?: string } } }>('/api/accounts', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ provider, kind,
          ...(kind === 'imported' ? { path: path.trim(), ...(provider === 'google' ? { copy: copyCreds } : {}) } : {}),
          ...(kind === 'apikey' ? { key: key.trim() } : {}) }),
      })
      // ⚠ THE KEY LEAVES THE RENDERER'S HANDS HERE and is never read back:
      // the server stores it and echoes only a reference. Clearing the field
      // keeps the one copy we held from sitting in component state after the
      // dialog has done its job.
      setKey('')
      await onAdded()
      if (provider === 'google' && kind === 'managed' && agyMulti) {
        const profileDir = created?.account?.credential?.path
        const desk = (window as unknown as {
          orgtreeDesktop?: { startProviderLogin?: (p: LoginProvider, opts?: { profileDir?: string; accountId?: string }) => Promise<unknown> }
        }).orgtreeDesktop
        if (profileDir && typeof desk?.startProviderLogin === 'function') {
          void desk.startProviderLogin('antigravity', { profileDir, accountId: created?.id })
        }
      }
      close()
    } catch (e) { setError(e instanceof Error ? e.message : 'Could not add account') }
    finally { lock.current = false; setBusy(false) }
  }
  const browse = async () => {
    if (lock.current) return
    lock.current = true; setBusy(true)
    try { const folder = await pickFolder(path); if (folder.path) setPath(folder.path) }
    catch (e) { setError(e instanceof Error ? e.message : 'Could not open folder picker') }
    finally { lock.current = false; setBusy(false) }
  }
  return <PinFrame kind="add-secondary-account" title={`Add ${LABELS[provider]} account`} panel="settings add-account-dialog"
    close={dismiss} onEsc={dismiss} closable={!busy} pinnable={false} dialogLabel={`Add secondary ${LABELS[provider]} account`}>
    <h3>Add secondary {LABELS[provider]} account</h3>
    {provider === 'google' && !agyMulti ? (
      <section className="account-add-option account-upstream-note">
        <h4>A second Antigravity subscription is not possible yet</h4>
        {(windowsHost ? ANTIGRAVITY_ONE_SIGNIN : ANTIGRAVITY_ONE_SIGNIN_NON_WINDOWS).map(text => <p key={text} className="dim">{text}</p>)}
        <a className="account-upstream-link" href={ANTIGRAVITY_ACCOUNT_PROFILE_ISSUE}
          target="_blank" rel="noopener noreferrer">
          Track Antigravity CLI account-profile support (issue #381)
        </a>
      </section>
    ) : provider === 'google' ? <>
      <section className="account-add-option">
        <h4>Sign in with Google</h4>
        <p className="dim">Create an isolated Antigravity profile with file-based token storage so your default Google sign-in stays untouched, then sign in with a different Google account.</p>
        <button disabled={busy} onClick={() => { void create('managed') }}>Sign in with Google</button>
      </section>
      <section className="account-add-option">
        <h4>Import a profile folder</h4>
        <p className="dim">Adopt an existing isolated Antigravity folder containing <code>.gemini/antigravity-cli/antigravity-oauth-token</code>. Must be signed in as a different Google account from your default.</p>
        <label>Profile folder<input data-streamer-field="path" aria-label="Profile folder" value={path} disabled={busy} onChange={e => setPath(e.target.value)} /></label>
        {/* the shared settings checkbox row, like "Fall back to Claude API-key accounts" (USER 2026-12-18 m970c4d4ba6f5) */}
        <SetToggle label="Copy credentials into Orgtree's profiles folder" checked={copyCreds} disabled={busy} onChange={setCopyCreds} />
        <div className="account-management">
          <button disabled={busy} onClick={() => { void browse() }}>Browse...</button>
          <button disabled={busy || !path.trim()} onClick={() => { void create('imported') }}>Import folder</button>
        </div>
      </section>
    </> : <>
      <section className="account-add-option">
        <h4>Create a managed account</h4>
        <p className="dim">Create a separate profile for this account, then sign in.</p>
        <button disabled={busy} onClick={() => { void create('managed') }}>Create managed account</button>
      </section>
      {/* a Muse sign-in is its own config and data roots, laid out by Muse
          itself on sign-in: the engine refuses an imported folder */}
      {provider !== 'muse' && <section className="account-add-option">
        <h4>Import a folder</h4>
        <p className="dim">Use an existing {LABELS[provider]} profile folder.</p>
        <label>Profile folder<input data-streamer-field="path" aria-label="Profile folder" value={path} disabled={busy} onChange={e => setPath(e.target.value)} /></label>
        <div className="account-management">
          <button disabled={busy} onClick={() => { void browse() }}>Browse...</button>
          <button disabled={busy || !path.trim()} onClick={() => { void create('imported') }}>Import folder</button>
        </div>
      </section>}
    </>}
    {/* ⚠ OFFERED WHETHER OR NOT THE PROVIDER'S SUBSCRIPTION IS SIGNED IN
        (ticket requirement): an API-key account is an ordinary account, not a
        spare bolted onto a subscription, and Orgtree can run on keys alone.
 */}
    <section className="account-add-option">
      <h4>Use an API key</h4>
      <p className="dim">Bill this account directly to {provider === 'google' ? 'Gemini' : LABELS[provider]} API
        credit. It shows total spend instead of subscription limits, and is
        never used for fallback unless you turn that on.</p>
      <label>API key<input aria-label="API key" type="password" value={key}
        disabled={busy} placeholder={provider === 'google' ? 'Gemini API key' : 'API key'}
        onChange={e => setKey(e.target.value)} /></label>
      <p className="dim">Stored on this machine and never shown again.</p>
      {provider === 'google' && <p className="dim">Uses Gemini API billing and Gemini models.</p>}
      <button disabled={busy || !key.trim()}
        onClick={() => { void create('apikey') }}>Add API-key account</button>
    </section>
    {error && <p className="ask-warn" role="alert">{error}</p>}
    <button disabled={busy} onClick={dismiss}>Cancel</button>
  </PinFrame>
}
