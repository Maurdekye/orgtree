// canvas/feedstab.tsx — the org mailbox window's Feeds tab (Mail hub feeds, Orgtree 4.14.0; feeds design rev 14
// sections 6.4 and 6.5; feeds C1 interfaces section 5.2).
//
// Every feed the org uses (`org_inbox.feeds`): its hexagon and name, its hub, which agents are subscribed and whether
// wakefully or passively, and the controls to subscribe an agent, change its wake choice and unsubscribe it. Opening
// a feed shows its posts, with the writing agent's name on the org's own (Orgtree's record; "agent not recorded" for
// one it has no record of), and the feed's subscribers on the hub.
//
// ⚠ IT STAYS A VIEWER: people write in Hubchat, agents through their tools; there is no composer. ⚠ IT HAS NO UNREAD
// DIVIDER AND NO JUMP BUTTON (design 6.4; committee choice 55): what is read is each agent's own record, and the tab
// belongs to no agent, so reading here marks nothing for anyone (the engine's `view`). It pages back like any history.
//
// UX symmetry (USER 2026-10-29 mb6da9f3ee862): it is laid out as the Threads tab beside it (hubthreadsui.tsx
// `OrgThreadsTab`): one row per feed in three columns, who is subscribed drawn as the mailbox's holder badges with the
// icon ✕, and the searchable picker for choosing an agent. Where a feed differs: the badge's mark is the bell or the
// crossed bell (its wake choice), and pressing it changes that choice.
//
// THE SUBSCRIPTION FLAGS (K55; design rev 16 6.4; C1 interface 8.6 and 8.7). Each badge says the agent's full mode in
// words in its tooltip (`feedModeWords`), worked out here from the agent's own stored `wake`, `wake_on_reference` and
// `references_only` and the feed's `org_references_only`: the engine sends stored values only. The agent's own flags
// get no control (the user's answer 4a: the agent tool and the user tools set them). One tick box per feed row, the
// window's own (the Threads tab's "Show closed threads"), sets the org's value, which only the user may set: it posts
// on the tab's own route, so a viewer token is refused there as for the tab's other controls (http/viewer.rs).
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { feedPostsPage, feedSubscribersPage, feedWholeBody, orgFeedAction, feedFileUrl } from '../api'
import type { FeedSubscribersAnswer, FeedViewPost } from '../api'
import type { HubFeed, HubFeedThread, NetHub, ToastFn } from '../types'
import { HubContactChip } from './agentmentions'
import { AgentName } from './identity'
import { PickField } from './pickfield'
import { threadNodeOptions } from './hubthreadsui'
import { threadNodeChoices } from './hubthreads'
import type { ThreadNode } from './hubthreads'
import { RefMark } from './refmarks'
import { CloseIcon } from '../icons'
import { BELL_OFF_PATH, BELL_PATH, FeedHex, feedInitials } from './feedmarks'
import { feedSubscriptionWords } from './connectionlist'
import { closeFeedThreadWords, feedHubWord, feedRefAnswer, openResolvedFeed, sameFeed, sendFeedThread } from './feedrefs'
import { RefMdBody } from './refmd'
import { md } from './shared'
import { worldWrittenBy } from './reflinks'
import type { RefWorld, ResolvedRef } from './reflinks'
import { fmtShort } from '../timefmt'

type FeedsInbox = { feeds?: HubFeed[]; may_subscribe?: string[]; feed_threads?: HubFeedThread[] } | null | undefined
type FeedsNet = { hubs?: readonly NetHub[] } | null | undefined
const feedKey = (f: { hub: string; slug: string }) => `${f.hub}/${f.slug}`

/** Send one subscription action for one agent; the engine's answer is the result (a toast, or its refusal). */
function send(org: string, toast: ToastFn, body: Parameters<typeof orgFeedAction>[1], done: string): void {
  void orgFeedAction(org, body).then(() => toast([done])).catch((e: Error) => toast([`error: ${e.message}`]))
}

/** An agent's full subscription mode in words (K55; lead 2026-12-18 m5e848b57a5f3): wakeful or passive; for a
 *  passive one whether a mention or a reply still wakes it (`wake_on_reference`, on unless stored off; it matters
 *  only while passive); "references only" where the effective value (its own OR the org's) is on, and "(the org's
 *  setting)" only where its own is "all" and the org limits it. */
export function feedModeWords(a: HubFeed['agents'][number], orgReferencesOnly: boolean | undefined): string {
  const only = a.references_only ? 'references only' : orgReferencesOnly ? 'references only (the org\'s setting)' : null
  if (a.wake) return only ? `wakeful; ${only}` : 'wakeful'
  if (a.wake_on_reference !== false) {
    return only ? `passive, ${only}; a mention or a reply still wakes it` : 'passive; a mention or a reply still wakes it'
  }
  return only ? `passive; ${only}` : 'passive'
}

/** The hubs of the org that say they have no feeds, named in one sentence (design 8: "without feed controls for that
 *  hub, and the app says why"); null when every hub has them or none is known to lack them. */
export function noFeedsHubsWhy(hubs: readonly NetHub[] | null | undefined): string | null {
  const off = (hubs ?? []).filter(h => !h.hidden && Array.isArray(h.features) && !h.features.includes('feeds'))
  if (!off.length) return null
  const names = off.map(h => feedHubWord(off, { hub: h.id }))
  const list = names.length === 1 ? names[0]! : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
  return `${list} ${off.length === 1 ? 'does' : 'do'} not support feeds yet: feeds need Mail hub 2.11.0 or later.`
}

/** THE ORG MAILBOX WINDOW'S FEEDS TAB. `open` opens it at one feed (a feed mention clicked without Hubchat). */
export function OrgFeedsTab({ slug, inbox, net, nodes, toast, onFocusAgent, open }: {
  slug: string; inbox: FeedsInbox; net?: FeedsNet; nodes: readonly ThreadNode[]; toast: ToastFn
  onFocusAgent?: (id: string) => void
  open?: { hub: string; slug: string; seq: number } | null
}) {
  const feeds = useMemo(() => (inbox?.feeds ?? []).filter(f => !f.gone), [inbox?.feeds])
  const may = inbox?.may_subscribe ?? []
  // feed threads (docs/rust-engine/feed-threads.md): the mark on the badge of an agent that has one, a badge also for
  // one that isn't subscribed now, and the picker that opens one. An engine without them sends no list: none of it.
  const threads = inbox?.feed_threads
  const hubs = net?.hubs ?? []
  const tierOf = new Map(nodes.map(n => [n.id, n.tier ?? undefined] as const))
  const [shown, setShown] = useState<string | null>(open ? feedKey(open) : null)
  useEffect(() => { if (open) setShown(feedKey(open)) }, [open?.hub, open?.slug, open?.seq])   // eslint-disable-line react-hooks/exhaustive-deps
  const why = noFeedsHubsWhy(hubs)
  return (
    <div className="org-feeds">
      {why && <div className="dim org-feeds-note" role="note">{why}</div>}
      {feeds.length === 0
        ? <div className="dim org-feeds-empty">No feeds yet. A feed joins this list when {threads ? 'you give an agent a thread with it in the threads tab, when ' : ''}an agent of this organization reads it, subscribes to it or posts to it, or when you set it to references only.</div>
        : (
          <div className="org-feeds-rows" role="list">
            <div className="org-feeds-head" aria-hidden="true"><span>feed</span><span>{threads ? 'agents' : 'subscribed'}</span><span /></div>
            {feeds.map(f => {
              const key = feedKey(f)
              const hubName = feedHubWord(hubs, f)
              const name = (f.name ?? '').trim()
              const subscribed = new Set(f.agents.map(a => a.name))
              const bound = (threads ?? []).filter(t => sameFeed(t, f))
              const has = new Set(bound.map(t => t.agent))
              const quiet = bound.filter(t => !subscribed.has(t.agent))
              const choices = [...new Set([...may, ...has])].filter(a => !subscribed.has(a)).map(id => ({ id, project: false }))
              const openable = threadNodeChoices(nodes, 'weak').filter(n => !has.has(n.id))
              const base = { hub: f.hub, feed: f.slug }
              return [
                <div key={key} role="listitem" className={'org-feeds-row' + (shown === key ? ' on' : '')} data-feed={f.slug} data-hub={f.hub}>
                  <span className="org-feeds-id">
                    <button type="button" className="org-feeds-open" aria-expanded={shown === key}
                      title={shown === key ? `Hide the posts of #${f.slug}` : `Show the posts of #${f.slug}`}
                      onClick={() => setShown(s => s === key ? null : key)}>
                      <FeedHex size="row" initials={feedInitials(f.name, f.slug)} />
                      <span className="org-feeds-name">{name || `#${f.slug}`}</span>
                    </button>
                    {name && <span className="org-feeds-slug dim">#{f.slug}</span>}
                    <span className="org-feeds-hub dim">on {hubName}</span>
                  </span>
                  <span className="org-feeds-links">
                    {f.agents.map(a => {
                      const mode = a.wake ? 'wakeful' : 'passive'
                      const words = feedModeWords(a, f.org_references_only)
                      const flip = `${a.name}: ${words}. Make it ${a.wake ? 'passive' : 'wakeful'}.`
                      const thread = has.has(a.name)
                      const off = thread ? closeFeedThreadWords({ agent: a.name, slug: f.slug }) : `Unsubscribe ${a.name} from #${f.slug}`
                      return (
                        <span key={a.name} className="badge aud-badge free org-feeds-agent" data-agent={a.name} data-wake={mode} title={thread ? `${words}\nHas a thread with this feed` : words}>
                          {/* the holder badge of the mailbox (HolderChips, the Threads tab's binders), with the wake
                              choice as its mark: the bell or the crossed bell, a button that changes it; the badge's
                              tooltip is the full mode, the bell's the mode and what pressing it does */}
                          <button type="button" className={'org-feeds-wake ' + (a.wake ? 'on' : 'off')} title={flip} aria-label={flip}
                            onClick={() => send(slug, toast, { action: 'wake', ...base, agent: a.name, wake: !a.wake },
                              a.wake ? `${a.name} now gets #${f.slug} passively` : `${a.name} is now woken by #${f.slug}`)}>
                            <svg viewBox="0 0 24 24" focusable="false" aria-hidden="true"><path d={a.wake ? BELL_PATH : BELL_OFF_PATH} /></svg>
                          </button>
                          {thread && <RefMark kind="thread" />}
                          <AgentName id={a.name} tier={tierOf.get(a.name)} onFocus={onFocusAgent} />
                          <button type="button" className="chip-x" title={off} aria-label={off}
                            onClick={() => thread ? sendFeedThread(slug, toast, 'close', f.ref, a.name)
                              : send(slug, toast, { action: 'unsubscribe', ...base, agent: a.name },
                                `${a.name} is no longer subscribed to #${f.slug}`)}><CloseIcon fontSize="inherit" /></button>
                        </span>
                      )
                    })}
                    {quiet.map(t => (
                      <span key={'thread:' + t.agent} className="badge aud-badge free org-feeds-agent" data-agent={t.agent} data-wake="none"
                        title={'Has a thread with this feed; not subscribed'}>
                        <RefMark kind="thread" />
                        <AgentName id={t.agent} tier={tierOf.get(t.agent)} onFocus={onFocusAgent} />
                        <button type="button" className="chip-x" title={closeFeedThreadWords(t)} aria-label={closeFeedThreadWords(t)}
                          onClick={() => sendFeedThread(slug, toast, 'close', t.feed, t.agent)}><CloseIcon fontSize="inherit" /></button>
                      </span>
                    ))}
                    {!f.agents.length && !quiet.length && <span className="org-feeds-nobody">{feedSubscriptionWords(f).replace(/^feed · /, '')}</span>}
                  </span>
                  <span className="org-feeds-actions">
                    <span className="org-feeds-picks">
                    <PickField label="Subscribe an agent…" disabled={!choices.length}
                      title={choices.length ? undefined : 'Every agent that may subscribe is subscribed'}
                      options={threadNodeOptions(choices, nodes)}
                      onPick={o => { if (o.id) send(slug, toast, { action: 'subscribe', ...base, agent: o.id, wake: true }, `${o.id} is subscribed to #${f.slug}, wakefully`) }} />
                    {threads && <PickField label="Open a thread for…" disabled={!openable.length}
                      title={openable.length ? 'Give one agent this feed: it reads, posts and subscribes here without holding the org mailbox'
                        : 'Every agent has a thread with this feed'}
                      options={threadNodeOptions(openable, nodes)}
                      onPick={o => { if (o.id) sendFeedThread(slug, toast, 'create', f.ref, o.id) }} />}
                    </span>
                    {/* the org's references-only value for the feed (K55 org level 2), on every row, also a feed nobody
                        is subscribed to: the window's own tick box (the Threads tab's "Show closed threads"), checked
                        as the pushed record says, so a refused click changes nothing */}
                    <label className="checkline org-feeds-refsonly"
                      title={`Posts in #${f.slug} reach this organization's agents only when one mentions the organization or replies to one `
                        + 'of its posts. That post brings the ones held before it. It applies to every subscribed agent, and agents that '
                        + 'subscribe without choosing get it. Only you can change it.'}>
                      <input type="checkbox" checked={!!f.org_references_only}
                        onChange={e => send(slug, toast, { action: 'org_references_only', ...base, org_references_only: e.target.checked },
                          e.target.checked ? `#${f.slug}: the org's agents now get posts only with a mention or a reply` : `#${f.slug}: each agent's own choice applies again`)} />
                      References only
                    </label>
                  </span>
                </div>,
                shown === key ? <FeedView key={key + ':view'} org={slug} feed={f} hubName={hubName} tierOf={tierOf} onFocusAgent={onFocusAgent} /> : null,
              ]
            })}
          </div>
        )}
    </div>
  )
}

/** One feed opened in the tab: its posts, oldest first and the newest last, paging back like any history, and its
 *  subscribers on the hub. Reading here marks nothing. The first page is read again when the feed's newest post
 *  moves in the window's record.
 *  Where the list stands (lead ruling 2026-12-17 18:27Z, look A): when the feed's first page arrives the list is at its
 *  end, the newest post, as a chat opens; when older posts load the reader's place stays. Nothing follows new posts
 *  while the feed is open: that is the feed-scroll committee's subject. */
function FeedView({ org, feed, hubName, tierOf, onFocusAgent }: {
  org: string; feed: HubFeed; hubName: string; tierOf: ReadonlyMap<string, string | undefined>
  onFocusAgent?: (id: string) => void
}) {
  const [posts, setPosts] = useState<FeedViewPost[] | null>(null)
  const [older, setOlder] = useState<string | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [subs, setSubs] = useState<FeedSubscribersAnswer | null>(null)
  const [busy, setBusy] = useState(false)
  const list = useRef<HTMLDivElement | null>(null)
  // what the next drawing of the posts does to the list's scroll: go to the end (the first page), or keep the
  // reader's place (older posts above it: the distance from the bottom stays), or nothing
  const place = useRef<'end' | { top: number; height: number } | null>(null)
  const firstPage = useRef(true)
  useLayoutEffect(() => {
    const l = list.current, p = place.current
    if (!l || !p || posts === null) return
    place.current = null
    l.scrollTop = p === 'end' ? l.scrollHeight : p.top + (l.scrollHeight - p.height)
  }, [posts])
  useEffect(() => {
    let dead = false
    feedPostsPage(org, feed.hub, feed.slug).then(page => {
      if (dead) return
      if (firstPage.current) { firstPage.current = false; place.current = 'end' }
      setPosts(was => merge(was, page.posts))
      setOlder(o => (o === null ? page.before_cursor ?? null : o))
      setErr(null)
    }, (e: Error) => { if (!dead) setErr(e.message || 'failed') })
    return () => { dead = true }
  }, [org, feed.hub, feed.slug, feed.newest_at])
  useEffect(() => {
    let dead = false
    feedSubscribersPage(org, feed.hub, feed.slug).then(s => { if (!dead) setSubs(s) }, () => { /* the count stays unknown */ })
    return () => { dead = true }
  }, [org, feed.hub, feed.slug, feed.subscribed])
  const loadOlder = () => {
    if (!older || busy) return
    setBusy(true)
    feedPostsPage(org, feed.hub, feed.slug, older).then(page => {
      const l = list.current
      if (l) place.current = { top: l.scrollTop, height: l.scrollHeight }
      setPosts(was => merge(was, page.posts))
      setOlder(page.before_cursor ?? null)
    }, (e: Error) => setErr(e.message || 'failed')).finally(() => setBusy(false))
  }
  const moreSubs = () => {
    if (!subs?.next) return
    feedSubscribersPage(org, feed.hub, feed.slug, subs.next).then(s => setSubs(was => ({ ...s, items: [...(was?.items ?? []), ...s.items] })), () => {})
  }
  // a mention inside a post: a feed opens (on this post's hub for the bare form); other kinds are not opened here
  const world = useMemo<RefWorld>(() => ({ org, feed: (ref, text) => feedRefAnswer(org, ref, { via: feed.hub, ...text }), handles: new Set(['feed']) }), [org, feed.hub])
  const onOpen = (r: ResolvedRef) => { if (r.ref.kind === 'feed') openResolvedFeed(org, r) }
  return (
    <div className="org-feed-view" role="region" aria-label={`Posts of #${feed.slug}`}>
      <div className="org-feed-posts" ref={list}>
        {older && <button type="button" className="org-feed-older" disabled={busy} onClick={loadOlder}>{busy ? 'Loading…' : 'Show older posts'}</button>}
        {err && <div className="dim" role="alert">The posts did not load ({err}).</div>}
        {posts === null && !err && <div className="dim">Loading posts…</div>}
        {posts?.length === 0 && <div className="dim">No posts yet.</div>}
        {posts?.map(p => <FeedPostRow key={p.id} org={org} feed={feed} post={p} tierOf={tierOf} onFocusAgent={onFocusAgent} world={world} onOpen={onOpen} />)}
      </div>
      <div className="org-feed-subscribers">
        <div className="field-label">{subs ? `${subs.count} subscriber${subs.count === 1 ? '' : 's'}` : 'subscribers'} on {hubName}</div>
        {subs?.items.map(s => <span key={s.from + '/' + (s.author_ref ?? '')} className="org-feed-subscriber"><HubContactChip address={'@net:' + s.from} /></span>)}
        {subs?.next && <button type="button" className="link" onClick={moreSubs}>more</button>}
      </div>
    </div>
  )
}

/** Posts by id, oldest first by sequence; a page read again replaces the posts it holds. */
function merge(was: FeedViewPost[] | null, page: readonly FeedViewPost[]): FeedViewPost[] {
  const by = new Map((was ?? []).map(p => [p.id, p]))
  for (const p of page) by.set(p.id, p)
  return [...by.values()].sort((a, b) => Number(a.seq) - Number(b.seq))
}

const size = (bytes: string | number) => {
  const n = Number(bytes)
  return !Number.isFinite(n) ? '' : n < 1024 ? `${n} B` : n < 1024 ** 2 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1024 ** 2).toFixed(1)} MB`
}

/** One post: who sent it (the org's own with the agent that wrote it), when, the post it answers, its text as Markdown
 *  through RefMdBody, authored prose as a mail body is (spec R1; @coordinator-opus 2026-12-17 23:06Z) (or
 *  "Post removed", K24: Hubchat's words), its files and its reactions. */
function FeedPostRow({ org, feed, post: p, tierOf, onFocusAgent, world, onOpen }: {
  org: string; feed: HubFeed; post: FeedViewPost; tierOf: ReadonlyMap<string, string | undefined>
  onFocusAgent?: (id: string) => void; world: RefWorld; onOpen: (r: ResolvedRef) => void
}) {
  const [whole, setWhole] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)
  const showWhole = () => {
    setLoading(true)
    feedWholeBody(org, feed.hub, feed.slug, p.id).then(setWhole, () => {}).finally(() => setLoading(false))
  }
  return (
    <div className={'org-feed-post' + (p.ours ? ' ours' : '')} data-post={p.id}>
      <div className="org-feed-by">
        {p.ours && <span className="org-feed-agent">
          {p.agent ? <AgentName id={p.agent} tier={tierOf.get(p.agent)} onFocus={onFocusAgent} /> : <span className="dim">agent not recorded</span>}
          <span className="dim"> as </span></span>}
        <HubContactChip address={'@net:' + p.sender} />
        <span className="dim org-feed-at" title={p.at}>{fmtShort(p.at)}</span>
      </div>
      {p.reply_to && <div className="org-feed-reply">{p.reply_to.quote ?? 'a post that is not available'}</div>}
      {p.removed
        ? <div className="org-feed-removed dim">Post removed</div>
        : <div className="org-feed-body"><RefMdBody className="md" html={md(whole ?? p.body)} world={p.ours ? world : worldWrittenBy(world, { from: '@net:' + p.sender, via: feed.hub })} onOpen={onOpen} /></div>}
      {!p.removed && p.body_bytes && whole === null && (
        <button type="button" className="link org-feed-whole" disabled={loading} onClick={showWhole}>
          {loading ? 'Loading…' : `Show the whole post (${size(p.body_bytes)})`}</button>
      )}
      {p.files.length > 0 && <div className="org-feed-files">
        {p.files.map(f => <a key={f.id} className="org-feed-file" href={feedFileUrl(org, feed.hub, feed.slug, p.id, f.id)} download={f.name}>
          {f.name} <span className="dim">· {f.mime} · {size(f.bytes)}</span></a>)}
      </div>}
      {p.reactions.length > 0 && <div className="org-feed-reactions">
        {p.reactions.map(r => <span key={r.emoji} className="org-feed-reaction" title={r.actors.join(', ')}>{r.emoji} {r.count}</span>)}
      </div>}
    </div>
  )
}
