// canvas/remoteaccess.tsx — org settings → Connections → Remote access:
// this desktop lets other computers open this organization
// (docs/rust-engine/remote-org.md, "A desktop as host").
//
// Built from the Connections tab's own group, rows and switch, the provider
// dialogs' frame and the shared confirmation. It is shown only where this
// computer can share: an organization of its own, on a desktop's own engine.
// An organization that is itself on a remote engine has no block (no chains),
// and neither has a standalone engine's page (it has client tokens for this).
import { Fragment, useEffect, useRef, useState, type ReactNode } from 'react'
import { SetBlock, SetGroup, SetRow, SetToggle } from './settingskit'
import { ConfirmModal } from './modals'
import { ProviderDialog } from './providerdialog'
import { ageTitle } from './listage'
import { RemoteIcon } from '../icons'
import { remoteOfOrg, useRemotes } from '../remotes'
import { addressAndCode, addressNote, addressToShare, onlyThisComputer, allowDoor, changeListening, listenOf, computerSeen, computersWord, connectedChip, doorTrouble, doorWord,
  getOrgAccess, getRemoteAccess, giveComputer, makeCode, removeDoorRules, revokeComputer, stopAllAccess, switchOrgAccess,
  turnOnOrgAccess, turnOnFullAccess, setFullAccess, changeComputer, makeScriptKey, anythingOpen, useRemoteAccess, validPort, type RemoteAccessView, type CodeView, type ComputerView, type DoorView, type ListenPatch, type OrgAccessView, type ScriptKey } from '../remoteaccess'
import { FullAccessWarning } from './orgtreeinvite'
import { openInvites, type Access, type OpenInvite } from '../orgtreeinvites'
import { AccessBadge } from './accessbadge'
import { AccessChoice, CreateInviteDialog, FULL_WARNING, OpenInvites, OrgTicks } from './orgtreeinvitemake'
import type { ToastFn } from '../types'

const message = (e: unknown): string => e instanceof Error ? e.message : String(e)
const time = (iso: string): string => {
  const at = new Date(iso)
  return Number.isNaN(at.getTime()) ? iso : at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
}
const day = (iso: string): string => {
  const at = new Date(iso)
  return Number.isNaN(at.getTime()) ? iso : at.toLocaleDateString([], { year: 'numeric', month: 'short', day: 'numeric' })
}

/** One computer in a list: the name others see, what it calls itself, and
 *  when it was here. Its own name is a host field, masked like an address. */
function Computer({ computer, children }: { computer: ComputerView; children: ReactNode }) {
  return <li>
    <span className="remote-computer-text">
      <AccessBadge access={computer.access ?? 'org'} /> <span data-streamer-field="external">{computer.label}</span>
      {computer.name !== computer.label && <span className="dim"> · <span data-streamer-field="ip">{computer.name}</span></span>}
      <span className="dim" title={ageTitle(computer.created_at)}> · added {day(computer.created_at)}</span>
      <span className="dim" title={ageTitle(computer.connected ? computer.connected_since : computer.last_seen_at)}> · {computerSeen(computer, time, day)}</span>
    </span>
    {children}
  </li>
}

/** What a computer may do here, changed without a new invite. */
function ChangeAccessDialog({ computer, overview, close, done }: { computer: ComputerView; overview: RemoteAccessView; close: () => void; done: (access: Access) => void }) {
  const shared = overview.orgs.filter((o) => o.on)
  const was = computer.access ?? 'org'
  const [access, setAccess] = useState<Access>(was)
  const [orgs, setOrgs] = useState(() => computer.orgs.filter((slug) => shared.some((o) => o.slug === slug)))
  const [sure, setSure] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const save = async () => {
    if (busy) return
    setBusy(true); setError('')
    try {
      if (access === 'full' && !overview.full?.on) {
        const refused = await turnOnFullAccess()
        if (refused) { setError(refused); return }
      }
      await changeComputer(computer.id, access === 'full' ? { access } : { access, orgs })
      done(access)
    } catch (e) { setError(message(e)) } finally { setBusy(false) }
  }
  return <ProviderDialog title={`Change access: ${computer.label}`} busy={busy} close={close}>
    <div className="ls-add remote-change" role="group" aria-label="Change access">
      <AccessChoice access={access} sure={sure || was === 'full'} busy={busy} change={setAccess} confirm={setSure} />
      {access === 'org' && (shared.length ? <OrgTicks shared={shared} orgs={orgs} busy={busy} change={setOrgs} />
        : <SetBlock><p className="ask-warn">No organization has remote access on. Turn it on in an organization's settings first.</p></SetBlock>)}
      <SetBlock><p className="dim">It needs no new invite. The computer is disconnected for a moment and comes back with its new access.</p></SetBlock>
      {error && <p className="ask-warn" role="alert">{error}</p>}
      <div className="ls-actions">
        <button type="button" className="primary" disabled={busy || (access === 'org' ? !orgs.length : was === 'full' || !sure)} onClick={() => { void save() }}>{busy ? 'Changing...' : 'Change'}</button>
        <button type="button" className="acct-secondary-btn" disabled={busy} onClick={close}>Cancel</button>
      </div>
    </div>
  </ProviderDialog>
}

const KEY_WARNING = 'Whoever has this key can do what you can here: open every organization, change the app settings and use the provider sign-ins. Agents that may run commands can read it from a file, too. It can\'t make other keys, invite anyone or change remote access.'

/** Names of settings in a sentence, in bold: "turns on This computer only" can't be read otherwise. */
const settingNames = (names: string[]) => names.map((name, i) => <Fragment key={name}>{i > 0 && ' and '}<b>{name}</b></Fragment>)

/** A full-access key for a script on this computer: shown once, valid until it is revoked in the list. Making one lets
 *  this computer listen on itself, and lets full access in, when they are off. */
function ScriptKeyDialog({ overview, toast, close }: { overview: RemoteAccessView; toast: ToastFn; close: () => void }) {
  const [name, setName] = useState('')
  const [sure, setSure] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [made, setMade] = useState<ScriptKey | null>(null)
  const listen = listenOf(overview)
  // the first thing that listens at all: Tailscale and the network would open with it
  const wider = !anythingOpen(overview) && (listen.tailscale || listen.lan)
  const url = `http://127.0.0.1:${overview.port}`
  const create = async () => {
    if (busy) return
    setBusy(true); setError('')
    try {
      if (!listen.local) {
        const result = await changeListening(overview, { local: true })
        if ('refused' in result) { setError(result.refused); return }
      }
      if (!overview.full?.on) {
        const refused = await turnOnFullAccess()
        if (refused) { setError(refused); return }
      }
      setMade(await makeScriptKey(name.trim()))
    } catch (e) { setError(message(e)) } finally { setBusy(false) }
  }
  const copy = (value: string, said: string) => {
    navigator.clipboard.writeText(value)
      .then(() => toast([said]))
      .catch(() => toast(['error: copy is unavailable; select the text and copy it']))
  }
  return <ProviderDialog title={made ? 'Key created' : 'Create key for a script'} busy={busy} close={close}>
    <div className="ls-add script-key" role="group" aria-label="Key for a script">
      {made ? <>
        <SetRow label="Key" hint="Copy it now. It isn't shown again.">
          <span className="chip mono" data-streamer-field="secret">{made.key}</span>
          <button type="button" onClick={() => copy(made.key, 'Key copied')}>Copy</button>
        </SetRow>
        <SetRow label="Address" hint="For programs on this computer.">
          <span className="chip mono" data-streamer-field="ip">{url}</span>
          <button type="button" onClick={() => copy(url, 'Address copied')}>Copy</button>
        </SetRow>
        <SetBlock><p>The script sends it as <span className="mono-sm">Authorization: Bearer (key)</span>. It works until you revoke {made.name} in the list of computers with full access.</p></SetBlock>
      </> : <>
        <SetRow label="Name" hint="Shown in the list of computers with full access, where you can revoke the key.">
          <input type="text" aria-label="Name" placeholder="Night shift" maxLength={100} value={name} disabled={busy} onChange={(e) => setName(e.target.value)} />
        </SetRow>
        <FullAccessWarning text={KEY_WARNING} />
        {(!listen.local || !overview.full?.on) && <SetBlock><p className="dim">This also turns on {settingNames([...(listen.local ? [] : ['This computer only']), ...(overview.full?.on ? [] : ['Let computers with full access in'])])}.</p></SetBlock>}
        {wider && <SetBlock><p className="dim">This computer will also listen on {settingNames([...(listen.tailscale ? ['Tailscale'] : []), ...(listen.lan ? ['This private network'] : [])])}, as chosen under <b>Where it listens</b>. If only scripts on this computer need it, turn on <b>This computer only</b> there and switch the others off first.</p></SetBlock>}
        <SetBlock><label className="access-sure"><input type="checkbox" checked={sure} disabled={busy} onChange={(e) => setSure(e.target.checked)} /> I keep this key as safe as a password</label></SetBlock>
      </>}
      {error && <p className="ask-warn" role="alert">{error}</p>}
      <div className="ls-actions">
        {made ? <button type="button" className="acct-secondary-btn" onClick={close}>Done</button> : <>
          <button type="button" className="primary" disabled={busy || !sure || !name.trim()} onClick={() => { void create() }}>{busy ? 'Creating...' : 'Create key'}</button>
          <button type="button" className="acct-secondary-btn" disabled={busy} onClick={close}>Cancel</button>
        </>}
      </div>
    </div>
  </ProviderDialog>
}
const changedWord = (computer: ComputerView, access: Access): string => `${computer.label} has ${access === 'full' ? 'full' : 'org'} access now`

/** The Remote access block of one organization. Nothing where this computer
 *  cannot share it. */
export function RemoteAccess({ slug, name, toast }: { slug: string; name: string; toast: ToastFn }) {
  const overview = useRemoteAccess()
  const remote = remoteOfOrg(useRemotes(), slug)
  const shared = overview?.orgs.find((o) => o.slug === slug)
  const [view, setView] = useState<OrgAccessView | null>(null)
  const [busy, setBusy] = useState(false)
  const [note, setNote] = useState('')
  const [adding, setAdding] = useState(false)
  const [scripting, setScripting] = useState(false)
  const [inviting, setInviting] = useState(false)
  const [invites, setInvites] = useState<OpenInvite[]>([])
  const [revoking, setRevoking] = useState<ComputerView | null>(null)
  const [changing, setChanging] = useState<ComputerView | null>(null)
  const offered = !!overview && !!shared && !remote
  // the list is read again when anything it shows moved: the switch, who has
  // the organization, who is connected, the door, the firewall
  const moved = offered ? JSON.stringify([shared?.on, shared?.computers, shared?.connected_now.map((c) => c.id),
    overview?.full, overview?.door.state, overview?.door.addresses.map((a) => a.url), overview?.door.firewall?.state]) : ''
  useEffect(() => {
    if (!offered) return
    let alive = true
    getOrgAccess(slug).then((v) => { if (alive) setView(v) }, () => { /* keep what is shown */ })
    openInvites().then((v) => { if (alive) setInvites(v.invites) }, () => { /* keep what is shown */ })
    return () => { alive = false }
  }, [slug, offered, moved])
  if (!overview || !shared || remote) return null
  const door = overview.door
  const on = shared.on
  const act = async (what: () => Promise<void>) => {
    if (busy) return
    setBusy(true); setNote('')
    try { await what() } catch (e) { setNote(message(e)) } finally { setBusy(false) }
  }
  const turn = (next: boolean) => act(async () => {
    if (next) {
      const result = await turnOnOrgAccess(slug)
      if ('refused' in result) { setNote(result.refused); return }
      setView(result.view)
      toast(['Computers you add can now open this organization'])
      return
    }
    // a destructive action states its scope first: people may be working through this
    if (shared.connected > 0 && !window.confirm(`Stop letting other computers open ${name}? `
      + `${shared.connected === 1 ? 'The computer that is connected loses' : `The ${shared.connected} computers that are connected lose`} it at once. `
      + 'The list of computers stays, so turning this on again lets them back in.')) return
    setView(await switchOrgAccess(slug, false))
    toast(['Other computers can no longer open this organization'])
  })
  const allow = () => act(async () => {
    const refused = await allowDoor(door)
    if (refused) { setNote(refused); return }
    setView(await getOrgAccess(slug, true))
  })
  const revoke = (computer: ComputerView) => act(async () => {
    await revokeComputer(computer.id)
    setView(await getOrgAccess(slug))
    toast([`${computer.label} was revoked`])
  })
  const copy = (value: string, said: string) => {
    navigator.clipboard.writeText(value)
      .then(() => toast([said]))
      .catch(() => toast(['error: copy is unavailable; select the text and copy it']))
  }
  const trouble = on ? doorTrouble(door) : null
  const computers = view?.computers ?? []
  return <SetGroup title="Remote access">
    <SetToggle label="Let other computers open this organization" checked={on} disabled={busy}
      onChange={(next) => { void turn(next) }}
      hint="A computer you add can use this organization as you do. Through its agents it can run commands and read or change files on this computer with your account's rights, as if it had signed in over SSH: add only computers you would trust with this whole computer." />
    {note && <SetBlock><p className="ask-warn remote-access-note" role="alert">{note}</p></SetBlock>}
    {trouble && <SetBlock><p className="ask-warn remote-access-door" role="status">{trouble}</p></SetBlock>}
    {on && door.firewall?.state === 'missing' && <SetRow label="Windows Firewall is blocking this"
      hint="Other computers cannot reach this one until Windows Firewall lets them in. Windows asks for an administrator's permission.">
      <button type="button" disabled={busy} onClick={() => { void allow() }}>Allow</button>
    </SetRow>}
    {on && door.addresses.map((address) => <SetRow key={address.url}
      label={address.kind === 'lan' ? 'Address on this private network' : 'Address'} hint={addressNote(address)}>
      <span className="chip mono" data-streamer-field="ip">{address.url}</span>
      <button type="button" onClick={() => copy(address.url, 'Address copied')}>Copy</button>
    </SetRow>)}
    {on && <SetBlock label="Computers" hint={computers.length ? undefined : 'No computer has this organization yet.'}>
      {computers.length > 0 && <ul className="remote-people remote-computers" aria-label="Computers that can open this organization">
        {computers.map((computer) => <Computer key={computer.id} computer={computer}>
          {overview.full && <button type="button" disabled={busy} onClick={() => setChanging(computer)}>Change access...</button>}
          <button type="button" disabled={busy} onClick={() => setRevoking(computer)}>Revoke</button>
        </Computer>)}
      </ul>}
    </SetBlock>}
    {on && <OpenInvites invites={invites.filter((i) => i.access === 'full' || i.orgs.some((o) => o.slug === slug))} busy={busy} changed={setInvites} fail={setNote} />}
    {on && <SetRow label="Let another computer in" hint="Send the invite file to one person. They open it in Orgtree, see what it gives, and connect.">
      <button type="button" className="primary" disabled={busy || !view} onClick={() => setInviting(true)}>Create invite file...</button>
    </SetRow>}
    {on && <SetRow label="By hand" hint="With this computer's address and a one-time code, or for a computer you already added.">
      <button type="button" disabled={busy || !view} onClick={() => setAdding(true)}>Add a computer...</button>
      {overview.full && <button type="button" disabled={busy} onClick={() => setScripting(true)}>Create key for a script...</button>}
    </SetRow>}
    {scripting && <ScriptKeyDialog overview={overview} toast={toast} close={() => setScripting(false)} />}
    {inviting && <CreateInviteDialog slug={slug} shared={overview.orgs.filter((o) => o.on)} door={door} fullOn={overview.full?.on} toast={toast} close={() => setInviting(false)}
      made={() => { openInvites().then((v) => setInvites(v.invites), () => { /* the list is read again with the next change */ }) }} />}
    {adding && view && <AddComputerDialog slug={slug} view={view} door={door} toast={toast}
      close={() => setAdding(false)} changed={setView} />}
    {changing && <ChangeAccessDialog computer={changing} overview={overview} close={() => setChanging(null)}
      done={(access) => { toast([changedWord(changing, access)]); setChanging(null); getOrgAccess(slug).then(setView, () => { /* it is read again with the next change */ }) }} />}
    {revoking && <ConfirmModal title={`Revoke ${revoking.label}?`}
      body={<p>It is disconnected at once and can no longer open {revoking.access === 'full' ? 'anything on this computer' : revoking.orgs.length > 1
        ? `any of the ${revoking.orgs.length} organizations it has on this computer` : 'this organization'}.
        To let it back in, add it again with a new code.</p>}
      confirmLabel="Revoke" close={() => setRevoking(null)}
      onConfirm={() => { const computer = revoking; setRevoking(null); void revoke(computer) }} />}
  </SetGroup>
}

/** Add a computer: this computer's address and a one-time code for the other
 *  computer's "Add a remote engine" dialog; or, for a computer that already
 *  has another organization here, this one at once and with no code. */
export function AddComputerDialog({ slug, view, door, toast, close, changed }: {
  slug: string; view: OrgAccessView; door: DoorView; toast: ToastFn; close: () => void; changed: (view: OrgAccessView) => void
}) {
  const [code, setCode] = useState<CodeView | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [known, setKnown] = useState(view.known)
  // one code for one opening of the dialog (a second mount of the same dialog asks for none)
  const asked = useRef(false)
  useEffect(() => {
    if (asked.current) return
    asked.current = true
    makeCode(slug).then(setCode, (e) => setError(message(e)))
  }, [slug])
  // never 127.0.0.1: to the other computer that is itself (`addressToShare`)
  const url = addressToShare(door)?.url ?? ''
  const tunnel = onlyThisComputer(door)
  const copy = (value: string, said: string) => {
    navigator.clipboard.writeText(value)
      .then(() => toast([said]))
      .catch(() => toast(['error: copy is unavailable; select the text and copy it']))
  }
  const give = async (computer: ComputerView) => {
    if (busy) return
    setBusy(true); setError(null)
    try {
      const next = await giveComputer(slug, computer.id)
      changed(next)
      setKnown(next.known)
      toast([`${computer.label} can now open this organization`])
    } catch (e) { setError(message(e)) } finally { setBusy(false) }
  }
  return (
    <ProviderDialog title="Add a computer" busy={busy} close={close}>
      <div className="ls-add remote-add" role="group" aria-label="Add a computer">
        <SetRow label="Address" hint="On the other computer: Add a remote engine, then this address.">
          {url ? <>
            <span className="chip mono" data-streamer-field="ip">{url}</span>
            <button type="button" onClick={() => copy(url, 'Address copied')}>Copy</button>
          </> : tunnel ? <span className="remote-tunnel-address">
            This computer listens only on itself, so send the address of your tunnel instead: the https address your
            proxy or tunnel gives you, or for an SSH tunnel <span className="mono">http://127.0.0.1:{door.port}</span>,
            which the other computer forwards here.
          </span> : <span className="dim">{doorTrouble(door) ?? 'This computer is not listening yet.'}</span>}
        </SetRow>
        <SetRow label="One-time code" hint={`It goes into the Token field there. Valid for ${view.limits.minutes} minutes, for one computer.`}>
          {code ? <>
            <span className="chip mono" data-streamer-field="secret">{code.code}</span>
            <button type="button" onClick={() => copy(code.code, 'Code copied')}>Copy</button>
          </> : !error && <span className="dim" role="status">Making a code...</span>}
        </SetRow>
        {code && url && <SetRow label="Both in one line" hint="To send to whoever sits at the other computer.">
          <span className="chip mono" data-streamer-field="secret">{addressAndCode(url, code.code)}</span>
          <button type="button" onClick={() => copy(addressAndCode(url, code.code), 'Address and code copied')}>Copy both</button>
        </SetRow>}
        {known.length > 0 && <SetBlock label="Or a computer you already added"
          hint="It has another organization of this computer. It gets this one at once, with no code.">
          <ul className="remote-people remote-computers" aria-label="Computers you already added">
            {known.map((computer) => <Computer key={computer.id} computer={computer}>
              <button type="button" disabled={busy} onClick={() => { void give(computer) }}>Give access</button>
            </Computer>)}
          </ul>
        </SetBlock>}
        {error && <p className="ask-warn remote-add-error" role="alert">{error}</p>}
        <div className="ls-actions">
          <button type="button" className="acct-secondary-btn" disabled={busy} onClick={close}>Done</button>
        </div>
      </div>
    </ProviderDialog>
  )
}

/** App settings -> Remote access: where this computer listens for the
 *  computers it let in, the organizations they can open, and the one button
 *  that ends all of it. The switches themselves are each organization's. */
export function RemoteAccessSettings({ toast }: { toast: ToastFn }) {
  const overview = useRemoteAccess()
  const [busy, setBusy] = useState(false)
  const [note, setNote] = useState('')
  const [port, setPort] = useState('')
  const [inviting, setInviting] = useState(false)
  const [scripting, setScripting] = useState(false)
  const [invites, setInvites] = useState<OpenInvite[]>([])
  const [changing, setChanging] = useState<ComputerView | null>(null)
  const [revoking, setRevoking] = useState<ComputerView | null>(null)
  const readInvites = () => openInvites().then((v) => setInvites(v.invites.filter((i) => i.access === 'full')), () => { /* keep what is shown */ })
  const moved = overview?.full ? JSON.stringify(overview.full) : ''
  useEffect(() => { if (moved) void readInvites() }, [moved])
  const current = overview?.port
  useEffect(() => { if (current !== undefined) setPort(String(current)) }, [current])
  // the owner looks: what is known of Windows Firewall is read again behind this
  const offered = !!overview
  useEffect(() => { if (offered) void getRemoteAccess().catch(() => { /* the pushed value stays */ }) }, [offered])
  if (!overview) return null
  const door = overview.door
  const shared = overview.orgs.filter((org) => org.on)
  const full = overview.full
  const open = anythingOpen(overview)
  const act = async (what: () => Promise<void>) => {
    if (busy) return
    setBusy(true); setNote('')
    try { await what() } catch (e) { setNote(message(e)) } finally { setBusy(false) }
  }
  const change = (patch: ListenPatch) => act(async () => {
    const result = await changeListening(overview, patch)
    if ('refused' in result) { setNote(result.refused); setPort(String(overview.port)); return }
    toast(['Remote access changed'])
  })
  const stop = () => act(async () => {
    // a computer that has several organizations, or all of them, is one computer
    const wide = full?.on ? full.computers.filter((c) => c.connected).map((c) => c.id) : []
    const connected = new Set([...shared.flatMap((org) => org.connected_now.map((c) => c.id)), ...wide]).size
    if (!window.confirm(`Stop all remote access? Other computers can no longer open ${full?.on ? 'anything here' : shared.length === 1 ? shared[0]!.name : `any of ${shared.length} organizations`}`
      + `${connected ? `, and ${connected === 1 ? 'the computer that is connected loses' : `the ${connected} computers that are connected lose`} it at once` : ''}. `
      + 'The lists of computers stay.')) return
    await stopAllAccess()
    toast(['Remote access is off for every organization'])
  })
  const allow = () => act(async () => {
    const refused = await allowDoor(door)
    if (refused) setNote(refused)
    else await getRemoteAccess(true)
  })
  const turnFull = (next: boolean) => act(async () => {
    if (next) {
      if (!window.confirm(`Let computers with full access in? ${FULL_WARNING}`)) return
      const refused = await turnOnFullAccess()
      if (refused) setNote(refused)
      return
    }
    const here = full?.computers.filter((c) => c.connected).length ?? 0
    if (here && !window.confirm(`Shut out the computers with full access? ${here === 1 ? 'The one that is connected loses' : `The ${here} that are connected lose`} it at once. The list stays.`)) return
    await setFullAccess(false)
  })
  const removeRules = () => act(async () => {
    const refused = await removeDoorRules()
    if (refused) { setNote(refused); return }
    await getRemoteAccess(true)
    toast(['The firewall rules for remote access were removed'])
  })
  const wanted = Number(port)
  const trouble = doorTrouble(door)
  const listen = listenOf(overview)
  return <>
    <SetGroup title="Remote access"
      subtitle={<>Other computers open the organizations you switch on, one by one, in each organization's settings under Connections.
        This is where <span data-streamer-field="ip">{overview.computer}</span> listens for them.</>}>
      <SetBlock label="Where it listens" hint="Choose one or more. Each is switched by itself." />
      <SetToggle label="Tailscale" checked={listen.tailscale} disabled={busy}
        onChange={(next) => { void change({ tailscale: next }) }}
        hint="Tailscale encrypts what travels. Both computers are signed in to the same tailnet." />
      <SetToggle label="This private network" checked={listen.lan} disabled={busy}
        onChange={(next) => { void change({ lan: next }) }}
        hint="Plain http, which is not encrypted: anyone on the network can read what travels, the token included. For a home network or a VPN you trust." />
      <SetToggle label="This computer only" checked={listen.local} disabled={busy}
        onChange={(next) => { void change({ local: next }) }}
        hint="For an SSH tunnel or a local https proxy (Caddy, cloudflared, ngrok) that hands connections on to 127.0.0.1. Nothing else can reach it, and it needs no firewall rule." />
      <SetRow label="Port" hint={`A number from 1024 to 65535. It is ${overview.default_port} unless another program has that one.`}>
        <input type="number" aria-label="Remote access port" min={1024} max={65535} value={port} disabled={busy}
          onChange={(e) => setPort(e.target.value)} />
        <button type="button" disabled={busy || !validPort(wanted) || wanted === overview.port}
          onClick={() => { void change({ port: wanted }) }}>Change</button>
      </SetRow>
      <SetRow label="Now">
        <span className={'chip' + (door.state === 'open' ? ' ok' : door.state === 'closed' ? '' : ' bad')}>{doorWord(door)}</span>
        {door.addresses.map((address) => <span key={address.url} className="chip mono" data-streamer-field="ip"
          title={addressNote(address)}>{address.url}</span>)}
      </SetRow>
      {trouble && <SetBlock><p className="ask-warn remote-access-door" role="status">{trouble}</p></SetBlock>}
      {open && door.firewall?.state === 'missing' && <SetRow label="Windows Firewall is blocking this"
        hint="Other computers cannot reach this one until Windows Firewall lets them in. Windows asks for an administrator's permission.">
        <button type="button" disabled={busy} onClick={() => { void allow() }}>Allow</button>
      </SetRow>}
      {!open && door.firewall?.present && <SetRow label="Windows Firewall still has the rules for remote access"
        hint="Nothing listens while no organization is shared. The rules can go; they are asked for again when you turn remote access on.">
        <button type="button" disabled={busy} onClick={() => { void removeRules() }}>Remove the rules</button>
      </SetRow>}
      {note && <SetBlock><p className="ask-warn remote-access-note" role="alert">{note}</p></SetBlock>}
    </SetGroup>
    {full && <SetGroup title="Full access" subtitle="Computers that may use all of this Orgtree: every organization, now and later, and the app settings.">
      <SetToggle label="Let computers with full access in" checked={full.on} disabled={busy} onChange={(next) => { void turnFull(next) }}
        hint="Give it only to someone you trust with this whole computer. They can't invite others or change remote access." />
      {full.computers.length > 0 && <SetBlock label="Computers with full access">
        <ul className="remote-people remote-computers" aria-label="Computers with full access">
          {full.computers.map((computer) => <Computer key={computer.id} computer={{ ...computer, access: 'full' }}>
            <button type="button" disabled={busy || !full.on} onClick={() => setChanging(computer)}>Change access...</button>
            <button type="button" disabled={busy} onClick={() => setRevoking(computer)}>Revoke</button>
          </Computer>)}
        </ul>
      </SetBlock>}
      {full.on && <OpenInvites invites={invites} busy={busy} changed={(all) => setInvites(all.filter((i) => i.access === 'full'))} fail={setNote} />}
      <SetRow label="Invite with full access" hint="An .orgtree-invite file for one person. They open it in Orgtree, see what it gives, and connect.">
        <button type="button" disabled={busy} onClick={() => setInviting(true)}>Create invite file...</button>
      </SetRow>
      <SetRow label="Key for a script" hint="For a program on this computer, for example a cron job that changes a setting at night. It works until you revoke it.">
        <button type="button" disabled={busy} onClick={() => setScripting(true)}>Create key for a script...</button>
      </SetRow>
      {scripting && <ScriptKeyDialog overview={overview} toast={toast} close={() => setScripting(false)} />}
      {inviting && <CreateInviteDialog shared={shared} door={door} fullOn={full.on} toast={toast} close={() => setInviting(false)} made={() => { void readInvites() }} />}
      {changing && <ChangeAccessDialog computer={changing} overview={overview} close={() => setChanging(null)}
        done={(access) => { toast([changedWord(changing, access)]); setChanging(null) }} />}
      {revoking && <ConfirmModal title={`Revoke ${revoking.label}?`} body={<p>It is disconnected at once and can no longer open anything on this computer. To let it back in, send it a new invite, or make a new key for a script.</p>}
        confirmLabel="Revoke" close={() => setRevoking(null)}
        onConfirm={() => { const it = revoking; setRevoking(null); void act(async () => { await revokeComputer(it.id); toast([`${it.label} was revoked`]) }) }} />}
    </SetGroup>}
    <SetGroup title="Organizations other computers can open">
      {shared.length === 0 && <SetBlock hint="None. The switch is in an organization's settings, under Connections." />}
      {shared.map((org) => <SetRow key={org.slug} label={org.name} hint="Its switch and its computers are in its settings, under Connections.">
        <span>{computersWord(org)}</span>
      </SetRow>)}
      <SetRow label="Stop all remote access" hint={`Turns every organization's switch ${full ? 'and full access ' : ''}off and stops listening. The lists of computers stay.`}>
        <button type="button" className="danger" disabled={busy || !open} onClick={() => { void stop() }}>Stop all remote access</button>
      </SetRow>
    </SetGroup>
  </>
}

/** The status strip's chip on the hosting desktop while other computers are
 *  connected to this organization: how many, who in the tooltip, and a click
 *  to the Remote access block. Nothing while nobody is. */
export function SharedChip({ slug, onOpen }: { slug: string; onOpen: () => void }) {
  const chip = connectedChip(useRemoteAccess()?.orgs.find((org) => org.slug === slug))
  if (!chip) return null
  return <span role="button" tabIndex={0} className="chip remote-chip shared-chip ok" style={{ cursor: 'pointer' }}
    title={`Connected to this organization from another computer: ${chip.title} — click for Remote access`}
    onClick={onOpen}
    onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onOpen() } }}>
    <RemoteIcon fontSize="inherit" /> {chip.text}
  </span>
}
