// Opening an invite to another computer's Orgtree (docs/rust-engine/orgtree-invites.md, "Opening one"). The window says what the
// file gives, where it leads and what connecting means. Nothing is sent before Connect is pressed: until then only
// this computer's own engine has read the file.
import { useEffect, useState } from 'react'
import { desktop, nativeWindows } from '../desktop'
import { LockIcon, LockOpenIcon, WarnIcon } from '../icons'
import { remoteOfOrg, useRemotes } from '../remotes'
import { acceptInvite, doneSentence, givesSentence, inviteTime, lookAtInvite, netWord, type InviteDone, type InviteLook } from '../orgtreeinvites'
import { AccessBadge } from './accessbadge'
import { ProviderDialog } from './providerdialog'
import { SetBlock, SetRow } from './settingskit'

const message = (e: unknown): string => e instanceof Error ? e.message : String(e)

export interface OrgtreeInviteRequest {
  fileName?: string
  content?: string
  /** why the file could not be read at all */
  error?: string
  onDone?: (done: InviteDone) => void
}

/** Open an organization the way the Homepage does; nothing where there is no window to give it. */
const openOrg = (alias: string): void => { if (nativeWindows()) void desktop()?.requestOrg?.(alias) }

export function OrgtreeInviteDialog({ request, close, toast }: { request: OrgtreeInviteRequest; close: () => void; toast?: (items: string[]) => void }) {
  const { content = '', fileName } = request
  const [look, setLook] = useState<InviteLook | null>(null)
  const [error, setError] = useState(request.error ?? '')
  const [busy, setBusy] = useState(false)
  const [done, setDone] = useState<InviteDone | null>(null)
  useEffect(() => {
    if (request.error) return
    let alive = true
    lookAtInvite(content, fileName).then((v) => { if (alive) setLook(v) }, (e) => { if (alive) setError(message(e)) })
    return () => { alive = false }
  }, [content, fileName, request.error])

  if (done) return <InviteDonePage done={done} close={close} />
  if (!look) return <ProviderDialog title="Orgtree invite" busy={false} close={close}>
    <div className="ls-add orgtree-invite" role="group" aria-label="Orgtree invite">
      {fileName && <SetRow label="File"><span className="mono-sm">{fileName}</span></SetRow>}
      {error ? <p role="alert" className="ask-warn">{error}</p> : <p className="dim" role="status">Reading the invite...</p>}
      <div className="ls-actions"><button type="button" className="acct-secondary-btn" onClick={close}>Close</button></div>
    </div>
  </ProviderDialog>

  const where = look.install.name
  const full = look.access === 'full'
  // what this computer knows by itself; everything else is said after the other one was asked
  const stop = look.standing === 'own' ? 'This invite is for this computer\'s own Orgtree. Open it on the other computer.'
    : look.expired ? `This invite ran out on ${inviteTime(look.expires_at)}. Ask for a new one.` : ''
  const known = look.remote
  const connect = async () => {
    if (busy) return
    setBusy(true); setError('')
    try {
      const result = await acceptInvite(content, fileName)
      request.onDone?.(result)
      toast?.([doneSentence(result)])
      setDone(result)
    } catch (e) { setError(message(e)) } finally { setBusy(false) }
  }
  return <ProviderDialog title={`Connect to ${where}`} busy={busy} close={close}>
    <div className={'ls-add orgtree-invite' + (full ? ' full' : '')} role="group" aria-label={`Connect to ${where}`}>
      <SetBlock>
        <p className="orgtree-invite-gives"><AccessBadge access={look.access} /> {givesSentence(look)}</p>
        {known && <p className="dim">The file says it comes from {known.name}, which you're connected to. If {known.name} confirms that, {known.access === 'org' && full
          ? 'this raises that connection from org access to full access.' : known.access === 'full' ? 'nothing changes: you already have full access there.' : 'this adds the organizations you don\'t have there yet.'} If
          it doesn't, nothing is sent or changed.</p>}
      </SetBlock>
      <SetRow label={look.install.kind === 'headless' ? 'Orgtree engine' : 'Computer'}><b data-streamer-field="external">{where}</b></SetRow>
      {look.organizations.length > 0 && <SetRow label={full ? 'Organizations now' : 'Organizations'}><span>{look.organizations.join(', ')}</span></SetRow>}
      <SetRow label={look.addresses.length === 1 ? 'Address' : 'Addresses'}>
        <span className="orgtree-invite-addresses">{look.addresses.map((a) => <span key={a.url} className={'inv-line' + (a.encrypted ? '' : ' open')}>
          {a.encrypted ? <LockIcon fontSize="inherit" /> : <LockOpenIcon fontSize="inherit" />}
          <span><span className="mono-sm" data-streamer-field="ip">{a.url}</span> <span className="dim">{netWord(a)}</span></span>
        </span>)}</span>
      </SetRow>
      <SetRow label="Valid until"><span>{inviteTime(look.expires_at)}</span></SetRow>
      {look.note && <SetRow label="Note"><bdi>{look.note}</bdi></SetRow>}
      <SetBlock>
        <ul className="orgtree-invite-means">
          {full && look.install.kind === 'desktop' && <li>You can't invite others there or change its remote access. That stays with its owner.</li>}
          {full ? <li>You act there as its owner does: you can use and change its provider sign-ins, and its agents run commands on {where}.</li>
            : <li>The organizations keep running on {where}. Their agents and files stay there.</li>}
          <li>What you do there is recorded under this computer's name.</li>
          <li>Connecting doesn't open this computer to anyone.</li>
          <li>These details come from the file. Connect only if you know who sent it.</li>
        </ul>
      </SetBlock>
      {stop && <p role="alert" className="ask-warn">{stop}</p>}
      {error && <p role="alert" className="ask-warn">{error}</p>}
      {busy && <p className="dim" role="status">Connecting to {where}...</p>}
      <div className="ls-actions">
        {!stop && <button type="button" className="primary" disabled={busy} onClick={() => { void connect() }}>{known && known.access === 'org' && full ? 'Upgrade to full access' : 'Connect'}</button>}
        <button type="button" className="acct-secondary-btn" disabled={busy} onClick={close}>{stop ? 'Close' : 'Cancel'}</button>
      </div>
    </div>
  </ProviderDialog>
}

/** After connecting: its organizations as they come in, each with Open. */
function InviteDonePage({ done, close }: { done: InviteDone; close: () => void }) {
  const remote = useRemotes().find((r) => r.id === done.remote.id) ?? null
  const live = (remote?.orgs ?? []).filter((o) => !o.gone)
  const windowed = nativeWindows()
  // with org access the ones the invite named come first
  const shown = [...live].sort((a, b) => Number(done.organizations.includes(b.name)) - Number(done.organizations.includes(a.name)))
  return <ProviderDialog title={doneSentence(done)} busy={false} close={close}>
    <div className="ls-add orgtree-invite" role="group" aria-label="Connected">
      {done.remote.access && <SetBlock><p><AccessBadge access={done.remote.access} /></p></SetBlock>}
      {shown.length === 0 && <p className="dim" role="status">{remote?.state === 'connected' || !remote ? 'Its organizations appear in your list in a moment.' : 'Connecting...'}</p>}
      {shown.map((o) => <SetRow key={o.alias} label={o.name}>
        {windowed && <button type="button" onClick={() => { openOrg(o.alias); close() }}>Open</button>}
      </SetRow>)}
      <div className="ls-actions"><button type="button" className="acct-secondary-btn" onClick={close}>Done</button></div>
    </div>
  </ProviderDialog>
}

/** Is this organization on an engine this computer has full access to, or only org access? Null for a local one. */
export function useOrgAccess(slug: string | null): InviteLook['access'] | null {
  const remote = remoteOfOrg(useRemotes(), slug)
  return remote ? remote.access ?? (remote.scope === 'member' ? 'org' : 'full') : null
}

/** The warning a full invite carries wherever it is shown. */
export function FullAccessWarning({ text }: { text: string }) {
  return <p className="ask-warn orgtree-full-warning"><WarnIcon fontSize="inherit" /> {text}</p>
}
