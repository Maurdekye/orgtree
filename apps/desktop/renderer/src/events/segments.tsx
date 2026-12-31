import { TranscriptSelection } from '../canvas/transcriptselection'
import { plainMd } from '../canvas/markdownmath'
import { ReplySelectionSurface } from '../canvas/replyselection'
import { SystemRuns, collapsedStubForSegment, segmentEntries } from './systemruns'
import type { SegmentEntry } from './systemruns'
import { HUMAN_HIDDEN_VARIANTS } from '../generated/events'
import type { ReactNode } from 'react'
import type { Event, Segment } from '../generated/events'
import { decodeEventRow, isAuthoredUser, isNoticeRow, record } from './decode'
import type { EventProfile } from './decode'
import { EventCard, eventSurface } from './card'
import { eventSummary } from './project'
import { ReceivedMailBody } from '../canvas/mailpreview'
import { mailFoldKeys } from '../canvas/foldstate'
import { mailRowThread } from '../canvas/hubthreads'
import { MailThreadChip } from '../canvas/threadchip'
import { RefMdBody } from '../canvas/refmd'
import { MailReplyPreview } from '../canvas/mailreply'
import { worldOfMail } from '../canvas/reflinks'
import type { RefWorld, ResolvedRef } from '../canvas/reflinks'
import { md } from '../canvas/shared'
import { fileBase, fileUrl } from '../api'
import { AttachThumb, fmtBytes, isImg } from '../canvas/img'
import { InviteCard, isInviteFile } from '../canvas/invitecard'
import { MediaCard, mediaFormat } from '../canvas/media'
import { DownloadIcon } from '../icons'
import { fmtFull } from '../timefmt'
import { ViaName } from '../people'
import { MessageTokens } from '../canvas/tokencount'
import { ReactionBar } from '../canvas/reactions'
import type { MailReaction, OwnTokens, RowTokens } from '../types'
import type { ReplyContext } from '../eventReply'

/** Approved machine-only composition is retained for agents and storage,
 * but contributes no empty heading to the human transcript. */
const hiddenSegments = new Set<string>(HUMAN_HIDDEN_VARIANTS)
export function humanSegmentEvent(event: Event): boolean {
  return !hiddenSegments.has(event.variant)
}
type AnySegment = Segment
export { isSegments } from './wire'
import { isSegments } from './wire'
import { attachmentOnlyBody } from '../canvas/attachonly'
import { parseFeedDigest } from '../canvas/feeddigest'
import { FeedDigestBody, FeedDigestHead } from '../canvas/feeddigestcard'
export function authoredUserLabel(segments: unknown, profile: EventProfile): string | null {
  if (!isSegments(segments, profile)) return null
  let label: string | null = null
  for (const segment of segments) if (segment.kind === 'mail') {
    for (const row of segment.rows) {
      const decoded = decodeEventRow(row, profile)
      if (decoded.kind === 'known' && isAuthoredUser(decoded.event)) {
        const event = decoded.event
        // User-initiated operations also name the user as actor, even with
        // engine_authored=false. Only communication supplies a "you" preview;
        // lifecycle notifications keep their ordinary transcript cards.
        if (event.variant.startsWith('ordinary.') || event.variant.startsWith('reply.')
          || event.variant === 'answer.ask' || event.variant === 'lifecycle.kickoff')
          label = eventSummary(event)
      }
    }
  }
  // the words without Markdown or rich formatting, read with the message's own lines (plainMd)
  return label === null ? null : plainMd(label).slice(0, 600)
}
/** What the engine recorded about a recording's delivery (`given`, runtime/attached_sound.rs). */
const GIVEN: Record<string, string> = { sound: 'Given to the agent as sound', file: 'Given to the agent as a file, not as sound' }
export function SegmentAttachments({ values, slug, nid }: { values?: unknown[]; slug: string; nid: string }) {
  const files = (values ?? []).filter(record)
  if (!files.length) return null
  return <div className="attach-row">{files.map((file, i) => {
    const path = typeof file.path === 'string' ? file.path : null
    const name = typeof file.name === 'string' ? file.name : path?.split('/').pop() ?? 'File'
    const bytes = typeof file.bytes === 'number' && Number.isFinite(file.bytes) ? file.bytes : undefined
    const meta = bytes !== undefined ? fmtBytes(bytes) : undefined
    if (!path) return <span key={i} className="attach-chip">{name}</span>
    const href = fileUrl(slug, nid, path)
    const chip = (why?: string) => <a key={i} className="attach-chip" href={href} download={name}><DownloadIcon fontSize="inherit" /> {name}<span className="dim">{meta}{why && ` · ${why}`}</span></a>
    return mediaFormat(name) ? <MediaCard key={i} href={href} name={name} bytes={bytes} note={typeof file.given === 'string' ? GIVEN[file.given] : null} />
      : isImg(name) ? <AttachThumb key={i} href={href} name={name} meta={meta} />
      : isInviteFile(name, bytes, href) ? <InviteCard key={i} href={href} name={name} fallback={chip} /> : chip()
  })}</div>
}
interface SegmentProps { textSourceEvent?:string; bundle?: boolean; segments: AnySegment[]; profile: EventProfile; slug: string; nid: string
  /** The delivered row's counts: each message finds its own by id, and the delivery's
   *  last card that is not a folded system notice shows the extras (user 2026-10-27
   *  m7c48d80b13f4). */
  tokens?: RowTokens
  world?: RefWorld | null; onOpen?: (ref: ResolvedRef) => void; actor?: (id: string) => ReactNode
  /** A quoted source has no transcript anchors or further reply annotations. */
  annotation?: boolean
  /** show-reply-context-on-sent-user-messages: whether a settled mail row's
   *  OWN reply reference can be located in THIS loaded conversation, and
   *  where to scroll if so — the same two facts `DeskChat`'s `renderReply`
   *  already computes for the top-level composing annotation
   *  (`replyAvailable`/`locateReply`), reused here rather than duplicated.
   *  Omitted by callers with no conversation to scroll (mailbox reading
   *  pane, docket, gallery) — the reference/excerpt still render, just not
   *  as a click target, the same graceful degradation `actor` already has. */
  replyAvailable?: (r: ReplyContext) => boolean
  onLocateReply?: (r: ReplyContext) => void
  /** passive SSE reaction map keyed by mail uid (desk view, 4.10.0) */
  reactionsByMailId?: ReadonlyMap<string, readonly MailReaction[]> }
export function SegmentList({ segments, profile, slug, nid, world, onOpen, actor,
  replyAvailable, onLocateReply, annotation, bundle = true, textSourceEvent, tokens, reactionsByMailId }: SegmentProps) {
  const base = fileBase(slug, nid)
  const card = (row: unknown, preview: boolean, part?: "header" | "body", headerMeta?: ReactNode) => <EventCard row={row} profile={profile} org={slug}
    preview={preview} part={part} headerMeta={headerMeta} world={world} onOpen={onOpen} actor={actor} imgBase={base} />
  const entries = segmentEntries(segments)
  const mails = entries.filter(entry => entry.segment.kind === 'mail')
  const carrier = tokens?.extra ? (mails.filter(entry => !entry.system).pop() ?? mails[mails.length - 1])?.key : undefined
  const textOffsets=new Map<AnySegment,number>();const textParts:string[]=[]
  for(const s of segments){
    if(s.kind==='text'){textOffsets.set(s,textParts.length?[...textParts.join('\n\n')].length+2:0);textParts.push(s.text)}
    else if(s.kind==='mail')textParts.push(...s.rows.map(r=>r.body))
    else if(s.kind==='notices')textParts.push(...s.rows.map(r=>r.text??''))
  }
  const canonicalText=textParts.join('\n\n')
  const render = ({ segment, key: i }: SegmentEntry) => {
    switch (segment.kind) {
      case 'text': return <TranscriptSelection key={i} org={slug} agent={nid} eventId={textSourceEvent} part={{part:'text'}} text={canonicalText} shown={segment.text} offset={textOffsets.get(segment)??0}><RefMdBody className="msg user msgtext md" html={md(segment.text, base)} world={world} onOpen={onOpen} /></TranscriptSelection>
      case 'state': case 'drive': {
        const row = 'event' in segment ? { ev: segment.event, text: segment.text }
          : { text: segment.text, ...(segment.ev_error ? { ev_error: segment.ev_error } : {}) }
        const decoded = decodeEventRow(row, profile)
        if (decoded.kind === 'known' && !humanSegmentEvent(decoded.event)) return null
        // show-automatic-docket-reminders-in-transcripts: `preview` — the same
        // five-line fold a received mail body gets. A machine-context segment
        // that IS human-visible (an automatic wake: the idle-docket reminder
        // can list 20 items) must not out-shout the turn it merely explains,
        // and neither must the raw block text a segment whose event failed to
        // decode falls back to.
        return <div key={i} className={'event-segment-' + segment.kind}>{card(row, true)}</div>
      }
      case 'notices': return <div key={i} className="event-notices">{segment.rows.map((row, j) => <div key={j}>
        {card({ ...row, notice: true }, false, undefined, <time className="event-time">{fmtFull(row.at)}</time>)}</div>)}</div>
      case 'mail': return <div key={i} className="event-mail">{segment.rows.map((row, j) =>
        <MailMessage key={row.id ?? j} row={row} profile={profile} slug={slug} nid={nid}
          world={world} onOpen={onOpen} actor={actor}
          reactions={row.id ? reactionsByMailId?.get(row.id) : undefined}
          replyAvailable={replyAvailable} onLocateReply={onLocateReply} annotation={annotation}
          own={row.id ? tokens?.own?.find(o => o.id === row.id) : undefined} envelope={i === carrier ? tokens : undefined} />)}</div>
    }
    const unhandled: never = segment
    return unhandled
  }
  return <div className="turn-mail-batch">{bundle
    ? <SystemRuns entries={entries} render={render}
        renderCollapsed={entry => collapsedStubForSegment(entry.segment, annotation)} />
    : entries.map(render)}</div>
}

/** Pending and delivered mail share the same card, metadata and attachments.
 *  `meta` is the PENDING-ONLY chrome (delivery receipt, retract ✕, ghost
 *  actions), rendered at the tail of the metadata strip: visual parity with
 *  the settled card is the whole point of this component (user 2026-09-10 —
 *  identical except unavailable metadata), so the one thing a pending row
 *  adds joins the strip where metadata already lives instead of reserving a
 *  side column that made every pending card narrower than its settled twin. */
export function MailMessage({ row, profile, slug, nid, world: orgWorld, onOpen, actor,
  replyAvailable, onLocateReply, meta, annotation, foldKey, own, envelope, reactions }: Omit<SegmentProps, 'segments' | 'tokens' | 'reactionsByMailId'> & { meta?: ReactNode; foldKey?: string | readonly string[]
  /** read-only emoji reactions on this mail (desk view, 4.10.0) */
  reactions?: readonly MailReaction[]
  /** this message's own count, and on the delivery's last card its envelope extras */
  own?: OwnTokens; envelope?: RowTokens; row: {
    id?: string | null; from: string; kind?: string; notice?: boolean; body: string; at: string;
    relationship?: string | null; attachments?: unknown[]; attachments_missing?: string[];
    urgent?: boolean; urgent_reason?: string;
    reply_to?: unknown; replies?: unknown[]; ev?: unknown; ev_raw?: unknown; ev_error?: unknown;
    client_op?: string | null; ghost_id?: number | string | null; message_id?: string | null;
    /** which computer the user's mail came through (people.tsx) */
    via?: unknown;
    reactions?: readonly MailReaction[];
    /** the hub thread outside mail lies in (the engine's mail row; absent: the main conversation), and for a passive
     *  copy, which is not from the contact, the thread's contact */
    thread?: unknown; thread_peer?: unknown;
    /** the hub row that brought outside mail */
    net_hub?: string | null;
  } }) {
  // Unenveloped mail shares the visual card without inventing a typed event
  // or an actor kind. Sender names remain the recorded envelope metadata.
  const decoded = decodeEventRow(row, profile)
  const isReactionWake = row.kind === 'reaction'
  const effectiveReactions = reactions ?? row.reactions
  const ordinaryLegacy = !isReactionWake && decoded.kind === 'legacy'
    && ['message', 'question', 'request', 'decision', 'status', 'notice'].includes(row.kind || 'message')
  const surface = isReactionWake || ordinaryLegacy
    ? { className: 'event-surface event-card event-ordinary', 'data-event-variant': undefined }
    : eventSurface(row, profile)
  const base = fileBase(slug, nid)
  const keys = foldKey ?? mailFoldKeys(row)
  // a feed mention in it is read as its writer's text (reflinks `worldOfMail`)
  const world = worldOfMail(orgWorld, row)
  const card = (value: unknown, preview: boolean, part?: "header" | "body") =>
    isReactionWake ? (part === 'header' ? <>
      <span className="event-family" aria-label="Reaction" title="Reaction">{'·'}</span>
      <strong>Reaction</strong>
      <span className="event-actor">{row.from === '@user' || row.from === 'user' ? <>User<ViaName via={row.via} /></>
        : row.from === '@system' || row.from === 'system' ? 'System'
          : actor ? actor(row.from) : row.from}</span>
    </> : <div className="event-body"><div className="event-field" data-event-field="body">
      <div className="event-prose md"><p>{row.body}</p></div>
    </div></div>)
    : ordinaryLegacy ? (part === 'header' ? <>
      <span className="event-family" aria-label="Message" title="Message">{'·'}</span>
      <strong title={`Recorded mail kind: ${row.kind || 'message'}`}>Message</strong>
      <span className="event-actor">{row.from === '@user' || row.from === 'user' ? <>User<ViaName via={row.via} /></>
        : row.from === '@system' || row.from === 'system' ? 'System'
          : actor ? actor(row.from) : row.from}</span>
    </> : attachmentOnlyBody(row.body, row.attachments) ? null
    : <ReceivedMailBody foldKey={keys}><div className="event-body"><div className="event-field" data-event-field="body">
      <RefMdBody className="event-prose md" html={md(row.body, base)} world={world} onOpen={onOpen} />
    </div></div></ReceivedMailBody>)
    : <EventCard row={value} profile={profile} org={slug} preview={preview} part={part}
      world={world} onOpen={onOpen} actor={actor} imgBase={base} foldKey={keys} />
  const isNotice = isNoticeRow(row)
  // the hub thread the mail lies in: its link, as the org mailbox's rows carry it (hubthreads.ts `mailRowThread`)
  const inThread = annotation ? null : mailRowThread(row)
  // a feed delivery draws as its card when its text parses completely; otherwise as its text (feeddigest.ts)
  const feedDigest = row.kind === 'feed' && decoded.kind !== 'known' ? parseFeedDigest(row.body) : null
  const feedBody = feedDigest ? <ReceivedMailBody foldKey={keys}><FeedDigestBody d={feedDigest} world={orgWorld} onOpen={onOpen} actor={actor} base={base} /></ReceivedMailBody> : null
  return <section
        {...surface} className={'turn-mail ' + surface.className + (isReactionWake ? ' turn-mail-reaction' : '') + (isNotice ? ' passive event-notice' : '') + (row.urgent ? ' urgent-mail' : '')} data-mail-id={annotation ? undefined : row.id ?? undefined}
        data-reply-mail={annotation ? undefined : row.id ?? undefined} data-reply-event={!annotation && row.id ? `mail:${row.id}` : undefined}
        data-reply-sender={row.from} data-reply-quote={row.body}
        // which box holds this mail: the agent's own, whose transcript shows it. The transcript's right-click menu asks
        // the mail link's menu code with this card as its anchor (canvas/mailidentity.ts `mailIdentityAt`; desk.tsx)
        data-mail-box={!annotation && row.id && nid ? 'node' : undefined} data-mail-node={!annotation && row.id && nid ? nid : undefined}
        // and which transcript it is shown in (mailboxviews.ts `mailPlaceAt`), on the card itself: a settled row's
        // wrapper says it too, but a mail given mid-turn and a pending one have no such wrapper, and their menu must
        // not offer the view of the transcript being looked at either
        data-mail-place={!annotation && row.id && nid ? `transcript:${nid}` : undefined}>
        <header className="turn-mail-head event-head">{feedDigest ? null : card(row, false, "header")}{row.urgent && <span className="urgentkind" title={row.urgent_reason ? `urgent — ${row.urgent_reason}` : 'urgent'}>urgent</span>}<time>{fmtFull(row.at)}</time><MessageTokens own={own} envelope={envelope} />
          {feedDigest && <><FeedDigestHead d={feedDigest} world={orgWorld} onOpen={onOpen} /><span className="event-row-kind">{row.kind}</span></>}
          {!feedDigest && decoded.kind !== 'known' && !ordinaryLegacy && !isReactionWake && <>
            {/* label-subordinate-messages-and-link-their-sender: an untyped
                row (most agent-to-agent mail — plain body, no schema'd `ev`)
                used to fall to `<b>{row.from}</b><span>{row.kind}</span>`,
                bare text with neither the model chip/route every OTHER
                sender in this app wears (identity.tsx's `AgentName`, wired
                everywhere via `actor`) nor a badge for its type — the exact
                two things `card`'s known-event heading draws for free
                (`event-actor`, and `.event-row-kind` per mail.tsx's list
                row). Same classes, same look, whether or not this row ever
                got a typed event. */}
            <span className="event-actor">{actor ? actor(row.from) : row.from}</span>
            <span className="event-row-kind">{row.kind}</span>
          </>}
          {inThread && <MailThreadChip org={slug} peer={inThread.peer} name={inThread.name} />}
          {row.relationship && <span>{row.relationship}</span>}
          {isNotice && <span className="turn-mail-passive">no reply expected</span>}
          {meta}
        </header>
        {/* show-reply-context-on-sent-user-messages: the row's OWN reply
            reference (this row is itself a reply to something), distinct
            from — and rendered independently of — the live composing
            annotation (`.reply-preview`, no `-composing` modifier here, so
            it uses the same annotation shape without a remove control). The backend already
            threads `reply_to` this far (ledger.post_mail -> journal_row ->
            _segments_for's mail rows), it was simply never rendered. */}
        {!annotation && <MailReplyPreview row={row} org={slug} world={world} onOpen={onOpen}
          replyAvailable={replyAvailable} onLocateReply={onLocateReply} />}
        {!annotation && row.id ? <ReplySelectionSurface source={{org:slug,target:{kind:'mail',org:slug,id:row.id},part:{part:'mail.body'},text:row.body,sender:row.from}}>{feedBody ?? card(row, true, "body")}</ReplySelectionSurface> : feedBody ?? card(row, true, "body")}<SegmentAttachments values={row.attachments} slug={slug} nid={nid}/>
        {!annotation && effectiveReactions && effectiveReactions.length > 0 && (
          <div className="turn-mail-reactions">
            <ReactionBar reactions={effectiveReactions} compact readonly />
          </div>
        )}
        {row.attachments_missing?.map((name,k)=><div key={k} className="dim">Attachment unavailable: {name}</div>)}
  </section>
}
