// tests/feedchips.visual.tsx — what feedchips.capture.cjs draws (Mail hub feeds, Orgtree 4.14.0; feeds design 6.1
// and 6.4, K23, K32): feed mention chips in running text and in a Markdown body (ready with initials, ready with the
// feed's picture, the hand-typed bare form, unavailable, removed), and the real canvas with the org mailbox tile
// holding thread chips and feed chips in one row, then past 8 feeds the fold. No engine: every read is answered here
// from synthetic data; the picture is a PNG this page paints itself.
import '../src/styles.css'
import '../src/shell.css'
import { createRoot } from 'react-dom/client'
import { OrgCanvas } from '../src/canvas/OrgCanvas'
import { CurrentOrg } from '../src/popout'
import { RefMdBody } from '../src/canvas/refmd'
import { md, setChartLayout, setStartView, setStartZoomOn } from '../src/canvas/shared'
import { feedRefAnswer, setHubFeeds } from '../src/canvas/feedrefs'
import type { RefWorld } from '../src/canvas/reflinks'
import type { HubFeed, HubThread, TreeNode, TreePayload } from '../src/types'

setChartLayout('row'); setStartView('org'); setStartZoomOn(false)
const ORG = 'feeds-fixture'
const HUB_A = '96f6f426-0b1c-4d2e-8f30-123456789abc'

// the feed's picture: a 64 px PNG painted here, served by the stubbed picture route
const pictureB64 = (() => {
  const c = document.createElement('canvas'); c.width = 64; c.height = 64
  const g = c.getContext('2d')!
  const grad = g.createLinearGradient(0, 0, 64, 64); grad.addColorStop(0, '#2f7dd1'); grad.addColorStop(1, '#7c4dcc')
  g.fillStyle = grad; g.fillRect(0, 0, 64, 64)
  g.fillStyle = '#ffffff'; g.beginPath(); g.arc(32, 32, 14, 0, Math.PI * 2); g.fill()
  return c.toDataURL('image/png').slice('data:image/png;base64,'.length)
})()
const asked: string[] = []
window.WebSocket = class { close() {} } as unknown as typeof WebSocket
window.fetch = async (input: RequestInfo | URL) => {
  const url = new URL(String(input instanceof Request ? input.url : input), 'http://fixture.invalid')
  asked.push(url.pathname + url.search)
  const json = (v: unknown) => new Response(JSON.stringify(v), { headers: { 'Content-Type': 'application/json' } })
  if (url.pathname.endsWith('/feeds/picture')) {
    return json({ picture: url.searchParams.get('feed') === 'release-notes'
      ? { revision: 'r2', sha256: 'fixture-sha', width: 64, height: 64, bytes: pictureB64.length * 3 / 4, data: pictureB64 }
      : null })
  }
  if (url.pathname.endsWith('/feeds/lookup')) {
    return json({ items: url.searchParams.getAll('ref').map(ref => ({ ref, outcome: 'absent', slug: ref.split('/').pop()!.replace('@feed:', ''),
      hub: 'h1', hub_id: HUB_A, reason: `No feed #${ref.split('/').pop()!.replace('@feed:', '')} on Studio` })) })
  }
  return json({ entries: [], messages: [], live: [], pending_mail: [], busy: false, windowed: true, has_older: false,
    transfers: [], pending: [], delivered: [], sent: [], items: [], archived: [], backlogged: [],
    counts: { attention: 0, active: 0 }, providers: [], threads: [], feeds: [] })
}

const feed = (slug: string, name: string | null, agents: { name: string; wake: boolean }[], over: Partial<HubFeed> = {}): HubFeed => ({
  hub: 'h1', hub_id: HUB_A, slug, ref: `@feed:96f6f426/${slug}`, name, picture: null,
  subscribed: agents.length, wakeful: agents.filter(a => a.wake).length, agents, org_subscribed: agents.length > 0,
  newest_at: '2026-12-17T11:00:00Z', inspected_at: null, first_used_at: '2026-12-10T09:00:00Z', gone: false, ...over,
} as unknown as HubFeed)
const HUBS = [{ id: 'h1', hub_id: HUB_A, name: 'Studio', features: ['threads', 'feeds'] }]
const MENTION_FEEDS: HubFeed[] = [
  feed('shop-app', 'Shop app', [{ name: 'scout', wake: true }]),
  feed('release-notes', 'Release notes', [{ name: 'quill', wake: false }], { picture: { revision: 'r2', sha256: 'fixture-sha' } } as Partial<HubFeed>),
  feed('old-board', 'Old board', [], { gone: true }),
]
const world: RefWorld = { org: ORG, feed: (r) => feedRefAnswer(ORG, r) }

const RUNNING = 'Posted the build to @feed:96f6f426/shop-app and the notes to @feed:96f6f426/release-notes; the bare form ' +
  '@feed:shop-app works too. @feed:96f6f426/nope is not on Studio, and @feed:96f6f426/old-board was removed.'
const MARKDOWN = [
  '### Where the feeds are',
  '',
  '- **Shop app:** @feed:96f6f426/shop-app',
  '- *Release notes:* @feed:96f6f426/release-notes',
  '- Gone: @feed:96f6f426/old-board, never there: @feed:96f6f426/nope',
  '',
  '> Quoted: @feed:96f6f426/shop-app',
  '',
  '`@feed:96f6f426/shop-app` stays code.',
].join('\n')

function Mentions() {
  return <CurrentOrg.Provider value={ORG}>
    <div className="app" style={{ minHeight: '100vh', background: 'var(--bg)', color: 'var(--ink)', padding: 24, boxSizing: 'border-box' }}>
      <section style={{ maxWidth: 640 }}>
        <p className="field-label">Running text</p>
        <RefMdBody className="msg-body feed-fixture-running" html={md(RUNNING)} world={world} onOpen={() => {}} />
        <p className="field-label" style={{ marginTop: 24 }}>Markdown</p>
        <RefMdBody className="msg-body feed-fixture-markdown" html={md(MARKDOWN)} world={world} onOpen={() => {}} />
      </section>
    </div>
  </CurrentOrg.Provider>
}

const node = (id: string): TreeNode => ({ id, title: id, state: 'live', tier: 'sol', model_id: 'sol', generation: 0,
  children: [], seat: 2, grant: 0, free: 0, turns: [], lineage: [], audiences_held: [],
  scope: { tools: {}, add_dirs: [], permission_mode: 'default', org_visibility: 'team' },
} as unknown as TreeNode)
const thread = (peer: string, name: string): HubThread => ({ peer, name, open: true, hubs: ['h1'], known: true,
  binder: { name: 'scout', kind: 'agent' }, weak: [], listening: false, active_now: false, peer_active_now: false } as HubThread)
const AGENTS = ['scout', 'quill', 'nova', 'atlas']
const sub = (...names: string[]) => names.map((n, i) => ({ name: n, wake: i === 0 }))
function canvasTree(fold: boolean): TreePayload {
  const feeds = fold
    ? Array.from({ length: 10 }, (_, i) => feed(`board-${i + 1}`, `Board ${i + 1}`, sub(AGENTS[i % 4]!)))
    : [feed('shop-app', 'Shop app', sub('scout', 'quill')), feed('release-notes', null, sub('nova')),
       feed('design-review', 'Design review', sub('quill'))]
  return {
    slug: ORG, name: 'Feeds fixture', roots: AGENTS.map(node), tiers: { sol: 2 }, dirs: [],
    credit_requests: [], audience_requests: [], audiences: [], asks: [], asks_open: 0, watchdogs: [],
    user_inbox_count: 0, cost_usd_total: 0, work_items_summary: { active: 0, attention: 0 },
    default_top_grant: 20, max_top_grant: 1000,
    org_inbox: { entries: [], total: 0, unread: 0, holders: ['scout'], enabled: true, visible: true, multi_holder_enabled: false,
      threads: [thread('alex.3f9c2a', 'auth-fix'), thread('pat.9e1d07', 'launch')], may_subscribe: AGENTS, feeds },
    net: { slug: 'feeds-fixture.home.a1b2c3', hubs: [{ id: 'h1', hub_id: HUB_A, address: 'http://studio.invalid:7370', name: 'Studio',
      version: '2.11.0', enabled: true, connected: true, queued: 0, roster: [], features: ['threads', 'feeds'] }] },
  } as unknown as TreePayload
}
function Canvas({ fold }: { fold: boolean }) {
  return <CurrentOrg.Provider value={ORG}><div className="app"><main className="solo"><div className="canvas-stage">
    <OrgCanvas tree={canvasTree(fold)} slug={ORG} toast={() => {}} mailEvt={null} op={async () => ({})} />
  </div></main></div></CurrentOrg.Provider>
}

type Surface = 'mentions' | 'canvas' | 'canvas-fold'
const root = createRoot(document.getElementById('root')!)
Object.assign(window, { feedFixture: {
  asked,
  show: (surface: Surface, theme: 'dark' | 'light') => {
    localStorage.setItem('orgtree-contrast-theme', theme === 'light' ? 'light' : 'charcoal')
    document.documentElement.classList.toggle('contrast-light', theme === 'light')
    // the canvas puts its own tree's feeds in the store; the mentions page puts its own back
    if (surface === 'mentions') setHubFeeds(ORG, { feeds: MENTION_FEEDS, hubs: HUBS as never })
    root.render(surface === 'mentions' ? <Mentions key={surface + theme} />
      : <Canvas key={surface + theme} fold={surface === 'canvas-fold'} />)
  },
} })
