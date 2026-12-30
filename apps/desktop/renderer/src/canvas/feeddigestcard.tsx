// The transcript's card for a feed delivery mail (ticket orgtree-transcript-feed-delivery-mail-gets-its-o): the
// feed's chip and the count in the header, one block per post in the body. It draws only what the mail carries
// (feeddigest.ts parses it; nothing is asked of the hub) and reuses the transcript's own pieces: the feed mention
// chip (reflinks `RefChip` through `TypedRefText`), the Hub contact link for an author, the mail body's Markdown
// (`RefMdBody`), the kind pill's look for a post's reference tag. Post ids, ISO times and the tool lines stay in
// the mail's text, which the raw and copy views still show.
import type { ReactNode } from 'react'
import { RefChip, splitTypedRefs, worldWrittenBy } from './reflinks'
import { parseRef } from './workrefs'
import type { RefWorld, ResolvedRef } from './reflinks'
import { HubContactChip } from './agentmentions'
import { RefMdBody } from './refmd'
import { md } from './shared'
import { fmtBytes } from './img'
import { fmtFull } from '../timefmt'
import { newPostsWords, notShownWords } from './feeddigest'
import type { FeedDigest, FeedDigestPost } from './feeddigest'

interface Props { d: FeedDigest; world?: RefWorld | null; onOpen?: (r: ResolvedRef) => void; actor?: (id: string) => ReactNode }

/** the header's part: the feed's chip (its own click opens the feed), the count, and "references only" */
export function FeedDigestHead({ d, world, onOpen }: Props) {
  // the address is a token, not prose: resolved once and drawn as the mention chip itself
  const r = world ? splitTypedRefs(d.feed, world).find(x => x.ref)?.ref : undefined
  return <span className="feed-digest-head" title={d.feed}>
    {r ? <RefChip r={r} onOpen={onOpen} /> : <span className="event-actor">{d.name ?? '#' + d.slug}</span>}
    <span className="feed-digest-count">{newPostsWords(d.total)}{d.form === 'read' ? ' · references only' : ''}</span>
  </span>
}

function Post({ d, p, world, onOpen, actor, base }: Props & { p: FeedDigestPost; base: string }) {
  // the post is its author's text, carried by this feed's hub
  const via = !p.ours ? world?.feed?.(parseRef(d.feed) ?? { kind: 'feed', org: '', id: d.slug }).hub : null
  const text = p.ours ? world : worldWrittenBy(world, { from: p.from.startsWith('@') ? p.from : '@net:' + p.from, via })
  return <article className="feed-digest-post">
    <div className="feed-digest-post-head">
      <HubContactChip address={p.from} />
      {p.ours && <span className="dim">{p.agent ? <>by {actor ? actor(p.agent) : p.agent}</> : 'by an agent not recorded'} (your org)</span>}
      <time className="dim" dateTime={p.at}>{fmtFull(p.at)}</time>
      {p.reply && !p.reasons.includes("replies to your org's post") && <span className="dim">reply</span>}
      {p.reasons.map(r => <span key={r} className="event-row-kind feed-digest-reason">{r}</span>)}
    </div>
    {p.body.trim() !== '' && <RefMdBody className="event-prose md" html={md(p.body, base)} world={text} onOpen={onOpen} />}
    {p.partial && <div className="dim feed-digest-partial">{p.partial === 'long' ? 'Long post: only its start is shown.' : 'Cut at 4 KB: only its start is shown.'}</div>}
    {p.files.length > 0 && <ul className="feed-digest-files">{p.files.map((f, i) =>
      <li key={i}><span className="feed-digest-file">{f.name}</span><span className="dim"> · {f.mime} · {fmtBytes(f.bytes)}</span></li>)}</ul>}
    {p.reactions.length > 0 && <div className="reacts reacts-compact feed-digest-reactions">{p.reactions.map((r, i) =>
      <span key={i} className="react-pill readonly"><span className="react-emoji" aria-hidden="true">{r.emoji}</span><span className="react-count">{r.count}</span></span>)}</div>}
  </article>
}

/** the body: one block per post, oldest first, then what the mail names but doesn't show */
export function FeedDigestBody(props: Props & { base: string }) {
  const more = notShownWords(props.d)
  return <div className="event-body feed-digest" data-feed-digest={props.d.form}>
    {props.d.posts.map((p, i) => <Post key={i} {...props} p={p} />)}
    {more && <div className="dim feed-digest-more">{more}</div>}
  </div>
}
