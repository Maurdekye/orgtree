// canvas/refmd.ts — canonical references inside RENDERED MARKDOWN.
//
// Everywhere else a reference is decided in React, from the source text
// (`RefProse`). A mail body is not available as source text by the time it is
// on screen: it has already been through `marked` + DOMPurify and been handed
// to `dangerouslySetInnerHTML`, so there are no React children to decorate.
// This walks the DOM the sanitizer produced instead.
//
// FOUR THINGS THAT ARE NOT NEGOTIABLE HERE, each of them a way a naive
// "replace the token in the HTML string" version goes wrong:
//
//  1. IT NEVER WRITES HTML. Every chip is built with createElement and
//     textContent, so no string this function touches can re-enter the parser.
//     A regex over `innerHTML` would put author-controlled text back through
//     it and undo the sanitize that just ran.
//  2. CODE IS LEFT ALONE. A token inside `<code>`/`<pre>` is being QUOTED —
//     it is the thing being discussed, and turning it into a control changes
//     what the author wrote. Anchors are skipped for the same reason: a
//     control inside a link is two destinations in one target.
//  3. IT RE-RUNS WHEN THE ANSWER CHANGES, NOT WHEN THE HTML DOES. The index a
//     reference is judged against arrives after the body is on screen, so the
//     pass must run again on the SAME html — and must then find its own
//     previous chips rather than the tokens it already replaced, or it walks
//     over its own output and multiplies it.
//  4. IT DOES NOTHING WHEN NOTHING CHANGED. Rebuilding identical chips would
//     destroy the reader's text selection every time an unrelated poll
//     landed. `linkifyRefs` compares first and returns having touched no node.

import { resolveHubAddressAction, triggerHubAddress, useHubAddressState, hubAddressMenuEntries } from './agentmentions'
import { createNodeLinkEl } from './identity'
import { objectNavProps } from './objectnav'
import { mailLinkProps } from './mailidentity'
import { threadKey } from './hubthreads'
import { memo, useEffect, useRef, useSyncExternalStore } from 'react'
import { feedOffTitle, isMessageRef, projectFormPlain, refChipTitle, resolveRef, refToken, scanInlineMentions } from './reflinks'
import type { RefOutcome, RefWorld, ResolvedRef } from './reflinks'
import { ticketFlare } from './docketstatus'
import { parseRef, scanRefs, splitRefs } from './workrefs'
import type { MentionRef } from './workrefs'
import { useContextMenu } from './contextmenu'
import { USER_IDENTITY_TITLE, userMenuEntries } from './useridentity'
import { localFileLinkAt } from './localfile'
import { createRefMarkEl, hasRefMark } from './refmarks'
import { createObjectMentionButton, objectMentionsWrap, useObjectMentionsWrap } from './mentionwrap'
import { createNetMarkEl, createNetNameEls, isCurrentOrgAddress, ensureNetPicture, hubAddressTitle, netChipClass, netChipLabel, netChipSig, netMention, splitScheme, useNetMentionState } from './netmentions'
import { createThreadMarkEl, threadMarkSig, useThreadPictureState } from './threadpictures'
import { createFeedHexEl } from './feedmarks'
import { hubFeedsVersion, subscribeHubFeeds } from './feedrefs'

/** the attribute that makes an injected chip findable again on the next pass.
 *  It holds the ORIGINAL TOKEN, so undoing the injection is exact — the chip's
 *  visible text may be a title or a label and cannot be trusted to reproduce
 *  what the author wrote. */
const TOK = 'data-ref-token'
const OUT = 'data-ref-outcome'
/** the same marker for a BARE NAME written in ordinary prose (a docket item
 *  slug). It holds the name, which is also exactly the text it replaced, so
 *  undoing it is exact for the same reason. */
const MEN = 'data-ref-mention'
/** every rendered fact about one chip, for the cheap exit (`chipSig`) */
const SIG = 'data-ref-sig'

/** the word on an unavailable chip. Kept beside the React renderer's copy in
 *  reflinks.tsx and pinned against it by a check, because two renderings of
 *  one outcome that disagree is worse than either of them alone. */
const WHY_WORD: Record<RefOutcome, string> = {
  ready: '', pending: '…', foreign: 'other org',
  elsewhere: 'not from here', absent: 'unavailable',
}

const SKIP = new Set(['CODE', 'PRE', 'A', 'BUTTON'])

function inSkipped(node: Node): boolean {
  for (let p = node.parentElement; p; p = p.parentElement) {
    if (p.classList.contains('katex') || p.classList.contains('katex-display')) return true
    if (SKIP.has(p.tagName.toUpperCase())) return true
  }
  return false
}

/** EVERYTHING A CHIP RENDERS, in one string.
 *
 *  ⚠ THE CHEAP EXIT COMPARES THIS, not the outcome. Outcomes alone say
 *  "nothing changed" while the visible answer has changed: a document that
 *  gains its real title, a body that loses its handler. Anything the chip puts
 *  on screen belongs in here, or the pass skips a rebuild it needed. */
function chipSig(r: ResolvedRef, live: boolean): string {
  const threadPic = r.ref.kind === 'thread' && r.outcome === 'ready'
    ? threadMarkSig(r.ref.org, r.ref.contact ?? '', r.ref.id) : ''
  return [r.outcome, live ? '1' : '0', r.label, r.why,
    r.tier ?? '', r.atDestination ? '1' : '0', r.copyTitle === undefined ? '0' : '1',
    r.copyTitle ?? '', r.flare ? `${r.flare.cls}|${r.flare.tip}` : '', threadPic,
    r.feed ? `${r.feed.initials}|${r.feed.picture ? 'p' : ''}|${r.feed.full ?? ''}` : ''].join(' ')
}

function hubChipSig(address: string): string {
  const action = resolveHubAddressAction(address.toLowerCase())
  ensureNetPicture(address)
  return ['hub', action.kind, hubAddressTitle(address), netChipSig(netMention(address))].join('|')
}

function hubChipEl(doc: Document, token: string): HTMLElement {
  const addr = token.toLowerCase()
  const action = resolveHubAddressAction(addr)
  const inert = action.kind === 'inert'
  const info = netMention(addr)
  const el = doc.createElement('button')
  el.type = 'button'
  el.className = `ref-chip ref-hub ${inert ? 'inert' : 'live'} ${netChipClass(info)}`
  el.title = hubAddressTitle(addr)
  el.setAttribute(TOK, token)
  el.setAttribute('data-hub-ref', addr)
  el.setAttribute('data-hub-address', addr)
  // the current org's own address is not sensitive: its text is exempt from the text patterns too (data-streamer-visible)
  if (isCurrentOrgAddress(addr)) el.setAttribute('data-streamer-visible', ''); else el.setAttribute('data-streamer-field', 'external')
  el.setAttribute('data-net-kind', info.kind)
  el.setAttribute('data-net-icon', info.icon)
  if (inert) el.setAttribute('aria-disabled', 'true')
  el.setAttribute(SIG, hubChipSig(token))
  el.addEventListener('click', e => {
    e.stopPropagation()
    e.preventDefault()
    if (!inert) triggerHubAddress(addr)
  })
  el.appendChild(createNetMarkEl(doc, info))
  const span = doc.createElement('span')
  span.className = 'ref-id'
  const [scheme, rest] = splitScheme(token)
  if (scheme) {
    const dim = doc.createElement('span')
    dim.className = 'net-scheme'
    dim.textContent = scheme
    span.appendChild(dim)
  }
  span.appendChild(doc.createTextNode(rest))
  el.appendChild(span)
  el.append(...createNetNameEls(doc, info))
  const label = netChipLabel(info)
  if (label) el.setAttribute('aria-label', label)
  return el
}

/** build one chip as DOM. Mirrors `RefChip`; `refchip.test` holds the two
 *  together. */
function chipEl(doc: Document, r: ResolvedRef,
  clickable: boolean): HTMLElement {
  const live = r.outcome === 'ready' && clickable && !r.atDestination
  const cls = `ref-chip ref-${r.ref.kind} ref-${r.outcome}` + (isMessageRef(r) ? ' ref-message' : '')
    + (r.atDestination ? ' ref-here' : '') + (r.flare ? ` ref-flare ${r.flare.cls}` : '')
  if (r.ref.kind === 'agent' && r.outcome === 'ready') {
    const el = createNodeLinkEl(doc, {
      id: r.ref.id,
      tier: r.tier,
      label: r.label,
      why: r.why,
      live,
      atDestination: r.atDestination,
      className: cls,
    })
    el.setAttribute(TOK, r.token)
    el.setAttribute(OUT, r.outcome)
    el.setAttribute(SIG, chipSig(r, live))
    return el
  }
  // a feed: the hexagon and its name in the pointed-end outline, as `RefChip` draws it; never wrapped
  if (r.ref.kind === 'feed' && r.outcome === 'ready') {
    const el = doc.createElement(live ? 'button' : 'span')
    if (live) (el as HTMLButtonElement).type = 'button'
    el.className = cls + ' feed-chip'
    el.title = r.why
    el.setAttribute(TOK, r.token)
    el.setAttribute(OUT, r.outcome)
    el.setAttribute(SIG, chipSig(r, live))
    el.setAttribute('data-copy-ref', r.feed?.full ?? r.token)
    // its right-click menu (K19), as RefChip's
    if (live) for (const [key, value] of Object.entries(objectNavProps('feed', r.feed?.full ?? r.token))) if (value !== undefined) el.setAttribute(key, String(value))
    el.addEventListener('mousedown', (e) => { if ((e as MouseEvent).button !== 0) e.stopPropagation() })
    el.appendChild(createFeedHexEl(doc, r.feed?.initials ?? '', r.feed?.picture, true))
    const name = doc.createElement('span')
    name.className = 'feed-chip-name'
    name.textContent = r.label
    el.appendChild(name)
    return el
  }
  // a feed that can't open (K23): the neutral outline, a grey dot, its name and the one-word verdict, as `RefChip`
  if (r.ref.kind === 'feed') {
    const el = doc.createElement('span')
    el.className = cls + ' feed-chip feed-chip-off'
    el.title = feedOffTitle(r)
    el.setAttribute(TOK, r.token)
    el.setAttribute(OUT, r.outcome)
    el.setAttribute(SIG, chipSig(r, false))
    el.setAttribute('data-copy-ref', r.token)
    el.addEventListener('mousedown', (e) => { if (e.button !== 0) e.stopPropagation() })
    const dot = doc.createElement('span')
    dot.className = 'feed-dot'
    dot.setAttribute('aria-hidden', 'true')
    const name = doc.createElement('span')
    name.className = 'feed-chip-name'
    name.textContent = r.label
    const why = doc.createElement('span')
    why.className = 'ref-why'
    why.textContent = WHY_WORD[r.outcome]
    el.append(dot, name, why)
    return el
  }
  const el: HTMLElement = live && hasRefMark(r.ref.kind) ? createObjectMentionButton(doc)
    : doc.createElement(live ? 'button' : 'span')
  if (live && el.tagName === 'BUTTON') (el as HTMLButtonElement).type = 'button'
  el.className = cls
  // a ready ticket or presentation, or a message that wears a flare: its title, led by its flare's words
  if ((r.ref.kind === 'item' || r.ref.kind === 'doc' || (r.flare && (isMessageRef(r) || r.ref.kind === 'app'))) && r.outcome === 'ready') {
    const title = refChipTitle(r)
    if (title) el.title = title
  } else el.title = r.why
  el.setAttribute(TOK, r.token)
  el.setAttribute(OUT, r.outcome)
  el.setAttribute(SIG, chipSig(r, live))
  el.addEventListener('mousedown', (e) => { if (e.button !== 0) e.stopPropagation() })
  if (r.ref.kind === 'mail' && r.ref.id === '@user' && r.outcome === 'ready') { el.setAttribute('data-user-identity', r.ref.org); el.title = USER_IDENTITY_TITLE }
  if (r.ref.kind === 'agent') el.setAttribute('data-copy-agent-name', r.ref.id)
  if (live && r.ref.kind === 'item') for (const [key, value] of Object.entries(objectNavProps('ticket', r.ref.id, r.ref.org))) {
    if (value !== undefined) el.setAttribute(key, value)
  }
  if (live && r.ref.kind === 'doc') for (const [key, value] of Object.entries(objectNavProps('document', r.ref.id, r.ref.org))) {
    if (value !== undefined) el.setAttribute(key, value)
  }
  if (live && (r.ref.kind === 'app' || r.ref.kind === 'panel')) for (const [key, value] of Object.entries(objectNavProps(r.ref.kind, r.ref.id, r.ref.org))) {
    if (value !== undefined) el.setAttribute(key, value)
  }
  if (live && r.ref.kind === 'mail' && r.ref.box) for (const [key, value] of Object.entries(mailLinkProps({ ...r.ref, box: r.ref.box }))) {
    if (value !== undefined) el.setAttribute(key, value)
  }
  // a hub thread's link raises the thread's own menu, as its chip on the canvas does (objectnavhost.tsx)
  if (live && r.ref.kind === 'thread') for (const [key, value] of Object.entries(objectNavProps('thread', threadKey(r.ref.contact ?? '', r.ref.id), r.ref.org))) {
    if (value !== undefined) el.setAttribute(key, value)
  }
  if (r.copyTitle !== undefined) el.setAttribute('data-copy-ticket-title', r.copyTitle)
  // the kind's mark on the left of a resolved chip, as `RefChip` draws it
  // @user is a plain identity link, not a mail link: no envelope (USER 2026-11-03 m2ba1f3a2299a, m2157b88ea18e)
  if (r.outcome === 'ready' && hasRefMark(r.ref.kind) && !(r.ref.kind === 'mail' && r.ref.id === '@user')) {
    el.appendChild(r.ref.kind === 'thread'
      ? createThreadMarkEl(doc, r.ref.org, r.ref.contact ?? '', r.ref.id)
      : createRefMarkEl(doc, r.ref.kind))
  }
  // ⚠ APPENDED, NOT ASSIGNED: `textContent =` wipes the model icon above.
  //
  // ⚠ THE TOKEN IS SHOWN ON A FAILED REF, the label only on a live one —
  // the same rule as the React chip, and for the same reason: whoever has to
  // fix a broken reference needs to see what was actually written.
  el.appendChild(doc.createTextNode(
    r.outcome === 'ready' ? r.label : r.token))
  if (r.outcome !== 'ready') {
    const why = doc.createElement('span')
    why.className = 'ref-why'
    why.textContent = WHY_WORD[r.outcome]
    el.appendChild(why)
  }
  return el
}

/** BARE DOCKET NAMES INSIDE RENDERED MARKDOWN (user requirement 2026-09-12).
 *
 *  A docket description used to render as plain React text, where `RefProse`
 *  turned an exact item name written in ordinary prose into a control. Now it
 *  renders as Markdown, so the same names arrive here as text nodes in
 *  sanitized HTML and there are no React children to decorate — exactly the
 *  situation this module already exists for. Doing it in THIS walk rather
 *  than a second pass of its own is deliberate: two passes would fight over
 *  the same text nodes, and each would see the other's chips as prose.
 *
 *  ⚠ ITEMS ONLY. `RefProse` filters bare AGENT names out for a reason worth
 *  repeating — an ordinary word that happens to match a live agent's name must
 *  not silently become a destination. */
export interface MentionWorld {
  /** the names that may be matched. Membership is the whole rule: a name
   *  absent from the map is left as prose. */
  index: ReadonlyMap<string, MentionRef>
  /** what a click does. Without it the name is marked but inert, the same
   *  read-only rendering `WorkRefText` falls back to. */
  onPick?: (slug: string) => void
}

/** the item entries of a mention index, as `splitRefs` wants them. Returns
 *  null when there is nothing to scan for, which is the signal to skip the
 *  mention half of the walk entirely. */
function itemsOf(m: MentionWorld | null | undefined):
Map<string, MentionRef> | null {
  if (!m || m.index.size === 0) return null
  const out = new Map<string, MentionRef>()
  for (const [name, ref] of m.index) if (ref.kind === 'item') out.set(name, ref)
  return out.size ? out : null
}

/** WHAT THIS PASS IS ABLE TO FIND AT ALL — the other half of the cheap exit,
 *  and the half a chip cannot supply.
 *
 *  ⚠ AN UNKNOWN NAME LEAVES NO CHIP BEHIND, which is why comparing chips is
 *  not enough. A typed token always produces one whatever its outcome, so a
 *  world that changes is always visible in something already on screen. A
 *  bare name that is not in the index is just prose — so when the index later
 *  GAINS that name there is nothing whose signature disagrees, every existing
 *  chip still matches, and the pass would exit having never looked at the
 *  word that just became a destination. (account-pro found exactly this
 *  reviewing 704d946: two names, one in the index, and adding the second
 *  changed nothing on screen.)
 *
 *  So each host also records the NAME SET the last pass scanned for, and the
 *  exit requires that to match too.
 *
 *  ⚠ THE COMPARISON IS EXACT, NOT A FINGERPRINT, and the first attempt at
 *  this got it wrong. A hash of the names is by construction lossy, and the
 *  loss lands exactly where the bug does — on a set that CHANGED while
 *  hashing the same, whereupon the exit fires and the new name never links.
 *  It is not theoretical: `an-ticket` and `c0-ticket` are both ordinary
 *  slugs and collide under a polynomial hash (97·31+110 = 99·31+48), so
 *  swapping one for the other left the fingerprint identical (account-pro's
 *  fourth probe on 075a63f). No second accumulator saves it either when both
 *  are fed the same per-name hash. Set membership cannot collide, costs the
 *  same O(n) walk, and allocates nothing per pass.
 *
 *  ⚠ AND IT IS THE CONTENTS, NOT THE MAP. The docket rebuilds its index from
 *  a re-fetched list every poll, so a new Map with identical contents arrives
 *  every few seconds. Comparing by reference would rebuild every chip on
 *  every poll and drop the reader's text selection each time — trading a
 *  missed link for a worse fault. Order does not count either, because
 *  insertion order only follows the fetch.
 *
 *  Kept beside the host rather than on it: the set is unbounded in the number
 *  of docket items, and a multi-kilobyte attribute on a rendered description
 *  is a poor place for a cache. Absence can only cost one extra rebuild, so
 *  the record failing to be there is always safe. */
const SCANNED = new WeakMap<HTMLElement, { names: Set<string>; agents: Set<string> | null; live: boolean; wrap: boolean
  /** the host's whole text when the scan found nothing AND it held no `@`:
   *  the facts the plain-body exit in linkifyRefs needs (see there) */
  plain?: string }>()

function sameScan(host: HTMLElement, items: Map<string, MentionRef> | null,
  live: boolean, world: RefWorld): boolean {
  const prev = SCANNED.get(host)
  if (!prev || prev.live !== live || prev.wrap !== objectMentionsWrap(host.ownerDocument)) return false
  if (prev.names.size !== (items ? items.size : 0)) return false
  if (items) for (const name of items.keys()) if (!prev.names.has(name)) return false
  const curAgents = world.agents instanceof Map ? world.agents : null
  if ((prev.agents === null) !== (curAgents === null)) return false
  if (prev.agents && curAgents) {
    if (prev.agents.size !== curAgents.size) return false
    for (const a of curAgents.keys()) if (!prev.agents.has(a)) return false
  }
  return true
}

function rememberScan(host: HTMLElement, items: Map<string, MentionRef> | null,
  live: boolean, world: RefWorld, plain?: string): void {
  const curAgents = world.agents instanceof Map ? new Set(world.agents.keys()) : null
  SCANNED.set(host, { names: new Set(items ? items.keys() : []), agents: curAgents, live,
    wrap: objectMentionsWrap(host.ownerDocument), ...(plain !== undefined ? { plain } : {}) })
}

/** everything one mention chip renders, for the cheap exit — the mirror of
 *  `chipSig`. The title rides along because it is on the element as copy text
 *  (`data-copy-ticket-title`), so a renamed item must rebuild. */
function mentionSig(ref: MentionRef, live: boolean): string {
  return ['m', live ? '1' : '0',
    ref.kind === 'item' ? ref.slug : '', ref.kind === 'item' ? ref.title ?? '' : '',
    ref.kind === 'item' ? String(ref.status ?? '') : ''].join('|')
}

/** build one bare-name chip as DOM. Mirrors `WorkRefText`'s item branch;
 *  `docketdesc.test` §4c and `docketrefs.test` §7 hold the two together. */
function mentionEl(doc: Document, ref: MentionRef,
  onPick?: (slug: string) => void, org?: string): HTMLElement {
  const slug = ref.kind === 'item' ? ref.slug : ''
  const live = !!onPick
  const el = live ? createObjectMentionButton(doc) : doc.createElement('span')
  // a live ticket link shows the item's title and wears its status flare, as
  // `WorkRefText` does (USER 2026-10-27 m3eb804e5023a, m43beb8089dd4), and its
  // hover gives the slug (USER 2026-10-29 m3ad5633675ff); MEN keeps the name
  // the prose holds, so undoing the chip stays exact
  const title = live && ref.kind === 'item' && ref.title?.trim() ? ref.title : undefined
  const flare = live && ref.kind === 'item' ? ticketFlare(ref) : undefined
  if (live) {
    if (el.tagName === 'BUTTON') (el as HTMLButtonElement).type = 'button'
    el.className = 'docket-ref' + (flare ? ` ref-flare ${flare.cls}` : '')
    el.title = flare ? `${flare.tip} · ${slug}` : slug
  }
  el.setAttribute(MEN, slug)
  if (live) for (const [key, value] of Object.entries(objectNavProps('ticket', slug, org))) {
    if (value !== undefined) el.setAttribute(key, value)
  }
  el.setAttribute(SIG, mentionSig(ref, live))
  if (ref.kind === 'item' && ref.title !== undefined) {
    el.setAttribute('data-copy-ticket-title', ref.title)
  }
  // a live ticket link wears the docket mark, as `WorkRefText` draws it
  if (live) el.appendChild(createRefMarkEl(doc, 'item'))
  el.appendChild(doc.createTextNode(title ?? slug))
  return el
}

/** every chip this module has injected into `host`, in document order */
function injected(host: HTMLElement): HTMLElement[] {
  return [...host.querySelectorAll(`[${TOK}],[${MEN}]`)] as HTMLElement[]
}

/** undo every injection, exactly, leaving the text the author wrote.
 *  `normalize()` re-joins the split text nodes so the next pass sees whole
 *  strings — without it a token that had been chipped would arrive as three
 *  neighbouring text nodes and match nothing. */
export function unlinkifyRefs(host: HTMLElement): number {
  const chips = injected(host)
  for (const el of chips) {
    el.replaceWith(host.ownerDocument.createTextNode(
      el.getAttribute(TOK) ?? el.getAttribute(MEN) ?? el.textContent ?? ''))
  }
  if (chips.length) host.normalize()
  // the host no longer claims to have scanned for anything
  SCANNED.delete(host)
  return chips.length
}

/** Decide every canonical token inside `host` and render it as a chip.
 *
 *  Returns the number of chips present afterwards, or -1 for "nothing needed
 *  doing" — which is a DIFFERENT fact and the one that protects the reader's
 *  selection, so it is reported rather than folded into 0.
 *
 *  ⚠ `clickable` FOLLOWS THE CALLER'S HANDLER. With no `onOpen` there is
 *  nothing to click, so a chip is rendered as inert text rather than as a
 *  button that swallows the click and does nothing. */
export function linkifyRefs(host: HTMLElement, world: RefWorld,
  clickable = true, mentions?: MentionWorld | null): number {
  const doc = host.ownerDocument
  const items = itemsOf(mentions)
  const live = !!mentions?.onPick
  const existing = injected(host)
  if (existing.length) {
    // ⚠ THE CHEAP EXIT, AND THE ONLY ONE. Every chip still says what it would
    // say if rebuilt, AND nothing new could be found in the prose between
    // them → touch nothing. A pass that rebuilt regardless would drop the
    // reader's selection on every poll that changed nothing; a pass that
    // trusted the chips alone would never notice a name entering the index
    // (see `SCANNED`).
    const same = sameScan(host, items, live, world) && existing.every((el) => {
      const name = el.getAttribute(MEN)
      if (name !== null) {
        // a bare name is judged against the index the caller holds NOW: an
        // item that has gone, or a surface that lost its handler, must stop
        // being a control rather than keep a chip nothing stands behind
        const ref = items?.get(name)
        return !!ref && el.getAttribute(SIG) === mentionSig(ref, live)
      }
      const tok = el.getAttribute(TOK) ?? ''
      if (/^@(?:net|org):/i.test(tok)) {
        return el.getAttribute(SIG) === hubChipSig(tok)
      }
      let r: ResolvedRef | null = null
      const parsed = parseRef(tok)
      if (parsed) {
        r = { ...resolveRef(parsed, world), token: tok }
      } else if (tok.startsWith('@') && !tok.includes(':')) {
        const id = tok.slice(1).toLowerCase()
        if (id === 'user') {
          const resolved = resolveRef({ kind: 'mail', org: world.org, box: 'user', id: '@user' }, world)
          r = {
            ...resolved,
            token: tok,
            label: '@user',
            why: resolved.outcome === 'ready' ? "open the user's inbox" : resolved.why,
          }
        } else if (world.agents instanceof Map && world.agents.has(id)) {
          r = { ...resolveRef({ kind: 'agent', org: world.org, id }, world), token: tok }
        }
      }
      if (!r) return false
      // ⚠ THE WHOLE RENDERED ANSWER, not just the outcome — see `chipSig`.
      // `clickable` is part of it: one `ready` reference is a control on a
      // surface with a handler and inert text on one without.
      return el.getAttribute(SIG)
        === chipSig(r, r.outcome === 'ready' && clickable && !r.atDestination)
    })
    if (same) return -1
    unlinkifyRefs(host)
  } else {
    // ⚠ THE PLAIN-BODY EXIT (4.6.1, refmdcheap.test.tsx). useRefMd runs this
    // after EVERY render, and a body with no chips used to be walked and
    // scanned again each time: every plain row of every desk, per re-render.
    // Skipping is sound only on the same facts that produced "nothing": the
    // same text, the same scan inputs (`sameScan`), and no `@` in it, because
    // typed tokens and `@name` mentions are judged against the world, while
    // bare docket names depend only on the names `sameScan` compares.
    const prev = SCANNED.get(host)
    if (prev?.plain !== undefined && prev.plain === host.textContent
      && sameScan(host, items, live, world)) return -1
  }
  const texts: Text[] = []
  const walk = doc.createTreeWalker(host, 4 /* SHOW_TEXT */)
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const t = n as Text
    // ⚠ THE `@` SHORTCUT ONLY HOLDS FOR TYPED TOKENS. A bare docket name
    // carries no sigil at all, so a surface that scans for them must look at
    // every text node — skipping on `@` there would silently link nothing.
    if (!t.data || (!items && !t.data.includes('@'))) continue
    if (inSkipped(t)) continue
    texts.push(t)
  }
  let count = 0
  for (const t of texts) {
    const s = t.data
    const parts: Node[] = []
    let made = 0
    const bareText = (text: string) => {
      if (!text) return
      if (!items) { parts.push(doc.createTextNode(text)); return }
      for (const part of splitRefs(text, items)) {
        if (part.ref) {
          parts.push(mentionEl(doc, part.ref, mentions?.onPick, world.org))
          made += 1
        } else parts.push(doc.createTextNode(part.text))
      }
    }
    /** the prose BETWEEN typed tokens — where `@<name>`, `@net:`, `@org:` and
     *  bare docket names may still be found. Typed tokens are matched first and
     *  their spans are never re-scanned, so the slug inside `@item:org/slug`
     *  can never also become a mention. */
    const plain = (text: string) => {
      if (!text) return
      const inlineHits = scanInlineMentions(text, world)
      if (!inlineHits.length) {
        bareText(text)
        return
      }
      let cur = 0
      for (const h of inlineHits) {
        if (h.index > cur) bareText(text.slice(cur, h.index))
        if (h.ref) {
          parts.push(chipEl(doc, h.ref, clickable))
          made += 1
        } else if (h.hub) {
          parts.push(hubChipEl(doc, h.token))
          made += 1
        }
        cur = h.index + h.token.length
      }
      if (cur < text.length) bareText(text.slice(cur))
    }
    let last = 0
    // ⚠ THE SHARED SCANNER, not a second loop over the same pattern: both
    // boundaries live in `scanRefs`, and a renderer with its own loop is one
    // that can miss one of them.
    for (const hit of scanRefs(s)) {
      if (hit.index > last) plain(s.slice(last, hit.index))
      const r = { ...resolveRef(hit.ref, world), token: hit.token }
      // a project's long form naming no live project stays as written
      if (projectFormPlain(r)) parts.push(doc.createTextNode(hit.token))
      else {
        parts.push(chipEl(doc, r, clickable))
        made += 1
      }
      last = hit.index + hit.token.length
    }
    if (last < s.length) plain(s.slice(last))
    if (!made) continue
    const frag = doc.createDocumentFragment()
    for (const node of parts) frag.appendChild(node)
    t.replaceWith(frag)
    count += made
  }
  // ⚠ RECORDED EVEN WHEN NOTHING WAS DECORATED. "I looked for these names and
  // found none" is the fact the next pass needs; without it a host with no
  // chips would be indistinguishable from one never scanned, and the exit
  // above would have nothing to compare when chips do appear.
  const text = host.textContent ?? ''
  rememberScan(host, items, live, world, count === 0 && !text.includes('@') ? text : undefined)
  return count
}

/** The click, delegated. One listener on the container rather than one per
 *  chip: the chips are replaced wholesale on every re-run, so per-element
 *  handlers would have to be re-attached each time and a missed one is a dead
 *  control that looks alive.
 *
 *  ⚠ THE OUTCOME IS DECIDED AGAIN AT CLICK TIME, against the world the caller
 *  holds NOW. The chip is a picture of a past decision; acting on the picture
 *  would open a target that has since gone. */
export function refClickHandler(worldOf: () => RefWorld | null | undefined,
  onOpen: (r: ResolvedRef) => void,
  mentionsOf?: () => MentionWorld | null | undefined) {
  return (e: Event): void => {
    const el = (e.target as Element | null)?.closest?.(`[${TOK}],[${MEN}]`)
    if (!el) return
    const name = el.getAttribute(MEN)
    if (name !== null) {
      // ⚠ DECIDED AGAIN AT CLICK TIME, like a typed reference: the index the
      // chip was drawn against may no longer hold the name.
      const m = mentionsOf?.()
      if (!m?.onPick || m.index.get(name)?.kind !== 'item') return
      e.stopPropagation()
      e.preventDefault()
      m.onPick(name)
      return
    }
    const tok = el.getAttribute(TOK) ?? ''
    if (/^@(?:net|org):/i.test(tok)) {
      e.stopPropagation()
      e.preventDefault()
      triggerHubAddress(tok.toLowerCase())
      return
    }
    // ⚠ THE WORLD IS CHECKED BEFORE IT IS USED. The listener outlives the
    // world it was attached with, and `resolveRef` reads `world.org`
    // immediately — so a click on a stale chip throws before any later guard.
    const world = worldOf()
    if (!world) return
    const parsed = parseRef(tok)
    let r: ResolvedRef | null = null
    if (parsed) {
      r = { ...resolveRef(parsed, world), token: tok }
    } else if (tok.startsWith('@') && !tok.includes(':')) {
      const id = tok.slice(1).toLowerCase()
      if (id === 'user') {
        const resolved = resolveRef({ kind: 'mail', org: world.org, box: 'user', id: '@user' }, world)
        r = {
          ...resolved,
          token: tok,
          label: '@user',
          why: resolved.outcome === 'ready' ? "open the user's inbox" : resolved.why,
        }
      } else if (world.agents instanceof Map && world.agents.has(id)) {
        r = { ...resolveRef({ kind: 'agent', org: world.org, id }, world), token: tok }
      }
    }
    if (!r) return
    // ⚠ `atDestination` IS REFUSED HERE, not only by the renderer that draws
    // it as a span. This listener is delegated on the container, so a click
    // can reach it from a chip the renderer did not draw this pass — and a
    // reference to where you already are is not somewhere to go.
    if (r.outcome !== 'ready' || r.atDestination) return
    // the body sits inside a row/pane that selects on click — a reference
    // must not also change the selection under the reader
    e.stopPropagation()
    e.preventDefault()
    onOpen(r)
  }
}

/** The whole thing, bound to one rendered container.
 *
 *  Put the returned ref on the element whose innerHTML `md()` produced. The
 *  pass runs after EVERY render, deliberately: this side cannot know whether
 *  React replaced the html (which wipes the chips) or left it alone (which
 *  does not), and asking is guesswork where the cheap exit is a fact. When
 *  nothing changed the pass reads the chips it already made and returns.
 *
 *  The listener is attached ONCE and reads the current world through a ref,
 *  because the chips it serves are replaced under it on every rebuild. */
export function useRefMd(world: RefWorld | null | undefined,
  onOpen?: (r: ResolvedRef) => void,
  mentions?: MentionWorld | null) {
  useHubAddressState()
  useNetMentionState()
  useThreadPictureState()
  // a feed chip's name, picture or verdict arrives later (the pushed record, a batched lookup, a picture fetch):
  // redraw then, as RefChip does (Mail hub feeds, 4.14.0)
  useSyncExternalStore(subscribeHubFeeds, hubFeedsVersion, hubFeedsVersion)
  useObjectMentionsWrap()
  const host = useRef<HTMLDivElement | null>(null)
  const worldRef = useRef(world)
  worldRef.current = world
  const openRef = useRef(onOpen)
  openRef.current = onOpen
  // read through a ref for the same reason the world is: the listener is
  // attached once and outlives every index it was attached with
  const mentionRef = useRef(mentions)
  mentionRef.current = mentions
  useEffect(() => {
    const el = host.current
    if (!el) return
    const h = refClickHandler(() => worldRef.current,
      (r) => { if (worldRef.current) openRef.current?.(r) },
      () => mentionRef.current)
    el.addEventListener('click', h)
    return () => el.removeEventListener('click', h)
  }, [])
  useEffect(() => {
    if (!host.current) return
    // ⚠ NO WORLD MEANS NO JUDGEMENT, not a world of nothing. A caller that
    // has not been given an org cannot tell a local reference from a foreign
    // one, and an empty `RefWorld` would answer "another org" to every token
    // in the app's own prose.
    //
    // ⚠ AND LOSING THE WORLD TAKES THE CHIPS WITH IT: buttons that still look
    // live and have nothing behind them. Undoing the injection restores
    // exactly the token the author wrote.
    // ⚠ AND IT TAKES THE BARE NAMES WITH IT. A surface that has lost its
    // world reverts ALL of its chips, not the typed half: half-live prose is
    // harder to read than plain prose, and says nothing true about the rest.
    if (world) linkifyRefs(host.current, world, !!onOpen, mentions)
    else unlinkifyRefs(host.current)
  })
  return host
}

/** A markdown body with its references live — the whole thing in one element,
 *  for the surfaces that render `md()` into a div and nothing else.
 *
 *  `html` is what `md()` returned. It is passed in rather than produced here
 *  because the call sites already choose their own image base, and the base
 *  is per-author.
 *
 *  MEMOIZED: the same text, world and handlers draw nothing. Each draw walks the whole body again for its links, and the
 *  waiting mail of an open desk was drawn with every draw of the desk (51,000 times in 20 s with 37 desks, 2026-12-26).
 *  A world whose answers change is a new one (reflinks.tsx), and names from the hub are read in here. */
export const RefMdBody = memo(function RefMdBody({ html, world, onOpen, className, el, mentions, id }: {
  html: { __html: string }
  world?: RefWorld | null
  onOpen?: (r: ResolvedRef) => void
  className?: string
  /** for a control the body describes (`aria-describedby`) */
  id?: string
  /** bare docket names to mark as well as canonical tokens. Omitted by every
   *  surface but the docket's own description, which is where prose naming an
   *  item by its plain slug is the normal way to write. */
  mentions?: MentionWorld | null
  /** the element to render, because a call site's LAYOUT is not this
   *  component's business: the folded-notice list puts its body in a `span`
   *  inside a flex row, and quietly promoting it to a `div` would be this
   *  wrapper changing a page it was only meant to decorate. */
  el?: 'div' | 'span'
}) {
  const host = useRefMd(world, onOpen, mentions)
  const menu = useContextMenu()
  const Tag = (el ?? 'div') as 'div'
  // rx-scope: the theme's rich-formatting rules (callouts, highlights, spans) reach every RefMdBody, also one
  // without the .md layout rules (user 2026-12-07 md62b9e1f38ea: rich formatting is part of the global set);
  // a .md body has them already
  const isMd = !!className && className.split(/\s+/).includes('md')
  return <><Tag ref={host} id={id} className={isMd ? className : className ? 'rx-scope ' + className : 'rx-scope'}
    onContextMenu={e => {
      const file = localFileLinkAt(e.target, e.currentTarget)
      if (file) menu.open(e, [], file)
      else {
        const user = (e.target as Element)?.closest?.('[data-user-identity]')
        if (user && e.currentTarget.contains(user)) {
          const ref = world ? resolveRef({ kind: 'mail', org: world.org, box: 'user', id: '@user' }, world) : null
          menu.open(e, userMenuEntries(user, (user.tagName === 'BUTTON' || user.getAttribute('role') === 'button') && onOpen && ref ? () => onOpen(ref) : undefined), user)
          return
        }
        const hub = (e.target as Element)?.closest?.('[data-hub-address]')
        if (!hub || !e.currentTarget.contains(hub)) return
        const address = hub.getAttribute('data-hub-address')!
        menu.open(e, hubAddressMenuEntries(hub, address), hub)
      }
    }} dangerouslySetInnerHTML={html} />{menu.node}</>
})

export { refToken }
