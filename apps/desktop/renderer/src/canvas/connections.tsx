// canvas/connections.tsx — org settings → Connections.
//
// THIS ORGANIZATION's side of mail only: its network identity, and the hubs
// it connects out to. Hosting a hub is a property of the INSTALLATION — one
// installation hosts at most one hub — and lives in App settings → Mail hub
// (canvas/hosthub.tsx).
//
// The model here is the mail hub's own (orgtree-mailhub): the organization
// holds a self-issued SECRET; its address ends in the secret's fingerprint;
// hubs are joined by address alone (joining is open, ADDRESSES are owned);
// the client daemon keeps retrying forever, so "not reachable right now" is
// a status, never an error that blocks configuration. Changes apply
// immediately — hub membership is operational state, not a form draft.

import { openPhonePanel } from './phonelink'
import { RemoteAccess } from './remoteaccess'
import { useEffect, useMemo, useRef, useState } from 'react'
import { SetBlock, SetGroup, SetRow, SetToggle } from './settingskit'
import { acceptHubInviteFile, deleteHubToken, getNetRecent, getOrgNet, probeHub, probeHubWithToken, redeemHubInvite, retryHub, saveSettings, setHubToken, type HubProbeResult } from '../api'
import { INVITE_FILE_ACCEPT, parseInviteFilePreview, readBrowserInviteFile } from '../lib/inviteFile'
import { openInviteFileDialog } from './invitefiledialog'
import type { HubFeed, NetHub, TreePayload, ToastFn } from '../types'
import { CloseIcon } from '../icons'
import { PinFrame } from './modalpin'
import { ConnectionList, NO_RECENCY, hubDotTitle, toRecency, type Recency } from './connectionlist'
import { parseNetKind } from './netmentions'
import { hubListControls, useOrgBlocks } from './orgblocks'

/** a hub without feeds of the org's: one empty list, so the rows' input keeps its identity */
const NO_FEEDS: HubFeed[] = []

export function ConnectionsPanel({ tree, toast, close }: {
  tree: TreePayload; toast: ToastFn; close: () => void
}) {
  const [adding, setAdding] = useState('')
  return <PinFrame kind="connections" title="Connections" panel="settings wide" close={close}>
    <h3>Connections</h3>
    <Connections tree={tree} toast={toast} adding={adding} setAdding={setAdding} />
  </PinFrame>
}

const friendlyTokenError = (code?: string | null): string => {
  switch (code) {
    case 'hub_token_required': return 'Access token required'
    case 'hub_token_invalid': return 'Access token invalid'
    case 'hub_token_revoked': return 'Access token revoked'
    case 'hub_token_expired': return 'Access token expired'
    case 'hub_token_scope': return 'Read-only operator token — enter a member token'
    case 'hub_token_unreadable': return 'Access token unreadable after machine move — re-enter token'
    default: return 'Access token required'
  }
}

const formatProbeStatus = (r: HubProbeResult): string => {
  if (!r.ok) return 'Not answering right now. You can still add it: mail queues and delivery starts when it comes up.'
  const parts = [`Reachable — ${r.name || 'unnamed hub'} answered.`]
  if (r.secure) parts.push('This hub requires an access token.')
  if (r.token) {
    if (r.token.valid) {
      parts.push(r.token.kind === 'operator'
        ? 'Token valid (operator — read-only; enter a member token for client connections).'
        : `Token valid (${r.token.kind || 'member'}).`)
    } else {
      parts.push(`Token rejected (${friendlyTokenError(r.token.code || 'hub_token_invalid')}).`)
    }
  }
  return parts.join(' ')
}

/** One hub row's status, in words. The ladder is the V1 hub's own:
 *  connected / token hold / retrying — why / connecting… / disabled. */
export const hubStatusText = (h: NetHub): string =>
  h.connected ? `Connected · ${hubVersionText(h)}`
    : !h.enabled ? 'Disabled'
      : h.token_error ? (h.token_error_detail || friendlyTokenError(h.token_error))
        : h.error ? `Retrying — ${h.error}` : 'Connecting…'

/** The version a connected hub reports (user request 2026-10-08); a hub that
 *  reports none (mail hub v1) reads as unknown. */
export const hubVersionText = (h: NetHub): string => `hub version ${h.version || 'unknown'}`

/** A roster entry's client kind suffix, when it is not a bare organization. */
export const peerKindText = (kind?: string): string => {
  const raw = (kind ?? '').trim()
  if (!raw) return ''
  const parsed = parseNetKind(raw)
  if (parsed.kind === 'org') return parsed.subtype ? ` (${parsed.subtype})` : ''
  if (parsed.kind === 'chat') return parsed.subtype ? ` (${parsed.subtype})` : ' (agent)'
  if (parsed.kind === 'person') return parsed.subtype ? ` (${parsed.subtype})` : ' (person)'
  if (parsed.kind === 'system') return parsed.subtype ? ` (${parsed.subtype})` : ' (system)'
  return ` (${parsed.rawKind})`
}

/** The newest mail this org exchanged with each address its hubs list: the
 *  Connections lists' sort key (USER 2026-10-29 m3e3829f0bf18 "ordered by most
 *  recent correspondence with the org"). Read when the tab opens and again
 *  when the org's mail moves or a roster grows; a failed read keeps the order
 *  already shown. */
export function useNetRecent(slug: string, tree: TreePayload): Recency {
  const [recent, setRecent] = useState<Recency>(NO_RECENCY)
  const inbox = tree.org_inbox
  const key = [inbox?.total ?? '', inbox?.entries?.at(-1)?.id ?? '',
    (tree.net?.hubs ?? []).map(h => h.roster?.length ?? 0).join(',')].join('|')
  useEffect(() => {
    let alive = true
    getNetRecent(slug).then(r => { if (alive) setRecent(toRecency(r?.recent)) }, () => { /* keep what is shown */ })
    return () => { alive = false }
  }, [slug, key])
  return recent
}

export function Connections({ tree, toast, adding, setAdding }: {
  tree: TreePayload; toast: ToastFn; adding: string; setAdding: (value: string) => void
}) {
  const hubs = tree.net?.hubs ?? []
  const recent = useNetRecent(tree.slug, tree)
  // Mail hub feeds (4.14.0): each hub's list carries the feeds of that hub the org uses (connectionlist.tsx)
  const feeds = tree.org_inbox?.feeds
  const feedsOf = useMemo(() => {
    const by = new Map<string, HubFeed[]>()
    for (const f of feeds ?? []) if (!f.gone) by.set(f.hub, [...(by.get(f.hub) ?? []), f])
    return (hub: string) => by.get(hub) ?? NO_FEEDS
  }, [feeds])
  // Mail hub 2.6.0: each row's red × blocks for this org (USER 2026-11-25 21:50:37Z m706c3054c21d)
  const blocks = useOrgBlocks(tree.slug, JSON.stringify(hubs.map(h => [h.blocks, h.blocked_by])),
    message => { if (message) toast([`error: ${message}`]) })
  const [busy, setBusy] = useState(false)
  const [secret, setSecret] = useState('')
  const address = tree.net?.slug ?? ''
  const apply = async (patch: Parameters<typeof saveSettings>[1], note: string) => {
    setBusy(true)
    try {
      const result = await saveSettings(tree.slug, patch)
      toast(result.warnings?.length ? result.warnings : [note])
      return true
    } catch (e) { toast([`error: ${(e as Error).message}`]); return false }
    finally { setBusy(false) }
  }
  const settings = hubs.filter(h => h.id !== 'local').map(h => ({ id: h.id, address: h.address, enabled: h.enabled }))
  const copy = (value: string, note: string) => {
    navigator.clipboard.writeText(value)
      .then(() => toast([note]))
      .catch(() => toast(['error: copy is unavailable; select the text and copy it']))
  }
  const remove = (h: NetHub) => {
    // destructive actions state their scope first (a working connection or
    // queued mail is real state, not a form value)
    if (h.connected || h.queued > 0) {
      const scope = [
        h.connected ? 'a WORKING connection' : '',
        h.queued > 0 ? `${h.queued} queued outgoing message(s), which move to another enabled connection or wait with nowhere to go` : '',
      ].filter(Boolean).join(' and ')
      if (!window.confirm(`Remove ${h.name || h.address}? This removes ${scope}. The organization's address and identity are not affected.`)) return
    }
    void apply({ net_hubs: settings.filter(x => x.id !== h.id) }, 'Connection removed')
  }
  return <>
    <SetGroup title="This organization's address">
      <SetRow label={<span className="mono-sm">{address || 'Not connected'}</span>}
        hint="Peers on any hub reach this organization at this address. It never changes.">
        {address && <button type="button" onClick={() => copy(address, 'Organization address copied')}>Copy address</button>}
      </SetRow>
      <SetRow label={secret ? <span className="mono-sm">{secret}</span> : 'Secret'}
        hint="The secret is the address's ownership — losing it loses the address; nobody can restore it. It never reaches an agent. Keep a copy somewhere safe if this organization's address matters to you.">
        {!secret && <button type="button" disabled={!address} onClick={() => {
          getOrgNet(tree.slug)
            .then(r => setSecret(r.identity?.secret || '(none)'))
            .catch(e => toast([`error: ${(e as Error).message}`]))
        }}>Reveal secret…</button>}
        {secret && <>
          <button type="button" onClick={() => copy(secret, 'Secret copied')}>Copy</button>
          <button type="button" onClick={() => setSecret('')}>Hide</button>
        </>}
      </SetRow>
    </SetGroup>
    <SetGroup title="This computer's mail hub">
      <SetToggle label="Connect to this computer's mail hub" disabled={busy}
        checked={hubs.some(h => h.id === 'local')}
        onChange={next => { void apply({ net_autoconnect: next }, next ? "Connected to this computer's mail hub" : "Disconnected from this computer's mail hub") }}
        hint="Being connected means peers can mail this organization (and thereby start its agents). Read and send correspondence in Mail." />
      <SetRow label="Chat with this organization from your phone.">
        <button type="button" className="primary" onClick={() => openPhonePanel(tree.slug)}>Connect your phone</button>
      </SetRow>
    </SetGroup>
    <SetGroup title="This organization's connections">
      {!hubs.length && <SetBlock hint="No connections configured." />}
      {hubs.map(h => <section key={h.id} className="connection-row">
        <SetRow label={<><span className={'oi-dot' + (h.connected ? ' ok' : '')} title={hubDotTitle(h)} />{' '}
          <b>{h.name || (h.id === 'local' ? 'This computer' : h.address)}</b></>}
          hint={<>{hubStatusText(h)}{h.id === 'local' && h.hidden ? ' · not seen yet' : ''}
            {h.id !== 'local' && <> · <span className="mono-sm">{h.address}</span></>}</>}>
          {h.queued > 0 && <span>{h.queued} queued</span>}
          {h.id !== 'local' && <button title="Remove connection" disabled={busy} onClick={() => remove(h)}><CloseIcon fontSize="inherit" /></button>}
        </SetRow>
        {h.id !== 'local' && <SetToggle label="Connection enabled" checked={h.enabled} disabled={busy}
          hint="Connect to this hub to send and receive mail."
          onChange={next => { void apply({ net_hubs: settings.map(x => x.id === h.id ? { ...x, enabled: next } : x) }, 'Connection updated') }} />}
        {h.id !== 'local' && <HubTokenControls slug={tree.slug} hub={h} toast={toast} />}
        {(h.stuck ?? 0) > 0 && <SetBlock><p className="oi-stuck" title={h.stuck_err}>⚠ {h.stuck} failing — {h.stuck_err}</p></SetBlock>}
        {h.roster?.length || feedsOf(h.id).length ? <SetBlock><ConnectionList rows={h.roster ?? []} recent={recent} {...hubListControls(h, blocks)}
          feeds={feedsOf(h.id)} hubName={h.name || (h.id === 'local' ? 'This computer' : h.address)}
          label={`Connections on ${h.name || (h.id === 'local' ? 'this computer' : h.address)}`} /></SetBlock>
          : h.connected ? <SetBlock hint="No other organizations on this hub yet." /> : null}
      </section>)}
    </SetGroup>
    <AddHub slug={tree.slug} address={adding} setAddress={setAdding} toast={toast}
      current={settings} busy={busy} apply={apply} />
    <p className="dim set-foot">Connection changes apply immediately; hub names are discovered on connect.</p>
    <RemoteAccess slug={tree.slug} name={tree.name} toast={toast} />
  </>
}

/** Per-hub access token & invite controls (Mail hub 2.10.0). Available on both
 *  open and secure external hubs so operators can stage and test tokens before
 *  enabling enforcement. */
function HubTokenControls({ slug, hub, toast }: { slug: string; hub: NetHub; toast: ToastFn }) {
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState('')
  const [working, setWorking] = useState(false)
  const [note, setNote] = useState('')
  const fileRef = useRef<HTMLInputElement>(null)
  const isInvite = draft.trim().startsWith('mhi1_')
  const hintText = hub.token_unreadable
    ? 'Stored token unreadable after machine move — enter a new token or invite code.'
    : hub.token_error
      ? (hub.token_error_detail || friendlyTokenError(hub.token_error))
      : hub.token_set
        ? `Token saved${hub.token_hint ? ` (${hub.token_hint})` : ''}.`
        : 'No access token stored. You can stage a token or import an invite file even while this hub is open.'

  const importFileForRow = async (file: File | null | undefined) => {
    if (!file) return
    setWorking(true); setNote('')
    try {
      const read = await readBrowserInviteFile(file)
      if (!read.ok) { setNote(read.error); return }
      const parsed = parseInviteFilePreview(read.text)
      if (!parsed.ok) { setNote(parsed.error); return }
      const res = await acceptHubInviteFile(slug, read.text, hub.address)
      const label = res.hub_name ? `${res.hub_name} (${res.address})` : res.address
      toast([res.reenabled ? `Invite redeemed and re-enabled ${label}` : `Invite redeemed and access token saved for ${label}`])
      setEditing(false); setDraft('')
    } catch (e) { setNote((e as Error).message) }
    finally { setWorking(false) }
  }

  const testCurrent = async (candidate?: string) => {
    setWorking(true); setNote('')
    try {
      const r = candidate ? await probeHubWithToken(hub.address, candidate) : await probeHubWithToken(hub.address)
      setNote(formatProbeStatus(r))
    } catch (e) { setNote(`Test failed: ${(e as Error).message}`) }
    finally { setWorking(false) }
  }

  const saveDraft = async () => {
    const val = draft.trim()
    if (!val) return
    setWorking(true); setNote('')
    try {
      if (val.startsWith('mhi1_')) {
        await redeemHubInvite(hub.address, val)
        toast(['Invite redeemed and access token saved'])
      } else {
        await setHubToken(hub.address, val)
        toast(['Access token saved'])
      }
      setDraft(''); setEditing(false)
    } catch (e) { setNote((e as Error).message) }
    finally { setWorking(false) }
  }

  const removeToken = async () => {
    setWorking(true); setNote('')
    try {
      await deleteHubToken(hub.address)
      toast(['Access token removed'])
    } catch (e) { setNote((e as Error).message) }
    finally { setWorking(false) }
  }

  const retry = async () => {
    setWorking(true); setNote('')
    try {
      await retryHub(hub.address)
      toast(['Retrying hub connection'])
    } catch (e) { setNote((e as Error).message) }
    finally { setWorking(false) }
  }

  return <div
    onDragOver={e => { if (e.dataTransfer?.types?.includes('Files')) e.preventDefault() }}
    onDrop={e => {
      const f = e.dataTransfer?.files?.[0]
      if (!f) return
      e.preventDefault()
      void importFileForRow(f)
    }}>
    <input ref={fileRef} type="file" accept={INVITE_FILE_ACCEPT} hidden
      onChange={e => { const f = e.target.files?.[0]; e.target.value = ''; void importFileForRow(f) }} />
    <SetRow label="Access token" hint={hintText}>
      <button type="button" disabled={working} onClick={() => fileRef.current?.click()}>Invite file…</button>
      <button type="button" disabled={working} onClick={() => { setEditing(v => !v); setNote('') }}>
        {hub.token_set ? 'Change token' : 'Set token'}
      </button>
      <button type="button" disabled={working} onClick={() => { void testCurrent() }}>Test</button>
      {hub.token_error && !hub.token_unreadable && <button type="button" disabled={working} onClick={() => { void retry() }}>Retry</button>}
      {(hub.token_set || hub.token_unreadable) && <button type="button" disabled={working} onClick={() => { void removeToken() }}>Remove</button>}
    </SetRow>
    {editing && <SetBlock hint="Paste a member access token (mht1_…) or redeem an invite code (mhi1_…).">
      <div className="row" style={{ alignItems: 'center' }}>
        <input type="password" style={{ flex: 1 }} data-streamer-field="secret"
          aria-label="Hub access token or invite code"
          placeholder="mht1_… token or mhi1_… invite code"
          value={draft} onChange={e => { setDraft(e.target.value); setNote('') }} />
        {!isInvite && <button type="button" disabled={working || !draft.trim()} onClick={() => { void testCurrent(draft.trim()) }}>Test</button>}
        <button type="button" className="primary" disabled={working || !draft.trim()} onClick={() => { void saveDraft() }}>
          {isInvite ? 'Redeem invite' : 'Save token'}
        </button>
        <button type="button" disabled={working} onClick={() => { setEditing(false); setDraft(''); setNote('') }}>Cancel</button>
      </div>
    </SetBlock>}
    {note && <SetBlock hint={<span role="status">{note}</span>} />}
  </div>
}

/** Add a hub by address — with a TEST that never gates. The daemon retries
 *  forever, so an unreachable hub is still addable (mail queues until it
 *  answers); the test exists so a typo is caught while the field is still
 *  on screen, and its failure names the stage that failed. */
export function AddHub({ slug, address, setAddress, toast, current, busy, apply }: {
  slug: string; address: string; setAddress: (address: string) => void; toast: ToastFn
  current: { id: string; address: string; enabled: boolean }[]
  busy: boolean
  apply: (patch: { net_hubs: { address: string; enabled: boolean }[] }, note: string) => Promise<boolean>
}) {
  const [probing, setProbing] = useState(false)
  const [probe, setProbe] = useState('')
  const [showSecret, setShowSecret] = useState(false)
  const [secret, setSecret] = useState('')
  const [savingSecret, setSavingSecret] = useState(false)
  const [importingFile, setImportingFile] = useState(false)
  const currentAddress = useRef(address)
  currentAddress.current = address
  const pickInviteFile = () => {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = INVITE_FILE_ACCEPT
    input.onchange = () => {
      const f = input.files?.[0]
      void importInvite(f)
    }
    input.click()
  }
  const importInvite = async (file: File | null | undefined) => {
    if (!file) return
    setImportingFile(true); setProbe('')
    try {
      const read = await readBrowserInviteFile(file)
      if (!read.ok) { setProbe(read.error); return }
      const parsed = parseInviteFilePreview(read.text)
      if (!parsed.ok) { setProbe(parsed.error); return }
      if (parsed.preview.hubs.length === 0) {
        // Address-less file (or legacy admin JSON): prompt for hub address first ("connect first").
        openInviteFileDialog({
          fileName: file.name,
          content: read.text,
          lockedOrg: slug,
          defaultOrg: slug,
          onJoined: msg => toast([msg]),
        })
        return
      }
      const res = await acceptHubInviteFile(slug, read.text)
      const label = res.hub_name ? `${res.hub_name} (${res.address})` : res.address
      const msg = res.reenabled
        ? `Invite redeemed and re-enabled ${label}`
        : res.already_connected
          ? `Invite redeemed and updated access token for ${label}`
          : `Joined ${label}`
      toast([msg])
      setAddress(''); setProbe(''); setSecret(''); setShowSecret(false)
    } catch (err) {
      setProbe((err as Error).message)
    } finally {
      setImportingFile(false)
    }
  }
  const test = async () => {
    setProbing(true); setProbe('')
    const tested = address.trim()
    const trimmedSecret = secret.trim()
    try {
      const r = trimmedSecret && !trimmedSecret.startsWith('mhi1_')
        ? await probeHubWithToken(tested, trimmedSecret)
        : await probeHub(tested)
      if (currentAddress.current.trim() !== tested) return
      if (r.ok && r.address) setAddress(r.address)
      if (r.ok && r.secure) setShowSecret(true)
      setProbe(formatProbeStatus(r))
    } catch (e) {
      if (currentAddress.current.trim() === tested) setProbe(`The test itself failed (${(e as Error).message}) — the address was not changed.`)
    } finally { setProbing(false) }
  }
  return <SetGroup title="Add a mail hub">
    <form className="connection-setup connect-hub"
      onDragOver={e => { if (e.dataTransfer?.types?.includes('Files')) e.preventDefault() }}
      onDrop={e => {
        const f = e.dataTransfer?.files?.[0]
        if (!f) return
        e.preventDefault()
        void importInvite(f)
      }}
      onSubmit={async e => {
      e.preventDefault()
      const trimmed = address.trim()
      if (!trimmed) return
      const trimmedSecret = secret.trim()
      if (trimmedSecret) {
        setSavingSecret(true)
        try {
          if (trimmedSecret.startsWith('mhi1_')) await redeemHubInvite(trimmed, trimmedSecret)
          else await setHubToken(trimmed, trimmedSecret)
        } catch (err) {
          toast([`error: ${(err as Error).message}`])
          setSavingSecret(false)
          return
        }
        setSavingSecret(false)
      }
      if (await apply({ net_hubs: [...current, { address: trimmed, enabled: true }] }, 'Hub added — connecting')) {
        setAddress(''); setProbe(''); setSecret(''); setShowSecret(false)
      }
    }}>
      <SetRow label="Join with an invite file"
        hint="Import or drop a .mailhub-invite file here to add the hub, redeem the invite, and save the token in one step.">
        <button type="button" className="primary" disabled={busy || importingFile} onClick={pickInviteFile}>
          {importingFile ? 'Importing…' : 'Import invite file…'}
        </button>
      </SetRow>
      <SetBlock label="Hub address"
        hint="A bare host tries ports 7370, 7378 and 7371 and https together. An explicit port or URL is used as typed.">
        <div className="row" style={{ alignItems: 'center' }}>
          <input style={{ flex: 1 }} required value={address} aria-label="Hub address" onChange={e => { setAddress(e.target.value); setProbe('') }}
            placeholder="http://host:7370 or https://hub.example" />
          <button type="button" disabled={probing || !address.trim()} onClick={() => { void test() }}>{probing ? 'Testing…' : 'Test'}</button>
          <button type="submit" disabled={busy || savingSecret || !address.trim()}>Add</button>
        </div>
      </SetBlock>
      {!showSecret && <SetBlock>
        <button type="button" className="linkish" onClick={() => setShowSecret(true)}>Add access token or invite code</button>
      </SetBlock>}
      {showSecret && <SetBlock label="Access token or invite code"
        hint="Optional for open hubs (lets you stage a token before access tokens are enabled). Paste a member token (mht1_…) or invite code (mhi1_…).">
        <div className="row" style={{ alignItems: 'center' }}>
          <input type="password" style={{ flex: 1 }} data-streamer-field="secret"
            aria-label="Access token or invite code"
            placeholder="mht1_… token or mhi1_… invite code"
            value={secret} onChange={e => setSecret(e.target.value)} />
          <button type="button" onClick={() => { setShowSecret(false); setSecret('') }}>Hide</button>
        </div>
      </SetBlock>}
      {probe && <SetBlock hint={<span role="status">{probe}</span>} />}
    </form>
  </SetGroup>
}
