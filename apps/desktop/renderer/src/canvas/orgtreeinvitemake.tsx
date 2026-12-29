// The owner's side of invite files (docs/rust-engine/orgtree-invites.md, "Creating one"): the dialog that makes one, and
// the invites that are still open, under the computers in Org settings > Connections > Remote access.
import { useState } from 'react'
import { downloadInviteFile } from '../lib/inviteFile'
import { inviteTime, makeInvite, type Access, revokeInvite, type InviteMade, type OpenInvite, type Validity } from '../orgtreeinvites'
import { addressNote, doorTrouble, turnOnFullAccess, type DoorView, type SharedOrgView } from '../remoteaccess'
import type { ToastFn } from '../types'
import { AccessBadge } from './accessbadge'
import { ConfirmModal } from './modals'
import { FullAccessWarning } from './orgtreeinvite'
import { ProviderDialog } from './providerdialog'
import { SetBlock, SetRow } from './settingskit'

const message = (e: unknown): string => e instanceof Error ? e.message : String(e)
const VALID: { id: Validity; label: string }[] = [{ id: '1h', label: '1 hour' }, { id: '1d', label: '1 day' }, { id: '7d', label: '7 days' }]

export const FULL_WARNING = 'Whoever connects can do what you can here: open every organization, now and later, change the app settings and use the provider sign-ins. Their agents run commands on this computer with your account\'s rights. They can\'t invite others or change remote access.'

/** Which of the two kinds. Org access is chosen first; full access needs a yes of its own. */
export function AccessChoice({ access, sure, busy, change, confirm }: {
  access: Access; sure: boolean; busy: boolean; change: (access: Access) => void; confirm: (sure: boolean) => void
}) {
  return <>
    <SetBlock label="Access">
      <div className="access-choice" role="radiogroup" aria-label="Access">
        {(['org', 'full'] as const).map((kind) => <label key={kind}>
          <input type="radio" name="access-kind" checked={access === kind} disabled={busy} onChange={() => change(kind)} />
          <AccessBadge access={kind} /> <span>{kind === 'org' ? 'The organizations you choose, and no app settings' : 'All organizations, now and later, and the app settings'}</span>
        </label>)}
      </div>
    </SetBlock>
    {access === 'full' && <>
      <FullAccessWarning text={FULL_WARNING} />
      <SetBlock><label className="access-sure"><input type="checkbox" checked={sure} disabled={busy} onChange={(e) => confirm(e.target.checked)} /> I trust this person with my whole computer</label></SetBlock>
    </>}
  </>
}

/** The organizations a computer may open, to tick. */
export function OrgTicks({ shared, orgs, busy, change }: { shared: SharedOrgView[]; orgs: string[]; busy: boolean; change: (orgs: string[]) => void }) {
  return <SetBlock label="Organizations" hint="What the other computer can open. Organizations with remote access on are listed.">
    <ul className="orgtree-invite-orgs">{shared.map((o) => <li key={o.slug}><label>
      <input type="checkbox" checked={orgs.includes(o.slug)} disabled={busy}
        onChange={(e) => change(e.target.checked ? [...orgs, o.slug] : orgs.filter((s) => s !== o.slug))} /> {o.name}
    </label></li>)}</ul>
  </SetBlock>
}

/** Make an invite file. `shared`: this computer's organizations that other computers may open. `slug`: the one it was
 *  opened from; without it the dialog is App settings', which starts at full access. `fullOn`: the switch for full
 *  access; absent where the engine has none. */
export function CreateInviteDialog({ slug, shared, door, fullOn, toast, close, made }: {
  slug?: string; shared: SharedOrgView[]; door: DoorView; fullOn?: boolean; toast: ToastFn; close: () => void; made: () => void
}) {
  const [access, setAccess] = useState<Access>(slug ? 'org' : 'full')
  const [sure, setSure] = useState(false)
  const [orgs, setOrgs] = useState<string[]>(slug ? [slug] : [])
  const [valid, setValid] = useState<Validity>('1d')
  const [note, setNote] = useState('')
  const [address, setAddress] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [done, setDone] = useState<InviteMade | null>(null)
  // 127.0.0.1 is the other computer itself there: an address the door has only for a tunnel is no way in by itself
  const reachable = door.addresses.filter((a) => a.kind !== 'local')
  const create = async (owner: Document) => {
    if (busy) return
    setBusy(true); setError('')
    try {
      if (access === 'full' && !fullOn) {
        // the switch for full access goes on with the first invite to it: Windows may ask to let the door in
        const refused = await turnOnFullAccess()
        if (refused) { setError(refused); return }
      }
      const file = await makeInvite({ ...(access === 'org' ? { access, orgs } : { access }), valid, ...(note.trim() ? { note: note.trim() } : {}), ...(address.trim() ? { addresses: [address.trim()] } : {}) })
      downloadInviteFile(owner, file.file_name, file.content)
      // the code is in the file now and stays nowhere here
      setDone({ ...file, content: '' })
      made()
      toast(['Invite file created'])
    } catch (e) { setError(message(e)) } finally { setBusy(false) }
  }
  if (done) return <ProviderDialog title="Invite file created" busy={false} close={close}>
    <div className="ls-add orgtree-invite" role="group" aria-label="Invite file created">
      <SetBlock><p><AccessBadge access={done.invite.access} /> Saved as <span className="mono-sm">{done.file_name}</span>.</p></SetBlock>
      <SetBlock><p>Send it to the person you want to let in. They open it in Orgtree with a double-click. It works once, for one computer, until {inviteTime(done.invite.expires_at)}.</p></SetBlock>
      <SetBlock><p className="dim">Until then you can take it back under Open invites.</p></SetBlock>
      <div className="ls-actions"><button type="button" className="acct-secondary-btn" onClick={close}>Done</button></div>
    </div>
  </ProviderDialog>
  return <ProviderDialog title="Create invite file" busy={busy} close={close}>
    <div className="ls-add orgtree-invite" role="group" aria-label="Create invite file">
      {fullOn !== undefined && <AccessChoice access={access} sure={sure} busy={busy} change={setAccess} confirm={setSure} />}
      {access === 'org' && <OrgTicks shared={shared} orgs={orgs} busy={busy} change={setOrgs} />}
      <SetRow label="Valid for" hint="It works once, for one computer.">
        <select aria-label="Valid for" value={valid} disabled={busy} onChange={(e) => setValid(e.target.value as Validity)}>
          {VALID.map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}
        </select>
      </SetRow>
      <SetRow label="Addresses in the file" hint={reachable.length ? undefined : access === 'full' && door.state === 'closed' ? 'This computer starts to listen when you create the file. Its addresses are added then.' : door.addresses.length
        ? 'This computer listens only on itself, so give the address of your tunnel or proxy.' : doorTrouble(door) ?? 'This computer is not listening yet.'}>
        <span className="orgtree-invite-addresses">{reachable.map((a) => <span key={a.url}><span className="mono-sm" data-streamer-field="ip">{a.url}</span> <span className="dim">{addressNote(a)}</span></span>)}</span>
      </SetRow>
      {door.local && <SetRow label="Tunnel or proxy" hint="The address other computers reach through it, if you use one.">
        <input type="text" aria-label="Address of your tunnel or proxy" data-streamer-field="ip" placeholder="https://orgtree.example.com" spellCheck={false}
          value={address} disabled={busy} onChange={(e) => setAddress(e.target.value)} />
      </SetRow>}
      <SetRow label="Note" hint="Shown to the person who opens it (optional).">
        <input type="text" aria-label="Note" maxLength={500} value={note} disabled={busy} onChange={(e) => setNote(e.target.value)} />
      </SetRow>
      {access === 'org' && <FullAccessWarning text="Whoever connects can do in these organizations what you can. Their agents run commands on this computer with your account's rights. Treat the file like a password until it has been used." />}
      {access === 'full' && <SetBlock><p>Treat the file like a password until it has been used.</p></SetBlock>}
      {error && <p className="ask-warn" role="alert">{error}</p>}
      <div className="ls-actions">
        <button type="button" className="primary" disabled={busy || (access === 'org' ? !orgs.length : !sure) || !(reachable.length || address.trim() || (access === 'full' && !fullOn))}
          onClick={(e) => { void create(e.currentTarget.ownerDocument) }}>{busy ? 'Creating...' : 'Create file'}</button>
        <button type="button" className="acct-secondary-btn" disabled={busy} onClick={close}>Cancel</button>
      </div>
    </div>
  </ProviderDialog>
}

/** The invites that can still be used, with Revoke. Nothing while there is none. */
export function OpenInvites({ invites, busy, changed, fail }: { invites: OpenInvite[]; busy: boolean; changed: (invites: OpenInvite[]) => void; fail: (why: string) => void }) {
  const [asking, setAsking] = useState<OpenInvite | null>(null)
  if (!invites.length) return null
  const what = (i: OpenInvite) => i.note || (i.access === 'full' ? 'Everything' : i.orgs.map((o) => o.name).join(', '))
  return <SetBlock label="Open invites" hint="Each lets one computer in, once.">
    <ul className="remote-people remote-computers" aria-label="Open invites">
      {invites.map((i) => <li key={i.id}>
        <span className="remote-computer-text">
          <AccessBadge access={i.access} /> <bdi>{what(i)}</bdi>
          {i.note && i.access === 'org' && <span className="dim"> · {i.orgs.map((o) => o.name).join(', ')}</span>}
          <span className="dim"> · until {inviteTime(i.expires_at)}</span>
        </span>
        <button type="button" disabled={busy} onClick={() => setAsking(i)}>Revoke</button>
      </li>)}
    </ul>
    {asking && <ConfirmModal title="Revoke this invite?" body={<p>The file stops working. A computer that already used it is not affected.</p>}
      confirmLabel="Revoke" close={() => setAsking(null)}
      onConfirm={() => { const id = asking.id; setAsking(null); revokeInvite(id).then((v) => changed(v.invites), (e) => fail(message(e))) }} />}
  </SetBlock>
}
