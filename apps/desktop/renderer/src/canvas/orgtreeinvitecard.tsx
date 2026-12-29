// An invite to another computer's Orgtree, as a file in a chat or mail (docs/rust-engine/orgtree-invites.md, "The card"). It
// says which kind it is, from what the file gives; a click opens the window that explains it. Showing it asks this
// computer's own engine and nobody else, and the code is never shown or kept here.
import { useEffect, useState, type ReactNode } from 'react'
import { FullAccessIcon, OrgAccessIcon } from '../icons'
import { INVITE_MAX_BYTES, inviteTime, isOrgtreeInviteName, lookAtInvite, type InviteLook } from '../orgtreeinvites'
import { useRemotes } from '../remotes'
import { AccessBadge } from './accessbadge'
import { useContextMenu, useCopyFeedback } from './contextmenu'
import { downloadFile } from './filedownload'
import { openInviteFileDialog } from './invitefiledialog'

/** Named as one of the two, small enough to be one, and served by the engine's file route. */
export const isOrgtreeInviteFile = (name: string | null | undefined, bytes: number | null | undefined, href: string): boolean =>
  isOrgtreeInviteName(name) && (bytes == null || bytes <= INVITE_MAX_BYTES) && /^\/api\/orgs\/[^/]+\//.test(href)

/** The line under the card: what this computer knows of the invite, without asking the other one. */
export function inviteStatus(look: InviteLook): { text: string; dot: string } {
  if (look.own_state === 'used') return { text: 'Used', dot: '' }
  if (look.own_state === 'revoked') return { text: 'Taken back', dot: '' }
  if (look.own_state === 'expired' || look.expired) return { text: `Run out (${inviteTime(look.expires_at)})`, dot: ' bad' }
  if (look.standing === 'own') return { text: 'Made on this computer', dot: '' }
  // whose file it is stands in the file: until that computer confirms it, this is what the file says and no more
  if (look.remote) return { text: `Says it's from ${look.remote.name}, which you're connected to${look.remote.access === 'org' && look.access === 'full' ? ' with org access' : ''}`, dot: '' }
  return { text: 'Not connected', dot: '' }
}

async function readText(href: string): Promise<string> {
  const answer = await fetch(href)
  if (!answer.ok) throw new Error(String(answer.status))
  const bytes = await answer.arrayBuffer()
  return bytes.byteLength > INVITE_MAX_BYTES ? '' : new TextDecoder().decode(bytes)
}

/** `fallback`: the file's ordinary card, with a note on why it isn't an invite's. */
export function OrgtreeInviteCard({ href, name, note, fallback }: { href: string; name: string; note?: string | null; fallback: (note?: string) => ReactNode }) {
  const [look, setLook] = useState<InviteLook | null>(null)
  const [bad, setBad] = useState('')
  const [away, setAway] = useState(false)
  const toast = useCopyFeedback()
  const menu = useContextMenu()
  // a connection that was made, raised or lost changes what the card says
  const standing = JSON.stringify(useRemotes().map((r) => [r.id, r.access, r.state]))
  useEffect(() => {
    let alive = true
    readText(href).then((text) => lookAtInvite(text, name).then((v) => { if (alive) { setLook(v); setBad(''); setAway(false) } },
      (e: Error) => { if (alive) setBad(e.message) }), () => { if (alive) setAway(true) })
    return () => { alive = false }
  }, [href, name, standing])
  if (bad) return <>{fallback(bad)}</>
  const open = () => {
    readText(href).then((content) => openInviteFileDialog({ fileName: name, content }),
      () => toast?.(["error: couldn't load this invite. Try again."]))
  }
  const full = look?.access === 'full'
  const status = look && inviteStatus(look)
  return <>
    <button type="button" className={'filecard invitecard orgtree-invitecard' + (full ? ' full' : '')} title={`${name}: see what it gives`}
      onClick={(e) => { e.stopPropagation(); open() }}
      onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') e.stopPropagation() }}
      onContextMenu={(e) => {
        const owner = e.currentTarget.ownerDocument
        menu.open(e, [
          { label: 'Open invite…', onSelect: open },
          { label: 'Download', onSelect: () => { downloadFile(owner, href, name).catch((err: Error) => toast?.([`error: ${err.message}`])) } },
        ])
      }}>
      {full ? <FullAccessIcon fontSize="inherit" className="fc-ico" /> : <OrgAccessIcon fontSize="inherit" className="fc-ico" />}
      <span className="fc-body">
        <span className="fc-note">Orgtree invite</span>
        {look ? <>
          <bdi className="fc-name" data-streamer-field="external">{look.install.name}</bdi>
          <AccessBadge access={look.access} />
          <span className="inv-line"><span>{full ? 'All its organizations, its app settings and provider sign-ins' : look.organizations.join(', ')}</span></span>
          {look.note && <bdi className="fc-note">{look.note}</bdi>}
          {!look.expired && <span className="fc-note">Valid until {inviteTime(look.expires_at)}</span>}
          {status && <span className="inv-line"><span className={'oi-dot' + status.dot} /><span>{status.text}</span></span>}
        </> : <>
          <span className="fc-name">{name}</span>
          <span className="fc-note" role="status">{away ? "Couldn't load this invite. Click to try again" : 'Loading…'}</span>
        </>}
        {note && <span className="fc-note">{note}</span>}
      </span>
    </button>
    {menu.node}
  </>
}
