// canvas/hosthub.tsx — App settings → Mail hub.
//
// One Orgtree installation hosts at most ONE mail hub, so everything about
// hosting it — the port, where it listens, its name, how long mail is kept —
// is a property of this installation, not of whichever organization happens
// to be open. What stays in an organization's Connections tab is that
// organization's own side: its address, and the hubs it connects OUT to.
//
// The hub itself is the pinned orgtree-mailhub product run natively by the
// engine (never Docker inside Orgtree — user ruling 2026-09-15), and these
// controls are exactly its own configuration surface in plain language:
// port / listen interface / display name / retention / the relay-only
// public listener. The settings model matches engine/mailhub_runtime.py.
//
// The tab opens on the hub's status line and everyone registered on it (USER
// 2026-10-29 m12a433749fda "remove the extra text surrounding the mailhub
// running status and replace it with a similar list for the local orgtree
// mailhub and its current connections"): the intro and the two migration
// reports are gone from view (their files and the old store stay as they
// were), and Chat from your phone comes after the list (m6b0d9089462e "and
// move all this stuff lower down").

import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { SetBlock, SetGroup, SetRow, SetToggle } from './settingskit'
import { ConfirmModal } from './modals'
import { ProviderDialog } from './providerdialog'
import { ageTitle } from './listage'
import {
  createHubInvite, createHubToken, getHubAccess, getHubConnections, req, revokeHubInvite, revokeHubToken,
  type HubAccessInvite, type HubAccessOverview, type HubAccessToken,
} from '../api'
import type { NetPeer } from '../types'
import { AutorenewIcon } from '../icons'
import { PhoneSettingsGroup, removePhoneRuleAfterOff } from './phonelink'
import { buildInviteFileJson, downloadInviteFile, inviteFileName, validateHubUrlString } from '../lib/inviteFile'
import { windowIdentity } from '../desktop'
import { ConnectionList, toRecency, type Recency } from './connectionlist'
import { hubFeedsVersion, screenOrgFeeds, subscribeHubFeeds, validHubSlug } from './feedrefs'
import { setLocalHubRoster } from './netmentions'
import { LANGUAGES, languageName } from './languages'

/** Mail hub 2.4.0 translation between people, as the hub takes it (its
 *  runtime file's `translation`; the key goes through its own route). */
export interface HubTranslation {
  enabled: boolean
  default_language: string
  model: string
  monthly_limit_usd: number
  /** agents' and organizations' mail to people is translated too (off by default) */
  translate_agents: boolean
}
const TRANSLATION_DEFAULT: HubTranslation = { enabled: false, default_language: 'en', model: 'claude-haiku-5-5', monthly_limit_usd: 5, translate_agents: false }
const readTranslation = (t: any): HubTranslation => t && typeof t === 'object'
  ? { enabled: t.enabled === true,
      default_language: typeof t.default_language === 'string' && t.default_language ? t.default_language : 'en',
      model: typeof t.model === 'string' && t.model ? t.model : TRANSLATION_DEFAULT.model,
      monthly_limit_usd: typeof t.monthly_limit_usd === 'number' ? t.monthly_limit_usd : TRANSLATION_DEFAULT.monthly_limit_usd,
      translate_agents: t.translate_agents === true }
  : { ...TRANSLATION_DEFAULT }
/** The hub's own count, from its /healthz (main port only). */
export interface HubTranslationStatus {
  enabled?: boolean
  state?: 'off' | 'ok' | 'no_key' | 'key_refused'
  month?: string
  spent_usd?: number
  messages?: number
  limit_usd?: number | null
}
const usd = (n: number) => `$${n.toFixed(2)}`

export interface HubHosting {
  version: 2
  port: number
  bind: '127.0.0.1' | '0.0.0.0'
  name: string
  /** the short name the user set for the hub, '' for none: it stands for the hub in feed mentions. Absent: an engine
   *  without short names */
  slug?: string
  retention_days: number | null
  org_retention_days: number
  max_attachment_bytes?: number
  /** Mail hub 2.10.0: require access tokens to connect, register and send (off by default). */
  secure?: boolean
  translation?: HubTranslation
  /** whether an Anthropic API key is stored (the key itself never comes back) */
  translation_key_set?: boolean
  public_listener: boolean
  public_listener_port: number
  /** who may reach the door: set by Connect your phone (tailnet / lan) */
  public_scope?: 'tailnet' | 'lan' | 'all'
  status: { running: boolean; healthy: boolean; address: string; exposed: boolean;
    hub_name?: string | null; hub_version?: string | null; hub_id?: string | null; hub_slug?: string | null; orgs?: number | null; queued?: number | null
    secure?: boolean; supports_secure_hubs?: boolean
    translation?: HubTranslationStatus | null }
  error?: string
  migrated?: { from: string; at: string; notes: string[] }
  data_migration?: { messages: number; attachments: number; orgs_copied: number; orgs_skipped: string[] }
  /** mail hub v2's first start: the earlier hub's store (hub.sqlite3, kept)
   *  imported into the hub's own database */
  v2_import?: { orgs: number; messages: number; attachments: number; imported_at?: string; source?: string }
}
const route = '/api/desktop/hub'
/** Why `typed` can't be the hub's short name; '' when it can, and when nothing is typed (the engine checks it too). */
function hubSlugWhy(typed: string): string {
  const s = typed.trim()
  if (!s || validHubSlug(s)) return ''
  return /^[0-9a-f]{8,32}$/.test(s) ? "A short name can't be 8 or more characters that are all digits or a to f: it would look like a hub ID."
    : 'Use 1 to 32 lowercase letters and digits, with single hyphens between words.'
}
export const readHosting = (value: HubHosting): HubHosting => {
  if (value.version !== 2 || !Number.isInteger(value.port)
    || !['127.0.0.1', '0.0.0.0'].includes(value.bind) || typeof value.name !== 'string'
    || (value.retention_days !== null && !Number.isInteger(value.retention_days))
    || typeof value.public_listener !== 'boolean' || !value.status
    || typeof value.status.running !== 'boolean') throw Error('The mail hub configuration could not be read.')
  return {
    version: 2, port: value.port, bind: value.bind, name: value.name, ...(typeof value.slug === 'string' ? { slug: value.slug } : {}),
    retention_days: value.retention_days, org_retention_days: value.org_retention_days,
    max_attachment_bytes: value.max_attachment_bytes ?? 1024 ** 3,
    secure: value.secure === true,
    translation: readTranslation(value.translation), translation_key_set: value.translation_key_set === true,
    public_listener: value.public_listener, public_listener_port: value.public_listener_port, public_scope: value.public_scope,
    status: value.status, error: value.error, migrated: value.migrated,
    data_migration: value.data_migration, v2_import: value.v2_import,
  }
}

/** Everyone registered on this computer's hub, as the Connections tab's rows:
 *  read through the engine from the hub's own read-only operator view, with
 *  presence. Online first, then the newest mail an org here that uses the hub
 *  exchanged with each address. Read with the hub's status (the tab's first
 *  look, Refresh, a save). While shown, its rows describe their chips
 *  (netmentions.setLocalHubRoster), also where no org is on screen. */
function LocalHubConnections({ revision }: { revision: number }) {
  const [list, setList] = useState<{ rows: NetPeer[]; recent: Recency } | null>(null)
  const [error, setError] = useState('')
  useEffect(() => {
    let alive = true
    getHubConnections().then(r => {
      if (!alive) return
      const rows = (Array.isArray(r?.connections) ? r.connections : []).filter(p => typeof p?.slug === 'string' && p.slug !== '')
      setLocalHubRoster(rows)
      setList({ rows, recent: toRecency(r?.recent) })
      setError(r?.error ? String(r.error) : '')
    }, e => { if (alive) setError((e as Error).message) })
    return () => { alive = false }
  }, [revision])
  useEffect(() => () => setLocalHubRoster(null), [])
  // Mail hub feeds (4.14.0; K27): the feeds the org on screen uses on this computer's hub, with that org's badge and
  // words; none with no org on screen. One input, kept apart from the rows (connectionlist.tsx), so a hub-wide
  // source could replace it without touching them.
  const feedsNow = useSyncExternalStore(subscribeHubFeeds, hubFeedsVersion)
  const feeds = useMemo(() => screenOrgFeeds('local'), [feedsNow])   // eslint-disable-line react-hooks/exhaustive-deps
  return <>
    {error && <SetBlock><p role="alert" className="ask-warn">The hub's connections could not be read: {error}</p></SetBlock>}
    {list && (list.rows.length || feeds.length
      ? <SetBlock><ConnectionList rows={list.rows} recent={list.recent} label="Connections on this computer's mail hub"
        feeds={feeds} hubName="This computer" /></SetBlock>
      : !error && <SetBlock hint="Nothing is registered on this hub yet." />)}
  </>
}

/** A switch that saves itself: which one was flipped last, and how that went. */
type FlipOf = 'door' | 'translate' | 'agents'
interface Flip { of?: FlipOf; busy?: boolean; want?: boolean; note?: string; error?: string }
/** What a switch shows: the state just chosen while it is being saved, else the real one. */
const shown = (flip: Flip, of: FlipOf, real: boolean): boolean => flip.busy && flip.of === of ? flip.want === true : real
function FlipNote({ flip, of }: { flip: Flip; of: FlipOf }) {
  if (flip.of !== of) return null
  if (flip.error) return <SetBlock><p role="alert" className="ask-warn">{flip.error}</p></SetBlock>
  const text = flip.busy ? (of === 'door' ? "Restarting this computer's hub…" : 'Saving…') : flip.note
  return text ? <SetBlock><p role="status">{text}</p></SetBlock> : null
}

/** Hosting settings and live status for this installation's own hub.
 *
 *  `active` is false while another App settings tab is showing. Every panel in
 *  that modal stays mounted so half-typed values survive a tab switch, so a
 *  tab that has never been LOOKED at must not fetch hub state nobody asked to
 *  see. It defaults to true for the standalone uses of this component.
 *  `phone` (App settings' Chat from your phone) goes under the hub's status
 *  and connections, above the hosting settings. */
export function HostHub({ active = true, phone }: { active?: boolean; phone?: ReactNode } = {}) {
  const [config, setConfig] = useState<HubHosting | null>(null)
  // each read of the hub's status reads its connections again
  const [reads, setReads] = useState(0)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [saved, setSaved] = useState('')
  // retention is presented as a choice, not a magic number: the integrated
  // hub defaults to keeping mail forever (user ruling 2026-09-15)
  const [keepDays, setKeepDays] = useState(30)
  // the translation settings as saved: a switch goes with these, not with unsaved edits
  const translationSaved = useRef<HubTranslation>(TRANSLATION_DEFAULT)
  // the translation key as typed (never read back), or Forget it
  const [keyDraft, setKeyDraft] = useState('')
  const [forgetKey, setForgetKey] = useState(false)
  const load = async () => {
    setBusy(true); setError('')
    try {
      const next = readHosting(await req<HubHosting>(route))
      setConfig(next)
      setReads(n => n + 1)
      translationSaved.current = next.translation ?? TRANSLATION_DEFAULT
      if (next.retention_days !== null) setKeepDays(next.retention_days)
    } catch (e) { setError((e as Error).message) } finally { setBusy(false) }
  }
  // The switches save by themselves, each alone (user 2026-12-22 mb6f20378a410): the form's unsaved edits stay
  // as typed. The engine answers when the hub runs again, and puts the old setting back when it does not start.
  const [flip, setFlip] = useState<Flip>({})
  /** What the engine says is set: the switches and the status. The typed fields stay. */
  const take = (now: HubHosting) => {
    translationSaved.current = now.translation ?? TRANSLATION_DEFAULT
    const { enabled, translate_agents } = translationSaved.current
    setConfig(c => c && { ...c, public_listener: now.public_listener, public_scope: now.public_scope,
      secure: now.secure, status: now.status, error: now.error, translation: { ...(c.translation ?? TRANSLATION_DEFAULT), enabled, translate_agents } })
  }
  const flipSwitch = async (of: FlipOf, want: boolean, patch: object, done: string, after?: () => Promise<string>) => {
    setBusy(true); setFlip({ of, busy: true, want }); setSaved(''); setError('')
    try {
      take(readHosting(await req<HubHosting>(route, { method: 'PUT', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(patch) })))
      setReads(n => n + 1)
      const more = after ? await after() : ''
      setFlip({ of, note: more ? `${done} ${more}` : done })
    } catch (e) {
      setFlip({ of, error: (e as Error).message })
      // what is really set now, when the engine still answers
      try { take(readHosting(await req<HubHosting>(route))) } catch { /* the switch keeps its last known state */ }
    } finally { setBusy(false) }
  }
  const opened = useRef(false)
  useEffect(() => {
    if (!active || opened.current) return
    opened.current = true
    void load()
  }, [active])
  const exposed = config?.bind === '0.0.0.0'
  const slugWhy = hubSlugWhy(config?.slug ?? '')
  const running = config?.status.running && config.status.healthy
  return <section className="host-hub">
    <SetGroup title="Mail hub">
      {config && <SetBlock><p role="status">
        {running ? <>Running at <span className="mono-sm">{config.status.address}</span>
          {' '}· hub version {config.status.hub_version || 'unknown'}
          {typeof config.status.orgs === 'number' && <> · {config.status.orgs} registered, {config.status.queued ?? 0} queued</>}</>
          : config.status.running ? 'Starting…' : 'Stopped'}
      </p></SetBlock>}
      {running && <LocalHubConnections revision={reads} />}
      {config?.error && <SetBlock><p role="alert" className="ask-warn">The hub could not start: {config.error}</p></SetBlock>}
      {config?.migrated?.notes?.length ? <SetBlock><div role="note" className="ask-warn">
        {config.migrated.notes.map((n, i) => <p key={i}>Carried over from the previous version: {n}</p>)}
      </div></SetBlock> : null}
      {error && <SetBlock><p role="alert" className="ask-warn">{error}</p></SetBlock>}
      {!config && <SetBlock><div className="row"><button disabled={busy} onClick={() => { void load() }}>{busy ? 'Loading hosting settings...' : 'Retry hosting settings'}</button></div></SetBlock>}
    </SetGroup>
    {phone}
    {config && <form onSubmit={async e => {
      e.preventDefault(); if (slugWhy) return
      setBusy(true); setError(''); setSaved(''); setFlip({})
      try {
        const next = readHosting(await req<HubHosting>(route, { method: 'PUT', headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ version: 2, port: config.port, bind: config.bind,
            name: config.name.trim(), ...(config.slug !== undefined ? { slug: config.slug.trim() } : {}), retention_days: config.retention_days,
            max_attachment_bytes: config.max_attachment_bytes,
            translation: config.translation ?? TRANSLATION_DEFAULT }) }))
        // the key alone, through its own route (its body is never logged)
        const key = forgetKey ? '' : keyDraft.trim()
        const stored = key || forgetKey
          ? readHosting(await req<HubHosting>(`${route}/translation-key`, { method: 'PUT', headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify({ key }) }))
          : next
        setKeyDraft(''); setForgetKey(false)
        setConfig(stored); setReads(n => n + 1); setSaved('Hosting settings saved.')
        translationSaved.current = stored.translation ?? TRANSLATION_DEFAULT
      } catch (e) { setError((e as Error).message) } finally { setBusy(false) }
    }}>
      <fieldset disabled={busy} style={{ border: 0, padding: 0, margin: 0 }}>
        <SetGroup title="Hosting">
          <SetRow label="Hub name" hint="Shown to everyone who connects, and on the hub's own mail page.">
            <input data-stall-id="settings-field" aria-label="Mail hub name" value={config.name} placeholder="This computer's name"
              onChange={e => setConfig({ ...config, name: e.target.value })} />
          </SetRow>
          {config.slug !== undefined && <SetRow label="Short name"
            hint={config.status.hub_slug
              ? `Stands for this hub in feed mentions, for example @feed:${config.status.hub_slug}/shop-app. Renaming the hub or emptying this field doesn't change it. Mentions with an earlier short name still work.`
              : running ? 'This hub announces no short name yet, so feed mentions show characters of its ID.'
                : 'Stands for this hub in feed mentions.'}>
            <input aria-label="Mail hub short name" value={config.slug} placeholder={config.status.hub_slug ?? ''}
              aria-invalid={!!slugWhy} onChange={e => setConfig({ ...config, slug: e.target.value })} />
          </SetRow>}
          {slugWhy && <SetBlock><p role="alert" className="ask-warn">{slugWhy}</p></SetBlock>}
          <SetRow label="Maximum attachment size (MiB)"
            hint="Defaults to 1024 MiB (1 GB). Changing only this limit applies to new uploads immediately, without restarting the hub.">
            <input aria-label="Maximum attachment size (MiB)" type="number" min="1" step="1" required
              value={(config.max_attachment_bytes ?? 1024 ** 3) / 1024 ** 2}
              onChange={e => setConfig({ ...config, max_attachment_bytes: Number(e.target.value) * 1024 ** 2 })} />
          </SetRow>
          <SetRow label="Port">
            <input aria-label="Mail hub port" type="number" min="1" max="65535" required value={config.port}
              onChange={e => setConfig({ ...config, port: Number(e.target.value) })} />
          </SetRow>
          <SetRow label="Listen on">
            <select aria-label="Mail hub listen interface" value={config.bind}
              onChange={e => setConfig({ ...config, bind: e.target.value as HubHosting['bind'] })}>
              <option value="127.0.0.1">This computer only</option>
              <option value="0.0.0.0">This computer and the local network</option>
            </select>
          </SetRow>
          {exposed && <SetBlock><p className="ask-warn">{config.secure
            ? 'Access tokens gate API connections and the operator view on this hub, so unauthorized machines cannot connect. The hub still uses plain HTTP without TLS; put Tailscale or an HTTPS reverse proxy in front on untrusted networks.'
            : 'Anyone who can reach the hub can read all mail on its page — that page is the operator view and has no login. Share it only on a network where every machine is trusted. The hub does not provide TLS; put a reverse proxy in front if you need encryption.'}</p></SetBlock>}
        </SetGroup>
        <SetGroup title="Retention">
          <SetRow label="Keep mail"
            hint={config.retention_days === null ? undefined
              : 'Mail and attachments older than this are deleted hourly — read or not. Without a number of days, the hub keeps mail until the people and organizations it belongs to delete it.'}>
            <select aria-label="Mail retention" value={config.retention_days === null ? 'forever' : 'days'}
              onChange={e => setConfig({ ...config, retention_days: e.target.value === 'forever' ? null : keepDays })}>
              <option value="forever">Until it is deleted</option>
              <option value="days">A limited number of days</option>
            </select>
          </SetRow>
          {config.retention_days !== null && <SetRow label="Days to keep mail">
            <input aria-label="Days to keep mail" type="number" min="1" max="36500" required
              value={config.retention_days}
              onChange={e => { const d = Number(e.target.value); setKeepDays(d); setConfig({ ...config, retention_days: d }) }} />
          </SetRow>}
        </SetGroup>
        <SetGroup title="Public access">
          <SetToggle label={`Also serve a relay-only door on port ${config.public_listener_port || 7371}`}
            checked={shown(flip, 'door', config.public_listener)}
            onChange={next => { void flipSwitch('door', next, { public_listener: next }, next ? 'Saved. The door is on.' : 'Saved. The door is off.',
              // the door just closed: its firewall rule goes too (one admin prompt)
              next ? undefined : removePhoneRuleAfterOff) }}
            hint={config.public_listener && config.public_scope === 'tailnet'
              ? 'On — turned on by Connect your phone, for your Tailscale network only.'
              : config.public_listener && config.public_scope === 'lan'
                ? 'On — turned on by Connect your phone, for your home network.'
                : "For peers outside your network: it carries mail only — no mail page — and every caller must present its own organization's secret. Tunnel or forward that port, never the main one. Changing this is saved at once and restarts this computer's hub."} />
          <FlipNote flip={flip} of="door" />
        </SetGroup>
        <TranslationGroup config={config} setConfig={setConfig} running={!!running} flip={flip}
          onSwitch={(of, want, patch, done) => { void flipSwitch(of, want, { translation: { ...translationSaved.current, ...patch } }, done) }}
          keyDraft={keyDraft} setKeyDraft={setKeyDraft} forgetKey={forgetKey} setForgetKey={setForgetKey} />
        <p className="dim">The switches are saved as soon as you flip them. Everything else above is saved with this button.</p>
        <div className="row">
          <button type="submit">Save hosting settings</button>
          <button type="button" className="iconbtn" aria-label="Refresh hub status" title="Refresh hub status" onClick={() => { void load() }}><AutorenewIcon fontSize="inherit" /></button>
        </div>
      </fieldset>
      {saved && <p role="status">{saved}</p>}
      {running && <p className="dim">The hub's own mail page (the operator view of every message it carries): <a href={config.status.address} target="_blank" rel="noreferrer">{config.status.address}</a></p>}
    </form>}
    {config && <AccessControlGroup config={config} take={take} running={!!running} revision={reads}
      onChanged={() => setReads(n => n + 1)} />}
  </section>
}

const fmtDate = (iso?: string | null): string => {
  if (!iso) return ''
  const d = new Date(iso)
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString([], { year: 'numeric', month: 'short', day: 'numeric' })
}

/** Mail hub 2.10.0 access control (docket mail-hub-secure-hubs-optional-access-tokens-requ):
 *  require access tokens (off by default), plus CLI-backed invite & token
 *  management available even while open for staged rollout. */
function AccessControlGroup({ config, take, running, revision, onChanged }: {
  config: HubHosting
  /** the engine's answer, leaving the form's unsaved edits alone */
  take: (c: HubHosting) => void
  running: boolean
  revision: number
  onChanged: () => void
}) {
  const supports = config.status.supports_secure_hubs === true
  const [access, setAccess] = useState<HubAccessOverview | null>(null)
  const [busy, setBusy] = useState(false)
  const [note, setNote] = useState('')
  const [error, setError] = useState('')
  const [confirmEnable, setConfirmEnable] = useState(false)
  const [creatingInvite, setCreatingInvite] = useState(false)
  const [creatingToken, setCreatingToken] = useState(false)
  const [revokingToken, setRevokingToken] = useState<HubAccessToken | null>(null)
  const [revokingInvite, setRevokingInvite] = useState<HubAccessInvite | null>(null)

  const reloadAccess = async () => {
    if (!running || !supports) return
    try {
      const next = await getHubAccess()
      setAccess(next)
    } catch (e) { setError((e as Error).message) }
  }

  useEffect(() => {
    if (!running || !supports) return
    let alive = true
    getHubAccess().then(
      next => { if (alive) setAccess(next) },
      e => { if (alive) setError((e as Error).message) },
    )
    return () => { alive = false }
  }, [running, supports, revision])

  // the state just chosen, shown while it is being saved
  const [chosen, setChosen] = useState<boolean | null>(null)
  const setSecure = async (next: boolean) => {
    setBusy(true); setChosen(next); setError(''); setNote('')
    try {
      const updated = readHosting(await req<HubHosting>(route, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ secure: next }),
      }))
      take(updated)
      onChanged()
      setNote(next ? 'Access tokens are now required on this hub.' : 'Access token enforcement is now off.')
    } catch (e) { setError((e as Error).message) }
    finally { setBusy(false); setChosen(null) }
  }

  const doRevokeToken = async (tok: HubAccessToken) => {
    setBusy(true); setError(''); setNote('')
    try {
      const r = await revokeHubToken(tok.id)
      await reloadAccess()
      const ids = r.created_identities?.length ? ` Addresses created with this token: ${r.created_identities.join(', ')}.` : ''
      setNote(`Revoked token "${tok.label}". Active connections and push notifications using it have been cut off.${ids}`)
    } catch (e) { setError((e as Error).message) }
    finally { setBusy(false) }
  }

  const doRevokeInvite = async (inv: HubAccessInvite) => {
    setBusy(true); setError(''); setNote('')
    try {
      await revokeHubInvite(inv.id)
      await reloadAccess()
      setNote(`Revoked invite "${inv.label}".`)
    } catch (e) { setError((e as Error).message) }
    finally { setBusy(false) }
  }

  const tokens = access?.tokens ?? []
  const invites = access?.invites ?? []
  const streams = access?.streams

  return <SetGroup title="Access control">
    <SetToggle label="Require access tokens (secure hub)"
      checked={chosen ?? !!config.secure}
      disabled={busy || !running || !supports}
      onChange={next => {
        if (next) setConfirmEnable(true)
        else void setSecure(false)
      }}
      hint={!running
        ? 'Start the hub to change access control.'
        : !supports
          ? 'Requires Mail hub 2.10.0 or later.'
          : 'Off by default. When turned on, every client must present an access token to connect, register or send mail, and the operator page requires an operator token. You can create and test tokens while this is off.'} />
    {error && <SetBlock><p role="alert" className="ask-warn">{error}</p></SetBlock>}
    {note && <SetBlock><p role="status">{note}</p></SetBlock>}
    {running && supports && streams && typeof streams.open === 'number' && <SetBlock
      hint={`Active live streams: ${streams.with_token ?? 0} with a token, ${streams.without_token ?? 0} without a token.`} />}
    {running && supports && <SetRow label="Credentials"
      hint="Create a short-lived invite QR/code for Hubchat or a direct token for headless clients. Works while enforcement is off for staged rollout.">
      <button type="button" className="primary" disabled={busy} onClick={() => setCreatingInvite(true)}>Create invite…</button>
      <button type="button" disabled={busy} onClick={() => setCreatingToken(true)}>Create token…</button>
    </SetRow>}
    {running && supports && invites.length > 0 && <SetBlock label="Active invites">
      <ul className="remote-people" aria-label="Active hub invites">
        {invites.map(inv => <li key={inv.id}>
          <span>
            <b>{inv.label}</b>
            <span className="dim"> · {inv.uses}/{inv.max_uses} used</span>
            <span className="dim" title={ageTitle(inv.expires_at)}> · expires {fmtDate(inv.expires_at)}</span>
            {inv.created_by && <span className="dim" title={ageTitle(inv.created_by.at)}> · created by {inv.created_by.agent} ({inv.created_by.org}), {fmtDate(inv.created_by.at)}</span>}
          </span>
          <button type="button" disabled={busy} onClick={() => setRevokingInvite(inv)}>Revoke</button>
        </li>)}
      </ul>
    </SetBlock>}
    {running && supports && <SetBlock label="Access tokens"
      hint={tokens.length ? undefined : 'No access tokens created yet.'}>
      {tokens.length > 0 && <ul className="remote-people" aria-label="Hub access tokens">
        {tokens.map(tok => <li key={tok.id}>
          <span>
            <b>{tok.label}</b>{' '}
            <span className="mono-sm dim">{tok.token_hint}</span>
            <span className="dim"> · {tok.kind}{tok.managed ? ' · managed by Orgtree' : ''}</span>
            <span className="dim" title={ageTitle(tok.created_at)}> · created {fmtDate(tok.created_at)}</span>
            {tok.last_used_at && <span className="dim" title={ageTitle(tok.last_used_at)}> · last used {fmtDate(tok.last_used_at)}</span>}
            {tok.expires_at && <span className="dim" title={ageTitle(tok.expires_at)}> · expires {fmtDate(tok.expires_at)}</span>}
          </span>
          {!tok.managed && <button type="button" disabled={busy} onClick={() => setRevokingToken(tok)}>Revoke</button>}
        </li>)}
      </ul>}
    </SetBlock>}
    {confirmEnable && <ConfirmModal title="Require access tokens?"
      body={<p>Connected devices without a token — including Hubchat on this computer, phones, and hubtool sessions — will be disconnected, and older Hubchat versions may fail messages currently being sent. Organizations hosted by Orgtree on this computer stay connected automatically.</p>}
      confirmLabel="Require access tokens"
      close={() => setConfirmEnable(false)}
      onConfirm={() => { setConfirmEnable(false); void setSecure(true) }} />}
    {revokingToken && <ConfirmModal title={`Revoke "${revokingToken.label}"?`}
      body={<p>Revoking this token immediately disconnects active streams and parked polls using it and stops its push notifications. Any identities it registered stay on the hub until removed separately.</p>}
      confirmLabel="Revoke"
      close={() => setRevokingToken(null)}
      onConfirm={() => { const tok = revokingToken; setRevokingToken(null); void doRevokeToken(tok) }} />}
    {revokingInvite && <ConfirmModal title={`Revoke invite "${revokingInvite.label}"?`}
      body={<p>This invite code can no longer be redeemed. Tokens already redeemed from it remain active unless revoked individually.</p>}
      confirmLabel="Revoke"
      close={() => setRevokingInvite(null)}
      onConfirm={() => { const inv = revokingInvite; setRevokingInvite(null); void doRevokeInvite(inv) }} />}
    {creatingInvite && <CreateInviteDialog close={() => { setCreatingInvite(false); void reloadAccess() }} />}
    {creatingToken && <CreateTokenDialog close={() => { setCreatingToken(false); void reloadAccess() }} />}
  </SetGroup>
}

function CreateInviteDialog({ close }: { close: () => void }) {
  const [label, setLabel] = useState('')
  const [uses, setUses] = useState(1)
  const [expires, setExpires] = useState('24h')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [created, setCreated] = useState<(HubAccessInvite & { invite: string; hub_url?: string; hub_name?: string; hub_id?: string; qr?: string | null }) | null>(null)
  const [hubAddress, setHubAddress] = useState('')
  const [copied, setCopied] = useState('')
  const copy = (value: string, what: string) => {
    navigator.clipboard.writeText(value).then(() => setCopied(what)).catch(() => setError('Copy is unavailable; select the text and copy it.'))
  }
  const downloadFile = () => {
    if (!created) return
    const trimmedAddr = hubAddress.trim()
    if (trimmedAddr && !validateHubUrlString(trimmedAddr)) {
      setError('Hub address must start with http:// or https:// (or leave blank for an address-less invite file).')
      return
    }
    setError('')
    const jsonText = buildInviteFileJson({
      invite: created.invite,
      hubAddress: trimmedAddr || undefined,
      hubName: created.hub_name,
      hubId: created.hub_id,
      label: created.label,
      expiresAt: created.expires_at,
    })
    const fileName = inviteFileName(created.label || 'invite', created.id)
    downloadInviteFile(document, fileName, jsonText)
    setCopied(`Downloaded ${fileName}.`)
  }
  return <ProviderDialog title="Create hub invite" busy={busy} close={close}>
    <div className="ls-add" role="group" aria-label="Create hub invite">
      {!created ? <>
        <SetRow label="Label" hint="Shown in the token list after redemption (e.g. a device or person's name).">
          <input aria-label="Invite label" value={label} placeholder="Alex's phone" onChange={e => setLabel(e.target.value)} />
        </SetRow>
        <SetRow label="Maximum uses">
          <input aria-label="Maximum uses" type="number" min="1" max="1000" value={uses} onChange={e => setUses(Number(e.target.value))} />
        </SetRow>
        <SetRow label="Expires in" hint="Duration such as 10m, 24h or 7d.">
          <input aria-label="Invite expires in" value={expires} onChange={e => setExpires(e.target.value)} />
        </SetRow>
        {error && <p role="alert" className="ask-warn">{error}</p>}
        <div className="row">
          <button type="button" className="primary" disabled={busy || !label.trim()} onClick={async () => {
            setBusy(true); setError('')
            try {
              const res = await createHubInvite({ label: label.trim(), uses, expires: expires.trim() || '24h' })
              setCreated(res)
              setHubAddress(res.hub_url || '')
            }
            catch (e) { setError((e as Error).message) }
            finally { setBusy(false) }
          }}>Create invite</button>
          <button type="button" disabled={busy} onClick={close}>Cancel</button>
        </div>
      </> : <>
        <SetBlock label="Share invite file" hint="Send the .mailhub-invite file over a private channel. Orgtree and Hubchat open it directly without typing an address or code.">
          <div className="row" style={{ alignItems: 'center' }}>
            <button type="button" className="primary" data-streamer-field="secret" onClick={downloadFile}>
              Download invite file
            </button>
          </div>
        </SetBlock>
        <SetRow label="Hub address (optional)" hint="Included in the invite file. Clear this field to create an address-less file that asks for the hub address when opened.">
          <input aria-label="Hub address (optional)" data-streamer-field="ip" value={hubAddress}
            placeholder="Leave blank for an address-less invite file"
            onChange={e => { setHubAddress(e.target.value); setError('') }} />
        </SetRow>
        {created.qr && hubAddress.trim() && <SetBlock label="Scan in Hubchat">
          <div className="phone-qrbox" data-streamer-field="secret" role="img" aria-label="Hub invite QR code"
            dangerouslySetInnerHTML={{ __html: created.qr }} />
        </SetBlock>}
        <details>
          <summary>For scripts (raw code)</summary>
          <SetRow label="Invite code" hint="For automated scripts only. Shown once; each device that redeems it receives its own member token.">
            <span className="chip mono" data-streamer-field="secret">{created.invite}</span>
            <button type="button" onClick={() => copy(created.invite, 'Invite code copied.')}>Copy</button>
          </SetRow>
        </details>
        {error && <p role="alert" className="ask-warn">{error}</p>}
        {copied && <p role="status">{copied}</p>}
        <div className="row"><button type="button" onClick={close}>Done</button></div>
      </>}
    </div>
  </ProviderDialog>
}

function CreateTokenDialog({ close }: { close: () => void }) {
  const [label, setLabel] = useState('')
  const [kind, setKind] = useState<'member' | 'operator'>('member')
  const [expires, setExpires] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [created, setCreated] = useState<(HubAccessToken & { token: string }) | null>(null)
  const [copied, setCopied] = useState('')
  const copy = (value: string) => {
    navigator.clipboard.writeText(value).then(() => setCopied('Token copied.')).catch(() => setError('Copy is unavailable; select the text and copy it.'))
  }
  return <ProviderDialog title="Create hub token" busy={busy} close={close}>
    <div className="ls-add" role="group" aria-label="Create hub token">
      {!created ? <>
        <SetRow label="Label" hint="Identifies the client or service using this token.">
          <input aria-label="Token label" value={label} placeholder="Remote Orgtree or hubtool" onChange={e => setLabel(e.target.value)} />
        </SetRow>
        <SetRow label="Kind" hint="Member tokens connect clients and send mail; operator tokens are read-only for the hub page.">
          <select aria-label="Token kind" value={kind} onChange={e => setKind(e.target.value as 'member' | 'operator')}>
            <option value="member">Member (client access)</option>
            <option value="operator">Operator (read-only hub view)</option>
          </select>
        </SetRow>
        <SetRow label="Expires in (optional)" hint="Leave blank for a non-expiring token, or enter a duration such as 30d or 90d.">
          <input aria-label="Token expires in" value={expires} placeholder="Never" onChange={e => setExpires(e.target.value)} />
        </SetRow>
        {error && <p role="alert" className="ask-warn">{error}</p>}
        <div className="row">
          <button type="button" className="primary" disabled={busy || !label.trim()} onClick={async () => {
            setBusy(true); setError('')
            try {
              setCreated(await createHubToken({
                label: label.trim(),
                kind,
                ...(expires.trim() ? { expires: expires.trim() } : {}),
              }))
            } catch (e) { setError((e as Error).message) }
            finally { setBusy(false) }
          }}>Create token</button>
          <button type="button" disabled={busy} onClick={close}>Cancel</button>
        </div>
      </> : <>
        <SetRow label="Access token" hint="Shown once — it cannot be retrieved again after closing this dialog.">
          <span className="chip mono" data-streamer-field="secret">{created.token}</span>
          <button type="button" onClick={() => copy(created.token)}>Copy</button>
        </SetRow>
        {copied && <p role="status">{copied}</p>}
        <div className="row"><button type="button" className="primary" onClick={close}>Done</button></div>
      </>}
    </div>
  </ProviderDialog>
}

/** Translation between people on this hub (Mail hub 2.4.0; docket
 *  mail-hub-hubchat-automatic-translation-between-u, USER 2026-11-01 12:15Z
 *  answers): on or off, the language taken for senders who set none, the
 *  model, the month's limit and the Anthropic API key (write-only, as a
 *  language server's key). All of it applies without restarting the hub. */
function TranslationGroup({ config, setConfig, running, flip, onSwitch, keyDraft, setKeyDraft, forgetKey, setForgetKey }: {
  config: HubHosting
  setConfig: (c: HubHosting) => void
  running: boolean
  flip: Flip
  onSwitch: (of: FlipOf, want: boolean, patch: Partial<HubTranslation>, done: string) => void
  keyDraft: string
  setKeyDraft: (k: string) => void
  forgetKey: boolean
  setForgetKey: (f: boolean) => void
}) {
  const t = config.translation ?? TRANSLATION_DEFAULT
  const edit = (patch: Partial<HubTranslation>) => setConfig({ ...config, translation: { ...t, ...patch } })
  const keySet = !!config.translation_key_set && !forgetKey
  const count = running ? config.status.translation : null
  const spent = typeof count?.spent_usd === 'number' ? count.spent_usd : null
  const limit = typeof count?.limit_usd === 'number' ? count.limit_usd : null
  const share = spent !== null && limit ? spent / limit : null
  const known = LANGUAGES.some(([tag]) => tag === t.default_language)
  return <SetGroup title="Translation">
    <SetToggle label="Translate messages between people" checked={shown(flip, 'translate', t.enabled)}
      onChange={enabled => onSwitch('translate', enabled, { enabled }, enabled ? 'Saved. Translation is on.' : 'Saved. Translation is off.')}
      hint="Mail to a contact who chose a different reading language is translated for them by Anthropic's Claude, after it is delivered. Message text leaves this computer to be translated. Agents and organizations always get the original unless the switch below is turned on; on Mail hub 2.9.0 and later, mail to system clients is never translated so commands arrive verbatim. The two switches here are saved at once; nothing in this group restarts the hub." />
    <FlipNote flip={flip} of="translate" />
    <SetToggle label="Translate messages from agents" checked={shown(flip, 'agents', t.translate_agents)}
      onChange={translate_agents => onSwitch('agents', translate_agents, { translate_agents },
        translate_agents ? "Saved. Agents' messages are translated too." : "Saved. Agents' messages stay untranslated.")}
      hint="Agents and organizations (base kind agent or agent/org) handle languages themselves, so their mail stays untranslated by default. Turn this on to translate mail to and from agents too (on Mail hub 2.9.0 and later, mail to system clients stays untranslated)." />
    <FlipNote flip={flip} of="agents" />
    <SetRow label="Default language" hint="Taken as the language of people who haven't chosen one, and of agents when their messages are translated.">
      <select aria-label="Default language" value={t.default_language} onChange={e => edit({ default_language: e.target.value })}>
        {!known && <option value={t.default_language}>{languageName(t.default_language)}</option>}
        {LANGUAGES.map(([tag, name]) => <option key={tag} value={tag}>{name}</option>)}
      </select>
    </SetRow>
    <SetRow label="Model" hint="Claude Haiku 5.5 by default.">
      <input aria-label="Translation model" value={t.model} required spellCheck={false}
        onChange={e => edit({ model: e.target.value.trim() })} />
    </SetRow>
    <SetRow label="Monthly limit (USD)" hint="Past it, mail is delivered untranslated until the month ends (UTC) or the limit is raised.">
      <input aria-label="Monthly translation limit (USD)" type="number" min="0" max="100000" step="0.01" required
        value={t.monthly_limit_usd} onChange={e => edit({ monthly_limit_usd: Number(e.target.value) })} />
    </SetRow>
    <SetRow label="Anthropic API key"
      hint={keySet ? 'A key is stored (never shown). Paste a new one to replace it.' : 'Needed to translate. Stored on this computer and never shown again.'}>
      <input type="password" aria-label="Anthropic API key" autoComplete="off" spellCheck={false} value={keyDraft}
        placeholder={keySet ? 'Stored' : 'None'} disabled={forgetKey}
        onChange={e => setKeyDraft(e.target.value)} />
      {config.translation_key_set && <label className="ls-check">
        <input type="checkbox" aria-label="Forget the Anthropic API key" checked={forgetKey}
          onChange={e => { setForgetKey(e.target.checked); setKeyDraft('') }} /> Forget it</label>}
    </SetRow>
    {t.enabled && !keySet && !keyDraft.trim() && <SetBlock><p className="ask-warn">Add an Anthropic API key to start translating.</p></SetBlock>}
    {t.enabled && !keySet && keyDraft.trim() && <SetBlock><p className="ask-warn">Save the Anthropic API key to start translating.</p></SetBlock>}
    {t.enabled && count?.state === 'key_refused' && <SetBlock><p role="alert" className="ask-warn">Translation stopped: Anthropic refused the API key. Paste a working key.</p></SetBlock>}
    {t.enabled && spent !== null && limit !== null && <SetBlock><p role="status">
      {usd(spent)} of {usd(limit)} this month · {(count?.messages ?? 0).toLocaleString('en-US')} messages translated
    </p></SetBlock>}
    {t.enabled && share !== null && share >= 1 && <SetBlock><p className="ask-warn">This month's limit is reached: mail is delivered untranslated until next month or a higher limit.</p></SetBlock>}
    {t.enabled && share !== null && share >= 0.8 && share < 1 && <SetBlock><p className="ask-warn">This month's translation spend is at {Math.floor(share * 100)}% of its limit.</p></SetBlock>}
  </SetGroup>
}

/** The whole App settings → Mail hub tab: the hub's status and connections,
 *  Chat from your phone, then the hosting settings. */
export function MailHubSettings({ active = true }: { active?: boolean } = {}) {
  // the org whose window opened App settings is the one that would trust the phone (D3)
  const org = windowIdentity()?.org ?? null
  // the phone panel itself opens in the window's own host (the canvas or Home)
  return <HostHub active={active} phone={<PhoneSettingsGroup org={org} active={active} />} />
}
