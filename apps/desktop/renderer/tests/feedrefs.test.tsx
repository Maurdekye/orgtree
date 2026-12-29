// feedrefs.test.tsx — feed mentions in Orgtree's desktop (Orgtree 4.14.0, Mail hub 2.11.0 feeds; design rev 14
// sections 5.5 and 6.1, clarification K18, the lead's link ruling of 2026-12-17):
//   §1 the grammar: `@feed:<hub>/<slug>` and the hand-typed `@feed:<slug>`, boundaries, refusals
//   §2 the writer: the hub part is the hyphen-free hub id cut to 8, grown 4 at a time while two hubs share it
//   §3 the reader: a hub part names the one hub whose id it prefixes; none or two is unavailable, never a guess
//   §4 resolveRef: a feed token is judged against its hub, never against an org; label, hover, copy
//   §5 the chip: the hexagon avatar with initials or the picture, the pointed-end outline's class, the click
//   §6 the store's answer: the org's feeds and hubs decide ready / absent; the bare form finds the one hub
//   §7 the click: Hubchat's feed link with the full hub id, else the org mailbox's Feeds tab
//   §8 the feeds team's shared fixture (feed-mention-fixture.json, a byte-for-byte copy of the team's
//      feeds-design/mention-fixture.json): parse, prose, write, resolve and the `#` trigger rows
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs feedrefs
import { flush, inAct, mountView } from './harness'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { findRefs, parseRef, scanRefs } from '../../../../packages/contracts/reference-tokens'
import { RefChip, refToken, resolveRef, worldWrittenBy } from '../src/canvas/reflinks'
import { linkifyRefs, RefMdBody } from '../src/canvas/refmd'
import { MailMessageBody } from '../src/canvas/mail'
import { MailMessage } from '../src/events/segments'
import { md } from '../src/canvas/shared'
import type { RefWorld } from '../src/canvas/reflinks'
import {
  feedHubPart, feedMention, feedMenuEntries, feedRefAnswer, hubchatFeedLink, matchFeedHashQuery, openFeedRef, resetHubFeeds, resolveFeedHub,
  openResolvedFeed, resolveFeedMention, setHubFeeds, validHubSlug,
} from '../src/canvas/feedrefs'
import { feedInitials } from '../src/canvas/feedmarks'
import { ORG_INBOX_CLOSED_TOOLTIP, registerOrgInboxOpener, setHubchatInstalled } from '../src/canvas/agentmentions'
import { isMenuItem } from '../src/canvas/contextmenu'
import type { MenuItem } from '../src/canvas/contextmenu'

// ⚠ `__SRC_DIR__`, NOT `import.meta.url`: run.mjs bundles each suite elsewhere (docketrefs.test.tsx says why)
declare const __SRC_DIR__: string
const FIXTURE = JSON.parse(readFileSync(path.join(__SRC_DIR__, '..', 'tests', 'feed-mention-fixture.json'), 'utf8')) as {
  _hubs: Record<string, string>
  _names: Record<string, { slug: string; former: string[] }>
  hub_slug: Record<string, boolean>
  parse: Record<string, Record<string, string> | null>
  prose: Record<string, [string, string][]>
  write: { hubs: string[]; hub: string; slug: string; unknown?: string[]; mention: string }[]
  resolve: { hubs: string[]; mention: string; via?: string; writer?: string[]; unknown?: string[]; feeds?: Record<string, string[]>; result: { hub?: string; error?: string } }[]
  hash_trigger: { text: string; caret?: number; open: boolean; query?: string }[]
}
const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'
const HUB_B = '5a5b5c5d-0000-4000-8000-000000000001'
const settle = () => inAct(async () => { await flush(8) })
const feedRow = (over: Record<string, unknown> = {}) => ({
  hub: 'h1', slug: 'shop-app', ref: '@feed:96f6f426/shop-app', name: 'Shop app', picture: null,
  subscribed: 2, wakeful: 1, agents: [{ name: 'a1', wake: true }, { name: 'a2', wake: false }],
  org_subscribed: true, newest_at: '2026-12-17T11:10:00Z', inspected_at: '2026-12-17T11:00:00Z', gone: false, ...over,
})

test('§1 the grammar: hub part 8 to 32 lowercase hex, a thread-style slug, the bare form, and nothing else', () => {
  assert.deepEqual({ ...parseRef('@feed:96f6f426/shop-app') }, { kind: 'feed', org: '', hub: '96f6f426', id: 'shop-app' })
  assert.deepEqual({ ...parseRef('@feed:shop-app') }, { kind: 'feed', org: '', id: 'shop-app' })
  assert.deepEqual({ ...parseRef('@feed:96f6f4260b1c/x1') }, { kind: 'feed', org: '', hub: '96f6f4260b1c', id: 'x1' })
  assert.deepEqual({ ...parseRef('@feed:96f6f4260b1c4d2e8f30123456789abc/x1') },
    { kind: 'feed', org: '', hub: '96f6f4260b1c4d2e8f30123456789abc', id: 'x1' })
  // a reader is lenient about the length (the writer emits 8, 12, ... 32)
  assert.equal(parseRef('@feed:96f6f4260/x1')?.hub, '96f6f4260')
  for (const bad of [
    '@feed:', '@feed:/shop-app', '@feed:star-hub.c4d1e2/shop-app', '@feed:96f6f4260b1c4d2e8f30123456789abcd/x',
    '@feed:96F6F426/shop-app', '@feed:96f6f426-0b1c-4d2e-8f30-123456789abc/shop-app', '@feed:star-hub_c4d1e/shop-app',
    '@feed:96f6f426/', '@feed:96f6f426/shop-app/x', '@feed:96f6f426/Shop', '@feed:96f6f426/shop--app',
    '@feed:96f6f426/-shop', '@feed:96f6f426/shop-', '@feed:96f6f426/shop_app', '@feed:96f6f426/shop.app',
    '@feed:96f6f426/' + 'a'.repeat(65), '@feed:Shop', '@feed:shop@x', '@feeds:96f6f426/shop-app',
  ]) assert.equal(parseRef(bad), null, `${JSON.stringify(bad)} must not parse`)
  assert.equal(parseRef('@feed:96f6f426/' + 'a'.repeat(64))?.id, 'a'.repeat(64))
})

test('§1 the grammar in prose: boundaries on both sides, glued tokens survive, the sentence dot ends it', () => {
  assert.deepEqual(findRefs('Tracked in @feed:96f6f426/shop-app.'), [['feed', '96f6f426/shop-app']])
  assert.deepEqual(findRefs('see @feed:release-notes, then'), [['feed', 'release-notes']])
  assert.deepEqual(findRefs('(@feed:96f6f426/a)'), [['feed', '96f6f426/a']])
  assert.deepEqual(findRefs('@feed:96f6f426/a@ticket:acme/x'), [['feed', '96f6f426/a'], ['item', 'acme/x']])
  assert.deepEqual(findRefs('@ticket:acme/x@feed:shop-app'), [['item', 'acme/x'], ['feed', 'shop-app']])
  assert.deepEqual(findRefs('@thread:acme/pat.3f9c2a/notes@feed:96f6f426/b'), [['thread', 'acme/pat.3f9c2a/notes'], ['feed', '96f6f426/b']])
  assert.deepEqual(findRefs('x@feed:96f6f426/a and issue#12 and @feed:96F6F426/a'), [])
  assert.deepEqual(findRefs('@feed:96f6f426/a/extra'), [])
  const hit = scanRefs('a @feed:96f6f426/shop-app b')[0]!
  assert.equal(hit.index, 2)
  assert.equal(hit.token, '@feed:96f6f426/shop-app')
})

test('§2 the writer: 8 hex characters, 4 more at a time while another of the org\'s hubs shares them', () => {
  const part = (id: string, others: string[]) => feedHubPart({ hub_id: id }, others.map(hub_id => ({ hub_id })))
  assert.equal(part(HUB_A, [HUB_A, HUB_B]), '96f6f426')
  assert.equal(part(HUB_A.toUpperCase(), []), '96f6f426')
  assert.equal(part(HUB_A, ['96f6f426-ffff-4000-8000-000000000000']), '96f6f4260b1c')
  assert.equal(part(HUB_A, ['96f6f426-0b1c-ffff-8000-000000000000']), '96f6f4260b1c4d2e')
  assert.equal(part(HUB_A, ['96f6f426-0b1c-4d2e-8f30-12345678ffff']), '96f6f4260b1c4d2e8f30123456789abc')
  assert.equal(part('not-a-hub-id', []), null, 'an id that is not 32 hex digits names no hub')
  assert.equal(feedMention({ hub_id: HUB_A }, 'shop-app', [{ hub_id: HUB_B }]), '@feed:96f6f426/shop-app')
  assert.equal(feedMention({ hub_id: '' }, 'shop-app', []), null)
  assert.equal(feedMention({ hub_id: HUB_A, hub_slug: 'Not A Name' }, 'shop-app', []), '@feed:96f6f426/shop-app', 'a name that is no short name is never written')
})

test('§3 the reader: a prefix of one hub\'s hyphen-free id; none or several is unavailable', () => {
  const hubs = [{ id: 'h1', hub_id: HUB_A }, { id: 'h2', hub_id: HUB_B }]
  assert.deepEqual(resolveFeedHub('96f6f426', hubs), { hub: hubs[0] })
  assert.deepEqual(resolveFeedHub('96f6f4260b1c4d2e', hubs), { hub: hubs[0] })
  assert.deepEqual(resolveFeedHub('deadbeef', hubs), { none: true })
  const twins = [{ id: 'h1', hub_id: HUB_A }, { id: 'h3', hub_id: '96f6f426-ffff-4000-8000-000000000000' }]
  assert.deepEqual(resolveFeedHub('96f6f426', twins), { ambiguous: ['h1', 'h3'] })
  assert.deepEqual(resolveFeedHub('96f6f4260b1c', twins), { hub: twins[0] })
  assert.deepEqual(resolveFeedHub('96f6f426', [{ id: 'h9', hub_id: null }]), { none: true }, 'a hub whose id is not read yet matches nothing')
  // one hub saved under two URLs is one hub: the first of its rows
  const dup = [{ id: 'h1', hub_id: HUB_A }, { id: 'h1b', hub_id: HUB_A.toUpperCase() }]
  assert.deepEqual(resolveFeedHub('96f6f426', dup), { hub: dup[0] })
})

test('§4 resolveRef: a feed is never "another org\'s"; it shows the display name or #slug and copies its full form', () => {
  const ref = parseRef('@feed:96f6f426/shop-app')!
  const named: RefWorld = { org: 'acme', feed: () => ({ outcome: 'ready', label: 'Shop app', title: '#shop-app · Studio · Open feed', full: '@feed:96f6f426/shop-app' }) }
  const r = resolveRef(ref, named)
  assert.equal(r.outcome, 'ready')
  assert.equal(r.label, 'Shop app')
  assert.equal(r.why, '#shop-app · Studio · Open feed')
  assert.equal(r.token, '@feed:96f6f426/shop-app')
  // unanswered: the slug, still a control (the destination judges)
  const bare = resolveRef(parseRef('@feed:release-notes')!, { org: 'acme' })
  assert.equal(bare.outcome, 'ready')
  assert.equal(bare.label, '#release-notes')
  assert.equal(bare.token, '@feed:release-notes', 'the bare form is kept as written')
  assert.equal(refToken(parseRef('@feed:96f6f426/shop-app')!), '@feed:96f6f426/shop-app')
  const gone = resolveRef(ref, { org: 'acme', feed: () => ({ outcome: 'absent', title: 'No feed #shop-app on Studio' }) })
  assert.equal(gone.outcome, 'absent')
  assert.equal(gone.why, 'No feed #shop-app on Studio')
  const here = resolveRef(ref, { org: 'acme', handles: new Set(['item']) })
  assert.equal(here.outcome, 'elsewhere')
})

test('§5 the chip: hexagon avatar with initials, the feed outline class, a click opens; a failed chip says why', async (t: TestContext) => {
  assert.equal(feedInitials('Shop app', 'shop-app'), 'SA')
  assert.equal(feedInitials(null, 'release-notes'), 'RN')
  assert.equal(feedInitials('', 'build'), 'B')
  const opened: string[] = []
  const world: RefWorld = { org: 'acme', feed: (ref) => ref.id === 'shop-app'
    ? { outcome: 'ready', label: 'Shop app', title: '#shop-app · Studio · Open feed', full: '@feed:96f6f426/shop-app' }
    : { outcome: 'absent', title: 'No feed #nope on Studio' } }
  const ok = resolveRef(parseRef('@feed:96f6f426/shop-app')!, world)
  const no = resolveRef(parseRef('@feed:96f6f426/nope')!, world)
  const view = await mountView(<div><RefChip r={ok} onOpen={(r) => opened.push(r.token)} /><RefChip r={no} onOpen={() => {}} /></div>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  const chip = view.el.querySelector<HTMLElement>('.ref-chip.ref-feed.ref-ready')!
  assert.ok(chip, 'a ready feed chip')
  assert.equal(chip.tagName, 'BUTTON')
  assert.ok(chip.classList.contains('feed-chip'), 'it wears the pointed-end outline class')
  const hex = chip.querySelector('.feed-hex')!
  assert.ok(hex, 'the hexagon avatar sits inside')
  assert.equal(hex.getAttribute('data-initials'), 'SA')
  assert.equal(chip.textContent, 'Shop app', 'the initials are drawn by CSS, so the text is the name alone')
  assert.equal(chip.getAttribute('title'), '#shop-app · Studio · Open feed')
  // its right-click menu is the feed's (K19: feedMenuEntries), keyed by the full mention
  assert.equal(chip.getAttribute('data-object-nav'), 'feed')
  assert.equal(chip.getAttribute('data-object-id'), '@feed:96f6f426/shop-app')
  await inAct(async () => { chip.click() })
  assert.deepEqual(opened, ['@feed:96f6f426/shop-app'])
  // K23 (lead 2026-12-17): the pointed outline drawn neutral, a grey dot where the hexagon was, `#slug`, the reason on
  // hover, and Orgtree's one-word verdict after it as every failed reference has; inert; copying gives it as written
  const bad = view.el.querySelector<HTMLElement>('.ref-chip.ref-feed.ref-absent')!
  assert.ok(bad, 'an unavailable feed chip')
  assert.notEqual(bad.tagName, 'BUTTON', 'a click opens nothing')
  assert.ok(bad.classList.contains('feed-chip') && bad.classList.contains('feed-chip-off'), 'the outline, neutral')
  assert.ok(bad.querySelector('.feed-dot'), 'a grey dot where the hexagon was')
  assert.equal(bad.querySelector('.feed-hex'), null)
  assert.equal(bad.querySelector('.feed-chip-name')?.textContent, '#nope')
  assert.equal(bad.querySelector('.ref-why')?.textContent, 'unavailable')
  // the hover leads with what was written (lead 2026-12-17, piece 1 review): Orgtree's rule that whoever fixes a
  // reference sees it, while the chip itself stays as Hubchat draws it
  assert.equal(bad.getAttribute('title'), '@feed:96f6f426/nope: No feed #nope on Studio')
  assert.equal(bad.getAttribute('data-copy-ref'), '@feed:96f6f426/nope', 'copying gives the mention as written')
})

test('§5 K23 in a Markdown body: the same neutral chip, verdict and hover', async (t: TestContext) => {
  const world: RefWorld = { org: 'acme', feed: () => ({ outcome: 'absent', title: 'No feed #nope on Studio' }) }
  const host = document.createElement('div')
  host.innerHTML = '<p>see @feed:96f6f426/nope now</p>'
  document.body.appendChild(host)
  t.after(() => host.remove())
  linkifyRefs(host, world)
  const bad = host.querySelector<HTMLElement>('.ref-chip.ref-feed.ref-absent')!
  assert.ok(bad && bad.classList.contains('feed-chip-off'), 'the neutral outline')
  assert.notEqual(bad.tagName, 'BUTTON')
  assert.ok(bad.querySelector('.feed-dot'))
  assert.equal(bad.querySelector('.feed-chip-name')?.textContent, '#nope')
  assert.equal(bad.querySelector('.ref-why')?.textContent, 'unavailable')
  assert.equal(bad.getAttribute('title'), '@feed:96f6f426/nope: No feed #nope on Studio')
  assert.equal(bad.getAttribute('data-copy-ref'), '@feed:96f6f426/nope')
})

test('§5 K23: a gone feed keeps the last name known for it', async (t: TestContext) => {
  const world: RefWorld = { org: 'acme', feed: () => ({ outcome: 'absent', label: 'Old board', title: '#old was removed from Studio' }) }
  const r = resolveRef(parseRef('@feed:96f6f426/old')!, world)
  const view = await mountView(<RefChip r={r} onOpen={() => {}} />, (el) => el)
  t.after(() => view.unmount())
  const chip = view.el.querySelector<HTMLElement>('.ref-chip.ref-feed.ref-absent')!
  assert.equal(chip.querySelector('.feed-chip-name')?.textContent, 'Old board')
  assert.equal(chip.getAttribute('title'), '@feed:96f6f426/old: #old was removed from Studio')
})

test('§6 the store: the org\'s feeds and hubs decide; the bare form finds the one hub with that slug', (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  setHubFeeds('acme', {
    feeds: [feedRow(), feedRow({ hub: 'h2', slug: 'notes', ref: '@feed:5a5b5c5d/notes', name: null })],
    hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }, { id: 'h2', hub_id: HUB_B, name: 'Lab', features: ['feeds'] }],
  })
  const a = feedRefAnswer('acme', parseRef('@feed:96f6f426/shop-app')!)
  assert.equal(a.outcome, 'ready')
  assert.equal(a.label, 'Shop app')
  assert.equal(a.full, '@feed:96f6f426/shop-app')
  assert.equal(a.hubId, HUB_A)
  assert.match(a.title ?? '', /#shop-app/)
  assert.match(a.title ?? '', /Studio/)
  const n = feedRefAnswer('acme', parseRef('@feed:notes')!)
  assert.equal(n.outcome, 'ready')
  assert.equal(n.label, '#notes', 'no display name: #slug')
  assert.equal(n.full, '@feed:5a5b5c5d/notes', 'Copy reference gives the full form')
  const none = feedRefAnswer('acme', parseRef('@feed:deadbeef/shop-app')!)
  assert.equal(none.outcome, 'absent')
  assert.match(none.title ?? '', /not on a hub this org is connected to/)
  // a bare slug no hub of the list has, and a feed the org does not use: the engine's lookup decides (section 10;
  // lead 2026-12-17), so both wait for it; an engine that can't answer leaves them as before (section 10)
  const notFeedHub = feedRefAnswer('acme', parseRef('@feed:zzz-unknown')!)
  assert.equal(notFeedHub.outcome, 'pending', 'a bare slug no hub of the list has')
  const other = feedRefAnswer('acme', parseRef('@feed:96f6f426/other')!)
  assert.equal(other.outcome, 'pending')
  assert.equal(other.label, '#other')
  setHubFeeds('acme', { feeds: [], hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: [] }] })
  const old = feedRefAnswer('acme', parseRef('@feed:96f6f426/shop-app')!)
  assert.equal(old.outcome, 'absent')
  assert.match(old.title ?? '', /does not support feeds/)
  assert.equal(feedRefAnswer('other', parseRef('@feed:96f6f426/shop-app')!).outcome, 'pending', 'nothing known for that org yet')
})

test('§7 the click: Hubchat gets the full hub id; without Hubchat the org mailbox opens at the feed', (t: TestContext) => {
  resetHubFeeds()
  const oldOpen = window.open
  const urls: string[] = []
  window.open = ((u: string) => { urls.push(u); return null }) as typeof window.open
  const tabs: string[] = []
  const off = registerOrgInboxOpener({ closed: false, open: () => {}, openFeed: (hub: string, slug: string) => { tabs.push(`${hub}/${slug}`) } })
  t.after(() => { window.open = oldOpen; off(); setHubchatInstalled(false); resetHubFeeds() })
  setHubFeeds('acme', { feeds: [feedRow()], hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }] })
  assert.equal(hubchatFeedLink(HUB_A, 'shop-app'), `hubchat://feed?hub=${HUB_A}&feed=shop-app`)
  const ref = parseRef('@feed:96f6f426/shop-app')!
  setHubchatInstalled(true)
  assert.equal(openFeedRef('acme', ref), true)
  assert.deepEqual(urls, [`hubchat://feed?hub=${HUB_A}&feed=shop-app`])
  setHubchatInstalled(false)
  assert.equal(openFeedRef('acme', ref), true)
  assert.deepEqual(tabs, ['h1/shop-app'])
  assert.equal(openFeedRef('acme', parseRef('@feed:deadbeef/x')!), false, 'an unavailable feed opens nothing')
})

test('§8 the shared fixture: grammar, writer, reader and the # trigger agree with every other app', () => {
  // a row names a hub by its fixture letter, or gives the hub id itself (the capitals row)
  const H = (k: string): string => (FIXTURE._hubs as Record<string, string>)[k] ?? k
  const named = (k: string) => ({ hub_id: H(k), hub_slug: FIXTURE._names[k]?.slug, hub_former_slugs: FIXTURE._names[k]?.former })
  // a hub of the row's `unknown` is known by its id alone
  const shown = (r: { unknown?: string[] }) => (k: string) => r.unknown?.includes(k) ? { hub_id: H(k), hub_names_unknown: true } : named(k)
  for (const [slug, ok] of Object.entries(FIXTURE.hub_slug)) assert.equal(validHubSlug(slug), ok, `hub_slug ${JSON.stringify(slug)}`)
  let parsed = 0
  for (const [token, want] of Object.entries(FIXTURE.parse)) {
    const got = parseRef(token)
    if (want === null) { assert.equal(got, null, `${JSON.stringify(token)} must not parse`); continue }
    // a feed names no org: Orgtree's TypedRef carries org '' for it, which the shared shape leaves out
    const { org, ...rest } = { ...got! }
    if (rest.kind === 'feed') assert.equal(org, '', `${token}: a feed's org is ''`)
    assert.deepEqual(rest.kind === 'feed' ? rest : { org, ...rest }, want, `${JSON.stringify(token)} parsed differently`)
    parsed++
  }
  assert.ok(parsed >= 10 && Object.values(FIXTURE.parse).filter(v => v === null).length >= 10, 'both halves are really there')
  for (const [text, want] of Object.entries(FIXTURE.prose)) assert.deepEqual(findRefs(text), want, `prose ${JSON.stringify(text)}`)
  for (const w of FIXTURE.write) {
    assert.equal(feedMention(named(w.hub), w.slug, w.hubs.map(shown(w))), w.mention, `write ${JSON.stringify(w)}`)
  }
  for (const r of FIXTURE.resolve) {
    // the reader's hubs as rows named by their fixture letter
    const hubs = r.hubs.map(k => ({ id: k, ...shown(r)(k) }))
    const feeds = r.feeds && new Map(Object.entries(r.feeds).map(([k, slugs]) => [k, slugs]))
    const got = resolveFeedMention(parseRef(r.mention)!, hubs, { via: r.via, feeds, writer: r.writer })
    const norm = (v: unknown) => (v && typeof v === 'object' && 'hub' in v) ? { hub: (v as { hub: { id: string } }).hub.id } : v
    assert.deepEqual(norm(got), r.result, `resolve ${JSON.stringify(r)}`)
  }
  for (const h of FIXTURE.hash_trigger) {
    const got = matchFeedHashQuery(h.text, h.caret ?? h.text.length)
    if (!h.open) { assert.equal(got, null, `# must not open in ${JSON.stringify(h.text)}`); continue }
    assert.ok(got, `# opens in ${JSON.stringify(h.text)}`)
    assert.equal(got.query, h.query, `the query in ${JSON.stringify(h.text)}`)
  }
})

test('§9 K19: the chip\'s menu offers Hubchat and the org mailbox; each says why it can\'t', (t: TestContext) => {
  resetHubFeeds()
  const oldOpen = window.open
  const urls: string[] = []
  window.open = ((u: string) => { urls.push(u); return null }) as typeof window.open
  const tabs: string[] = []
  let off = registerOrgInboxOpener({ closed: false, open: () => {}, openFeed: (hub: string, slug: string) => { tabs.push(`${hub}/${slug}`) } })
  t.after(() => { window.open = oldOpen; off(); setHubchatInstalled(false); resetHubFeeds() })
  setHubFeeds('acme', { feeds: [feedRow()], hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }] })
  const items = (token: string) => feedMenuEntries('acme', token).filter(isMenuItem) as MenuItem[]
  const pick = (token: string, label: string) => items(token).find(i => i.label === label)!
  const shop = '@feed:96f6f426/shop-app'
  setHubchatInstalled(false)
  assert.deepEqual(items(shop).map(i => i.label), ['Open in Hubchat', 'Open in the org mailbox'])
  assert.equal(pick(shop, 'Open in Hubchat').disabled, true)
  assert.equal(pick(shop, 'Open in Hubchat').title, 'Hubchat is not installed on this computer')
  pick(shop, 'Open in the org mailbox').onSelect()
  assert.deepEqual(tabs, ['h1/shop-app'])
  setHubchatInstalled(true)
  assert.ok(!pick(shop, 'Open in Hubchat').disabled)
  pick(shop, 'Open in Hubchat').onSelect()
  assert.deepEqual(urls, [`hubchat://feed?hub=${HUB_A}&feed=shop-app`])
  pick(shop, 'Open in the org mailbox').onSelect()
  assert.deepEqual(tabs, ['h1/shop-app', 'h1/shop-app'], 'the mailbox entry opens the mailbox even with Hubchat installed')
  off()
  off = registerOrgInboxOpener({ closed: true, open: () => {}, openFeed: () => { tabs.push('closed') } })
  assert.equal(pick(shop, 'Open in the org mailbox').disabled, true)
  assert.equal(pick(shop, 'Open in the org mailbox').title, ORG_INBOX_CLOSED_TOOLTIP)
  const gone = items('@feed:deadbeef/x')
  assert.ok(gone.every(i => i.disabled), 'an unavailable feed opens nowhere')
  assert.match(gone[0]!.title ?? '', /#x/)
})

/** a fetch stub for the engine's feed lookup and picture routes; `lookup: null` answers 404 (an older engine) */
function feedRoutes(t: TestContext, opts: { lookup?: Record<string, Record<string, unknown>> | null; picture?: Record<string, unknown> | null }) {
  const asked: URL[] = []
  const old = globalThis.fetch
  globalThis.fetch = (async (raw: RequestInfo | URL) => {
    const url = new URL(String(raw), 'http://local')
    asked.push(url)
    const json = (b: unknown, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } })
    if (url.pathname === '/api/orgs/acme/org_inbox/feeds/lookup') {
      if (opts.lookup === null) return json({ detail: 'not found' }, 404)
      return json({ items: url.searchParams.getAll('ref').map(r => ({ ref: r, ...(opts.lookup?.[r] ?? { outcome: 'unavailable', reason: 'no such feed' }) })) })
    }
    if (url.pathname === '/api/orgs/acme/org_inbox/feeds/picture') return json({ picture: opts.picture ?? null })
    return json({})
  }) as typeof fetch
  t.after(() => { globalThis.fetch = old })
  return asked
}

test('§10 a mention the org\'s list does not answer is looked up, batched: name and picture, or why it can\'t open', async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  const asked = feedRoutes(t, { lookup: {
    '@feed:96f6f426/other': { outcome: 'ready', hub: 'h1', hub_id: HUB_A, slug: 'other', name: 'Other board', picture: null },
    '@feed:96f6f426/nope': { outcome: 'absent', slug: 'nope', reason: 'No feed #nope on Studio' },
  } })
  setHubFeeds('acme', { feeds: [feedRow()], hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }] })
  const answer = (token: string) => feedRefAnswer('acme', parseRef(token)!)
  assert.equal(answer('@feed:96f6f426/shop-app').outcome, 'ready', 'the org\'s own feed answers at once')
  assert.equal(answer('@feed:96f6f426/other').outcome, 'pending', 'another feed waits for the engine')
  assert.equal(answer('@feed:96f6f426/nope').outcome, 'pending')
  await settle()
  const lookups = asked.filter(u => u.pathname.endsWith('/feeds/lookup'))
  assert.equal(lookups.length, 1, 'one request for the mentions drawn together')
  assert.deepEqual(lookups[0]!.searchParams.getAll('ref').sort(), ['@feed:96f6f426/nope', '@feed:96f6f426/other'], 'never the org\'s own')
  const other = answer('@feed:96f6f426/other')
  assert.equal(other.outcome, 'ready')
  assert.equal(other.label, 'Other board')
  const nope = answer('@feed:96f6f426/nope')
  assert.equal(nope.outcome, 'absent')
  assert.equal(nope.title, 'No feed #nope on Studio')
  answer('@feed:96f6f426/other')
  await settle()
  assert.equal(asked.filter(u => u.pathname.endsWith('/feeds/lookup')).length, 1, 'an answer is kept: not asked again at once')
})

test('§10 an engine without the lookup route: the mention stays openable as #slug', async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  feedRoutes(t, { lookup: null })
  setHubFeeds('acme', { feeds: [feedRow()], hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }] })
  feedRefAnswer('acme', parseRef('@feed:96f6f426/other')!)
  await settle()
  const a = feedRefAnswer('acme', parseRef('@feed:96f6f426/other')!)
  assert.equal(a.outcome, 'ready')
  assert.equal(a.label, '#other')
})

test('§11 the chip carries the feed\'s picture, fetched once and checked against its sha256', async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  const asked = feedRoutes(t, { picture: { revision: 'r2', sha256: 'abc123', width: 64, height: 64, bytes: 90, data: 'iVBORw0KGgo=' } })
  setHubFeeds('acme', { feeds: [feedRow({ picture: { revision: 'r2', sha256: 'abc123' } }), feedRow({ slug: 'bad', ref: '@feed:96f6f426/bad', picture: { revision: 'r1', sha256: 'zzz' } })],
    hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }] })
  const ref = parseRef('@feed:96f6f426/shop-app')!
  assert.equal(feedRefAnswer('acme', ref).picture ?? null, null, 'initials until it has loaded')
  feedRefAnswer('acme', parseRef('@feed:96f6f426/bad')!)
  await settle()
  const pics = asked.filter(u => u.pathname.endsWith('/feeds/picture'))
  assert.ok(pics.some(u => u.searchParams.get('hub') === 'h1' && u.searchParams.get('feed') === 'shop-app'))
  assert.equal(feedRefAnswer('acme', ref).picture, 'data:image/png;base64,iVBORw0KGgo=')
  assert.equal(feedRefAnswer('acme', parseRef('@feed:96f6f426/bad')!).picture ?? null, null, 'a picture whose sha256 differs is not shown')
  const r = resolveRef(ref, { org: 'acme', feed: (x) => feedRefAnswer('acme', x) })
  const view = await mountView(<RefChip r={r} onOpen={() => {}} />, (el) => el)
  t.after(() => view.unmount())
  assert.equal(view.el.querySelector('.feed-chip .feed-hex img')?.getAttribute('src'), 'data:image/png;base64,iVBORw0KGgo=')
  const before = asked.filter(u => u.pathname.endsWith('/feeds/picture')).length
  feedRefAnswer('acme', ref)
  await settle()
  assert.equal(asked.filter(u => u.pathname.endsWith('/feeds/picture')).length, before, 'fetched once per revision')
})

test('§12 a Markdown body redraws its feed chips when the store learns the feed (its name, a lookup, a picture)', async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  const world: RefWorld = { org: 'acme', feed: (x) => feedRefAnswer('acme', x) }
  const view = await mountView(<RefMdBody html={md('see @feed:96f6f426/shop-app now')} world={world} onOpen={() => {}} />, (el) => el)
  t.after(() => view.unmount())
  await settle()
  assert.equal(view.el.querySelector('.ref-chip.ref-feed.ref-ready'), null, 'nothing known yet: not ready')
  // the org's feeds arrive (the pushed record, a lookup answer or a picture all reach the store the same way)
  await inAct(async () => {
    setHubFeeds('acme', { feeds: [feedRow()], hubs: [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }] })
  })
  await settle()
  const chip = view.el.querySelector<HTMLElement>('.ref-chip.ref-feed.ref-ready')
  assert.ok(chip, 'the chip is ready without anything else redrawing the body')
  assert.equal(chip!.querySelector('.feed-chip-name')?.textContent, 'Shop app')
})

// The lead 2026-12-19 m0afdc84c7abd (ticket feed-mention-chips-show-initials-instead-of-the-f): a chip drawn in a body
// follows a rename the pushed record brings (the engine rewrites the feed's name when the hub reports it). Behaviour
// that was already there; this pins it.
test('§12b a drawn feed chip takes the new name when the pushed record renames the feed', async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  const hubs = [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['feeds'] }]
  await inAct(async () => { setHubFeeds('acme', { feeds: [feedRow({ name: 'Orgtree test' })], hubs }) })
  const world: RefWorld = { org: 'acme', feed: (x) => feedRefAnswer('acme', x) }
  const view = await mountView(<RefMdBody html={md('see @feed:96f6f426/shop-app now')} world={world} onOpen={() => {}} />, (el) => el)
  t.after(() => view.unmount())
  await settle()
  assert.equal(view.el.querySelector('.ref-chip.ref-feed .feed-chip-name')?.textContent, 'Orgtree test')
  await inAct(async () => { setHubFeeds('acme', { feeds: [feedRow({ name: 'Orgtree lab' })], hubs }) })
  await settle()
  assert.equal(view.el.querySelector('.ref-chip.ref-feed .feed-chip-name')?.textContent, 'Orgtree lab', 'the chip shows the current name')
})

// Hub short names (K18 as replaced 2026-12-29): the hub's announced short name stands in a mention, and a short name in
// somebody else's text opens a feed only when its writer is on that hub too.
const STAR = { id: 'h1', hub_id: HUB_A, name: 'Star hub', address: 'http://star.example:7370', features: ['feeds'], hub_slug: 'star-hub', hub_former_slugs: ['old-star'] }
const STAR2 = { id: 'h2', hub_id: HUB_B, name: 'Star hub', address: 'http://other.example:7370', features: ['feeds'], hub_slug: 'star-hub' }
const at = (...slugs: string[]) => ({ roster: slugs.map(slug => ({ slug })) })

test('§13 a mention shows the hub\'s short name; the hover adds it with the address; earlier forms still open', (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  // the engine's `ref` for the org's own feed, and none: the window writes the same form
  setHubFeeds('acme', { feeds: [feedRow({ ref: '@feed:star-hub/shop-app' })], hubs: [STAR] })
  for (const token of ['@feed:star-hub/shop-app', '@feed:old-star/shop-app', '@feed:96f6f426/shop-app', '@feed:any-name_96f6f4/shop-app']) {
    const a = feedRefAnswer('acme', parseRef(token)!)
    assert.equal(a.outcome, 'ready', token)
    assert.equal(a.full, '@feed:star-hub/shop-app', token)
    assert.equal(a.title, '#shop-app · Star hub · Open feed\nstar-hub · http://star.example:7370', token)
  }
  assert.match(feedRefAnswer('acme', parseRef('@feed:moon-hub/shop-app')!).title ?? '', /not on a hub this org is connected to/)
  setHubFeeds('acme', { feeds: [feedRow({ ref: '@feed:star-hub_96f6f4/shop-app' })], hubs: [STAR, STAR2] })
  const two = feedRefAnswer('acme', parseRef('@feed:star-hub/shop-app')!)
  assert.equal(two.outcome, 'absent')
  assert.match(two.title ?? '', /matches more than one of this org's hubs/)
  assert.equal(feedRefAnswer('acme', parseRef('@feed:96f6f426/shop-app')!).full, '@feed:star-hub_96f6f4/shop-app')
  // a hub turned off here keeps its name: the mention still means it, and says that it is off (K18)
  setHubFeeds('acme', { feeds: [feedRow({ ref: '@feed:star-hub/shop-app' })], hubs: [{ ...STAR, enabled: false }] })
  assert.match(feedRefAnswer('acme', parseRef('@feed:star-hub/shop-app')!).title ?? '', /Star hub \(turned off\)/)
  setHubFeeds('acme', { feeds: [], hubs: [{ ...STAR, enabled: false }, STAR2] })
  assert.match(feedRefAnswer('acme', parseRef('@feed:star-hub/shop-app')!).title ?? '', /matches more than one/)
})

test('§13 a hub that never answered may have any name: digits when writing, nothing opens when reading', (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  const silent = { id: 'h3', address: 'http://new.example:7370', hub_names_unknown: true }
  const feeds = [feedRow({ ref: '' })]
  setHubFeeds('acme', { feeds, hubs: [STAR, silent] })
  const read = (token = '@feed:star-hub/shop-app') => feedRefAnswer('acme', parseRef(token)!)
  assert.equal(read().outcome, 'absent')
  assert.equal(read().title, "#shop-app: one of this org's hubs can't be asked for its name now, and it may be the one that is meant\nNo answer yet from http://new.example:7370")
  assert.equal(read('@feed:96f6f426/shop-app').full, '@feed:star-hub_96f6f4/shop-app')
  // the same hub under a second URL that has not answered is known by the first
  setHubFeeds('acme', { feeds, hubs: [STAR, { ...silent, hub_id: HUB_A.toUpperCase() }] })
  assert.equal(read().full, '@feed:star-hub/shop-app')
  // it answered, and announces none: an older hub
  setHubFeeds('acme', { feeds, hubs: [STAR, { ...silent, hub_id: HUB_B, hub_names_unknown: undefined }] })
  assert.equal(read().full, '@feed:star-hub/shop-app')
})

test('§14 somebody else\'s short mention opens only a hub its writer is on, and opens exactly that one', async (t: TestContext) => {
  resetHubFeeds()
  const tabs: string[] = []
  const off = registerOrgInboxOpener({ closed: false, open: () => {}, openFeed: (hub: string, slug: string) => { tabs.push(`${hub}/${slug}`) } })
  t.after(() => { off(); resetHubFeeds() })
  const feeds = [feedRow({ ref: '@feed:star-hub_96f6f4/shop-app' }), feedRow({ hub: 'h2', name: 'Other shop', ref: '@feed:star-hub_5a5b5c/shop-app' })]
  setHubFeeds('acme', { feeds, hubs: [{ ...STAR, ...at('ana.111111') }, { ...STAR2, ...at('bob.222222') }] })
  const world: RefWorld = { org: 'acme', feed: (r, text) => feedRefAnswer('acme', r, text) }
  const ref = parseRef('@feed:star-hub/shop-app')!
  const by = (from: string, via?: string) => resolveRef(ref, worldWrittenBy(world, { from, via })!)
  assert.equal(resolveRef(ref, world).outcome, 'absent', 'the org\'s own text: two hubs, nothing is guessed')
  const bob = by('@net:bob.222222')
  assert.equal(bob.label, 'Other shop')
  assert.equal(openResolvedFeed('acme', bob), true)
  assert.deepEqual(tabs, ['h2/shop-app'], 'the click opens the hub the chip shows, not the text read again')
  const eve = by('@net:eve.333333')
  assert.equal(eve.outcome, 'absent')
  assert.equal(eve.why, "#shop-app: this org is on a hub with this name, but the writer isn't, so this may be a different one")
  assert.equal(openResolvedFeed('acme', eve), false)
  assert.equal(by('@net:eve.333333', 'h1').label, 'Shop app', 'the hub that carried the text counts')
  assert.equal(resolveRef(parseRef('@feed:96f6f426/shop-app')!, worldWrittenBy(world, { from: '@net:eve.333333' })!).label, 'Shop app', 'with id digits the writer doesn\'t matter')
  // an agent, the user or a project writes the org's own text
  for (const own of ['@user', 'scout', '@system']) assert.equal(worldWrittenBy(world, { from: own }), world)
  // the writer joins the hub: the drawn chip is decided again
  const view = await mountView(<RefMdBody html={md('see @feed:star-hub/shop-app now')} world={worldWrittenBy(world, { from: '@net:eve.333333' })} onOpen={() => {}} />, (el) => el)
  t.after(() => view.unmount())
  await settle()
  assert.ok(view.el.querySelector('.ref-chip.ref-feed.ref-absent'))
  await inAct(async () => { setHubFeeds('acme', { feeds, hubs: [{ ...STAR, ...at('ana.111111', 'eve.333333') }, { ...STAR2, ...at('bob.222222') }] }) })
  await settle()
  assert.equal(view.el.querySelector('.ref-chip.ref-feed.ref-ready .feed-chip-name')?.textContent, 'Shop app')
})

test('§14 an organization on this PC is on the hubs whose people include it', (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  setHubFeeds('acme', { feeds: [feedRow({ ref: '@feed:star-hub/shop-app' })], hubs: [{ ...STAR, roster: [{ slug: 'beta.444444', local_org: 'beta' }] }] })
  const world: RefWorld = { org: 'acme', feed: (r, text) => feedRefAnswer('acme', r, text) }
  const from = (org: string) => resolveRef(parseRef('@feed:star-hub/shop-app')!, worldWrittenBy(world, { from: `@org:${org}` })!).outcome
  assert.equal(from('beta'), 'ready')
  assert.equal(from('gamma'), 'absent')
})

test('§14 the lookup gets the full form of the hub that was found, never the text as written', async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  const asked = feedRoutes(t, { lookup: { '@feed:star-hub_5a5b5c/other': { outcome: 'ready', hub: 'h2', hub_id: HUB_B, slug: 'other', name: 'Other board', picture: null } } })
  setHubFeeds('acme', { feeds: [], hubs: [{ ...STAR, ...at() }, { ...STAR2, ...at('bob.222222') }] })
  const read = () => feedRefAnswer('acme', parseRef('@feed:star-hub/other')!, { from: '@net:bob.222222' })
  assert.equal(read().outcome, 'pending')
  await settle()
  assert.deepEqual(asked.filter(u => u.pathname.endsWith('/feeds/lookup')).flatMap(u => u.searchParams.getAll('ref')), ['@feed:star-hub_5a5b5c/other'])
  assert.equal(read().label, 'Other board')
})

test("§15 a mail body is read as its writer\'s text: outside mail is checked, the org\'s own sent mail is not", async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  setHubFeeds('acme', { feeds: [feedRow({ ref: '@feed:star-hub/shop-app' })], hubs: [{ ...STAR, ...at('ana.111111') }] })
  const world: RefWorld = { org: 'acme', feed: (r, text) => feedRefAnswer('acme', r, text) }
  const row = (over: Record<string, unknown>) => ({ id: 'm1', at: '2026-12-29T12:00:00Z', kind: 'message', body: 'see @feed:star-hub/shop-app', from: '@net:eve.333333', ...over })
  const outcome = async (over: Record<string, unknown>) => {
    const view = await mountView(<MailMessageBody m={row(over) as never} org="acme" refs={{ world, onOpen: () => {} }} sender={(id) => id} />, (el) => el)
    await settle()
    const out = view.el.querySelector('.ref-chip.ref-feed')?.className.match(/ref-(ready|absent)/)?.[1]
    await view.unmount()
    return out
  }
  assert.equal(await outcome({}), 'absent')
  assert.equal(await outcome({ from: '@net:ana.111111' }), 'ready')
  assert.equal(await outcome({ net_hub: 'h1' }), 'ready', 'the hub that carried it')
  assert.equal(await outcome({ from: 'scout' }), 'ready')
  assert.equal(await outcome({ kind: 'reply', _ours: true }), 'ready', 'a sent row names the peer, but the org wrote it')
})

test("§15 a forwarded message is its first writer's text, whoever forwarded it and whatever hub carried it", async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  setHubFeeds('acme', { feeds: [feedRow({ ref: '@feed:star-hub/shop-app' })], hubs: [{ ...STAR, ...at('ana.111111') }] })
  const world: RefWorld = { org: 'acme', feed: (r, text) => feedRefAnswer('acme', r, text) }
  const outcome = async (by: string, writer: string) => {
    const forward = { note: '', items: [{ id: 'm0', from: writer, text: 'see @feed:star-hub/shop-app', at: '2026-12-29T11:00:00Z' }] }
    const view = await mountView(<MailMessageBody m={{ id: 'm1', at: '2026-12-29T12:00:00Z', kind: 'message', body: 'x', from: by, net_hub: by.startsWith('@') ? 'h1' : undefined, forward } as never} org="acme" refs={{ world, onOpen: () => {} }} sender={(id) => id} />, (el) => el)
    await settle()
    const out = view.el.querySelector('.mail-forward-text .ref-chip.ref-feed')?.className.match(/ref-(ready|absent)/)?.[1]
    await view.unmount()
    return out
  }
  assert.equal(await outcome('@net:ana.111111', '@net:eve.333333'), 'absent')
  assert.equal(await outcome('@net:eve.333333', '@net:ana.111111'), 'ready')
  assert.equal(await outcome('@net:ana.111111', 'someone'), 'absent', 'a writer without an address is not known')
  assert.equal(await outcome('user', '@net:eve.333333'), 'absent')
  assert.equal(await outcome('user', 'scout'), 'ready', "the org's own message")
})

test("§15 a delivered post is read as its author\'s text, carried by that feed\'s hub; the org\'s own post as its own", async (t: TestContext) => {
  resetHubFeeds()
  t.after(() => resetHubFeeds())
  const feeds = [feedRow({ ref: '@feed:star-hub_96f6f4/shop-app' }), feedRow({ hub: 'h2', name: 'Other shop', ref: '@feed:star-hub_5a5b5c/shop-app' }),
    feedRow({ hub: 'h2', slug: 'news', name: 'News', ref: '@feed:star-hub_5a5b5c/news' })]
  setHubFeeds('acme', { feeds, hubs: [{ ...STAR, ...at() }, { ...STAR2, ...at() }] })
  const world: RefWorld = { org: 'acme', feed: (r, text) => feedRefAnswer('acme', r, text) }
  const feed = '@feed:star-hub_5a5b5c/news'
  const body = `Feed #news "News" (${feed}) · 2 new posts

— id p1 · eve.333333 · 2026-12-29T12:00:00Z
see @feed:star-hub/shop-app

— id p2 · acme.123abc · by scout (your org) · 2026-12-29T12:01:00Z
and @feed:star-hub/shop-app

Older posts: orgtree_feed action=read feed=${feed} cursor=c1`
  const view = await mountView(<MailMessage row={{ id: 'm1', from: feed, kind: 'feed', body, at: '2026-12-29T12:02:00Z' }} profile="operator" slug="acme" nid="scout" world={world} onOpen={() => {}} />, (el) => el)
  t.after(() => view.unmount())
  await settle()
  const posts = [...view.el.querySelectorAll('.feed-digest-post')]
  assert.equal(posts.length, 2)
  assert.equal(posts[0]!.querySelector('.ref-feed.ref-ready .feed-chip-name')?.textContent, 'Other shop', 'the hub that carried the post')
  assert.ok(posts[1]!.querySelector('.ref-feed.ref-absent'), 'the org\'s own text: two hubs have the name')
  assert.equal(view.el.querySelector('.feed-digest-head .feed-chip-name')?.textContent, 'News')
})
