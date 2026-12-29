// A `.mailhub-invite` file in a chat or mail (USER 2026-12-28 me0871d357609, m7512c57d3a0d, m06b46de8f2b7): the hub it is
// for, how to reach it, and how this organization stands with it. A click opens the join dialog; nothing is joined before
// Join is pressed there. The same card as Hubchat's (its docs/secure-hubs.md, "The card in a chat").
//
// The file comes from someone else: showing it asks only this engine for the file, never the hub it names, and the invite
// code is never shown or kept. "This organization has that hub" is decided by address alone.
import { useEffect, useState, useSyncExternalStore, type ReactNode } from 'react'
import { LockIcon, LockOpenIcon, RemoteIcon } from '../icons'
import { formatInviteExpiry, hubOfInvite, INVITE_FILE_MAX_BYTES, isInviteFileName, parseInviteFilePreview, type ParsedInvitePreview } from '../lib/inviteFile'
import { remoteOfOrg, useRemotes } from '../remotes'
import type { NetHub } from '../types'
import { useContextMenu, useCopyFeedback } from './contextmenu'
import { downloadFile } from './filedownload'
import { hubStatusText } from './hubstatus'
import { openInviteFileDialog } from './invitefiledialog'
import { useOrgHubs, useOwnHubAddresses } from './orghubs'
import { isOrgtreeInviteFile, OrgtreeInviteCard } from './orgtreeinvitecard'

type Read = { st: 'loading' | 'away' } | { st: 'ok'; preview: ParsedInvitePreview } | { st: 'bad'; why: string }
interface Try { busy: boolean; error?: string; joined?: string }

const LOADING: Read = { st: 'loading' }
const reads = new Map<string, Read>(), tries = new Map<string, Try>()
const subs = new Set<() => void>()
const subscribe = (fn: () => void) => { subs.add(fn); return () => { subs.delete(fn) } }
const put = <T,>(map: Map<string, T>, key: string, value: T) => { map.set(key, value); subs.forEach(fn => fn()) }

/** Named as an invite file, small enough to be one, and served by the engine's file route. */
export const isInviteFile = (name: string | null | undefined, bytes: number | null | undefined, href: string): boolean =>
  isOrgtreeInviteFile(name, bytes, href) || isInviteFileName(name) && (bytes == null || bytes <= INVITE_FILE_MAX_BYTES) && /^\/api\/orgs\/[^/]+\//.test(href)

/** Read the file and remember what the card shows of it. Its text goes to the caller only: it holds the invite code. */
async function readInvite(href: string): Promise<string | null> {
  let bytes: ArrayBuffer
  try {
    const answer = await fetch(href)
    if (!answer.ok) throw new Error(String(answer.status))
    if (Number(answer.headers.get('content-length') ?? 0) > INVITE_FILE_MAX_BYTES) {
      void answer.body?.cancel()
      put(reads, href, { st: 'bad', why: 'Not a valid invite file' })
      return null
    }
    bytes = await answer.arrayBuffer()
  } catch {
    // what was read before still stands
    if (reads.get(href)?.st !== 'ok') put(reads, href, { st: 'away' })
    return null
  }
  let text = ''
  try { text = new TextDecoder('utf-8', { fatal: true }).decode(bytes) } catch { /* not text: not an invite */ }
  const parsed = parseInviteFilePreview(text)
  put(reads, href, parsed.ok ? { st: 'ok', preview: parsed.preview }
    : { st: 'bad', why: parsed.newer ? 'Update Orgtree to join with this invite' : 'Not a valid invite file' })
  return parsed.ok ? text : null
}

const SHOWN = 3
const dotOf = (h: NetHub): string => h.connected ? ' ok' : !h.enabled ? '' : h.token_error ? ' bad' : h.error ? ' mix' : ''

/** Everything the card says, from the file, the organization's hubs and the last try. */
export function inviteView(file: ParsedInvitePreview, hubs: readonly NetHub[] | null, tried?: Try, own: readonly string[] = []) {
  // a file without an address is known by the hub joined with it, until Orgtree restarts
  const urls = file.hubs.length || !tried?.joined ? file.hubs : [tried.joined]
  const mine = hubOfInvite(urls, hubs ?? [], own)
  const known = file.hubs.length || mine ? mine ? [mine.address, ...urls.filter(u => u !== mine.address)] : urls : []
  const name = mine ? mine.hub.name || (mine.hub.id === 'local' ? 'This computer' : '') || file.hubName : file.hubName
  return {
    title: name || (known[0] ? new URL(known[0]).host : 'Mail hub'),
    /** the title is an address, which streamer mode hides */
    titleIsAddress: !name && !!known[0],
    addresses: known.slice(0, SHOWN).map(url => ({ url, encrypted: url.startsWith('https:') })),
    more: Math.max(0, known.length - SHOWN),
    expiry: formatInviteExpiry(file.expiresAt),
    status: tried?.busy ? { text: 'Joining…', dot: '' }
      : mine ? { text: hubStatusText(mine.hub), dot: dotOf(mine.hub) }
        : hubs && known.length ? { text: 'Not joined', dot: '' } : null,
    error: mine?.hub.connected ? undefined : tried?.error,
    joined: !!mine,
  }
}

interface CardProps { href: string; name: string; note?: string | null; fallback: (note?: string) => ReactNode }

/** The card of an invite file: to a mail hub, or to another computer's Orgtree. `fallback`: the file's ordinary card,
 *  with a note on why it isn't an invite's. */
export function InviteCard(props: CardProps) {
  return isOrgtreeInviteFile(props.name, null, props.href) ? <OrgtreeInviteCard {...props} /> : <HubInviteCard {...props} />
}

function HubInviteCard({ href, name, note, fallback }: CardProps) {
  const slug = decodeURIComponent(href.split('/')[3] ?? '')
  // an organization on another computer keeps its own hubs: that engine takes no invite from here
  const away = !!remoteOfOrg(useRemotes(), slug)
  const read = useSyncExternalStore(subscribe, () => reads.get(href) ?? LOADING)
  const tried = useSyncExternalStore(subscribe, () => tries.get(href))
  const hubs = useOrgHubs(slug)
  const toast = useCopyFeedback()
  const menu = useContextMenu()
  const [, draw] = useState(0)
  useEffect(() => { if (!away) void readInvite(href) }, [href, away])
  const own = useOwnHubAddresses(read.st === 'ok' && !!hubs?.some(h => h.id === 'local') && !hubOfInvite(read.preview.hubs, hubs))
  const view = read.st === 'ok' ? inviteView(read.preview, hubs, tried, own) : null
  const ends = view?.expiry && !view.expiry.expired ? view.expiry.at : null
  useEffect(() => {
    if (ends === null) return
    const timer = setTimeout(() => draw(n => n + 1), Math.min(Math.max(ends - Date.now(), 0) + 50, 2 ** 31 - 1))
    return () => clearTimeout(timer)
  }, [ends])

  if (away) return <>{fallback()}</>
  if (read.st === 'bad') return <>{fallback(read.why)}</>
  const open = async (owner: Document) => {
    const content = await readInvite(href)
    if (content !== null) openInviteFileDialog({ fileName: name, content, defaultOrg: slug, owner, onTry: t => put(tries, href, t) })
    else if (reads.get(href)?.st === 'ok') toast?.(["error: couldn't load this invite. Try again."])
  }
  return <>
    <button type="button" className="filecard invitecard" title={`${name}: open the join screen`}
      onClick={e => { e.stopPropagation(); void open(e.currentTarget.ownerDocument) }}
      onKeyDown={e => { if (e.key === 'Enter' || e.key === ' ') e.stopPropagation() }}
      onContextMenu={e => {
        const owner = e.currentTarget.ownerDocument
        menu.open(e, [
          { label: view?.joined ? 'Open invite…' : 'Join hub…', onSelect: () => { void open(owner) } },
          { label: 'Download', onSelect: () => { downloadFile(owner, href, name).catch((err: Error) => toast?.([`error: ${err.message}`])) } },
        ])
      }}>
      <RemoteIcon fontSize="inherit" className="fc-ico" />
      <span className="fc-body">
        <span className="fc-note">Mail hub invite</span>
        {view ? <>
          <bdi className="fc-name" data-streamer-field={view.titleIsAddress ? 'ip' : undefined}>{view.title}</bdi>
          {view.addresses.map(a => <span key={a.url} className={'inv-line' + (a.encrypted ? '' : ' open')}>
            {a.encrypted ? <LockIcon fontSize="inherit" /> : <LockOpenIcon fontSize="inherit" />}
            <span><span className="mono-sm" data-streamer-field="ip">{a.url}</span> <span className="dim">{a.encrypted ? 'Encrypted' : 'Not encrypted'}</span></span>
          </span>)}
          {!view.addresses.length && <span className="fc-note">No address in the file. You enter it when you join.</span>}
          {view.more > 0 && <span className="fc-note">{view.more} more address{view.more > 1 ? 'es' : ''}</span>}
          {view.expiry && <span className={'fc-note' + (view.expiry.expired ? ' inv-late' : '')}>{view.expiry.expired ? '' : 'Expires '}{view.expiry.text}</span>}
          {view.status && <span className="inv-line"><span className={'oi-dot' + view.status.dot} /><span>{view.status.text}</span></span>}
          {view.error && <span className="inv-line bad" role="status"><bdi>{view.error}</bdi></span>}
        </> : <>
          <span className="fc-name">{name}</span>
          <span className="fc-note" role="status">{read.st === 'loading' ? 'Loading…' : "Couldn't load this invite. Click to try again"}</span>
        </>}
        {note && <span className="fc-note">{note}</span>}
      </span>
    </button>
    {menu.node}
  </>
}
