// deskrecordquiet.test.tsx - WHAT CHANGES ELSEWHERE IN THE ORG DOES NOT DRAW AN OPEN DESK AGAIN.
//
// Ticket orgtree-canvas-keep-it-responsive-while-zooming-i. A desk read every record of the org, and every running
// counter, to find the reactions on the user's own mail, and the app gave all desks a new record context with each
// render. With 37 desks open in the switchboard the window was blocked 67-82 % of the time (2026-12-26).
//
// Run:  node apps/desktop/renderer/tests/run.mjs deskrecordquiet
import { advance, FakeServer, flush, inAct, installFetch, mountView, realClock, useFakeClock } from './harness'
import { Profiler, useMemo } from 'react'
import test from 'node:test'
import assert from 'node:assert/strict'
import { RecordFeed } from '../src/recordfeed'
import { OrgRecordContext, useOrgRecordContext, useUserMailReactions } from '../src/recordsession'
import { refreshConvo, resetConvos } from '../src/convo'
import { DeskChat } from '../src/canvas/desk'
import { useDeskReaderAvailability } from '../src/canvas/deskreaders'
import { useOrgMentionCandidates } from '../src/canvas/agentmentions'
import { useAgentOutcome } from '../src/canvas/reflinks'
import { RefMdBody } from '../src/canvas/refmd'
import { agentReferences } from '../src/api'
import type { CanvasNode } from '../src/canvas/shared'

;(globalThis as unknown as { window: { Element: { prototype: Record<string, unknown> } } }).window.Element.prototype.scrollIntoView ??= () => {}

const at = { org_uuid: 'org', incarnation: 'one' }
const feed = () => new RecordFeed({ snapshot: async () => { throw new Error('unexpected baseline') }, catchup: async () => { throw new Error('unexpected catchup') },
  project: r => r, publish: () => {}, error: e => { throw e } })
const change = (from: number, entity: string, id: string, body: unknown) => ({ type: 'record_changes', ...at, rev: from + 1, from, to: from + 1, upserts: [{ entity, id, body }], tombstones: [] }) as never
const reaction = (emoji: string) => ({ emoji, by: 'peer', actor_kind: 'agent', actor_id: '2', at: '2026-12-26T00:00:00Z' })
let reactions: ReturnType<typeof useUserMailReactions> | undefined
const Probe = () => { reactions = useUserMailReactions('org'); return null }

test('DR1 a record of another agent, a running counter and a render of the app leave an open desk alone', async (t) => {
  useFakeClock(); const server = new FakeServer(); installFetch(server); server.assistantMsg('hello')
  const inner = globalThis.fetch; let asked = 0
  globalThis.fetch = ((url, init) => { if (String(url).includes('/reader-availability')) { asked++; return Promise.resolve(new Response(JSON.stringify({ work: { own: false, team: false }, presented: { own: false, team: false }, files: { own: false } }), { status: 200 })) } return inner(url, init) }) as typeof fetch
  const f = feed(); f.receive({ type: 'record_snapshot', cursor: { ...at, rev: 1 }, records: [] } as never)
  const token = f.socketOpened(() => {})
  const node = { id: 'dr1', generation: 1, state: 'live', tier: 'opus', model_id: 'opus', children: [], seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] } } as unknown as CanvasNode
  const map = new Map([['dr1', node]]), op = () => Promise.resolve({} as never), noop = () => {}, open = { slug: 'org', session: f }
  let draws = 0
  const App = ({ n }: { n: number }) => <OrgRecordContext.Provider value={useOrgRecordContext('org', open)}><i data-n={n} /><Probe />
    <Desk /></OrgRecordContext.Provider>
  const desk = <Profiler id="desk" onRender={() => { draws++ }}><DeskChat node={node} map={map} op={op} slug="org" toast={noop} bare onJump={noop} /></Profiler>
  const Desk = () => desk
  const v = await mountView(<App n={0} />, el => el)
  t.after(async () => { await v.unmount(); f.dispose(); resetConvos(); globalThis.fetch = inner; realClock() })
  await inAct(async () => { await refreshConvo('org', 'dr1', { force: true }) }); await flush()
  assert.ok(v.el.textContent?.includes('hello'), 'positive control: the desk is drawn'); assert.ok(draws > 0)
  draws = 0; asked = 0
  await inAct(() => f.receive(change(1, 'ticket', '7', { title: 'elsewhere' })))
  assert.equal(draws, 0, 'a record elsewhere')
  await inAct(() => f.receiveSocket({ type: 'agent_runtime', ...at, epoch: 'e', seq: 1, full: true, agents: { 2: { epoch: 'e', seq: 1, occupancy: 5 } } } as never, token))
  await inAct(() => f.receiveSocket({ type: 'agent_runtime', ...at, epoch: 'e', seq: 2, full: false, agents: { 2: { epoch: 'e', seq: 2, occupancy: 6 } } } as never, token))
  assert.equal(draws, 0, 'a running counter')
  await v.render(<App n={1} />); assert.equal(draws, 0, 'a render of the app')
  // many commits: the desk asks for its tabs once at first and once for the rest
  for (let i = 2; i < 12; i++) await inAct(() => f.receive(change(i, 'ticket', '7', { title: 'elsewhere ' + i })))
  await flush(); assert.equal(asked, 1); assert.equal(draws, 0, 'many records elsewhere')
  // (this fixture has no app feed: from here on the desk's own "connecting" line draws it once a second)
  await advance(2100); await flush(); assert.equal(asked, 2); draws = 0
  // control: what the desk does read still draws it
  const before = reactions
  await inAct(() => f.receive(change(12, 'user_outbox:shared', '9', { id: 'm9', reactions: [reaction('ok')] })))
  assert.ok(draws > 0, 'a reaction on the user\'s mail arrives'); assert.notEqual(reactions, before)
  assert.equal(reactions?.get('m9')?.[0].emoji, 'ok')
})

test('DR2 the reactions keep one identity until one changes, and one that is taken back goes', async (t) => {
  const f = feed(); f.receive({ type: 'record_snapshot', cursor: { ...at, rev: 1 }, records: [{ entity: 'user_inbox', id: '1', body: { id: 'm1', reactions: [reaction('a')] } }] } as never)
  const v = await mountView(<OrgRecordContext.Provider value={{ slug: 'org', session: f }}><Probe /></OrgRecordContext.Provider>, () => null)
  t.after(async () => { await v.unmount(); f.dispose() })
  const first = reactions!; assert.equal(first.get('m1')?.[0].emoji, 'a')
  await inAct(() => f.receive(change(1, 'user_inbox', '2', { id: 'm2' }))); assert.equal(reactions, first, 'mail without a reaction')
  await inAct(() => f.receive(change(2, 'user_mail_log:shared', '1', { id: 'm1', reactions: [reaction('b')] }))); assert.equal(reactions!.get('m1')?.[0].emoji, 'b')
  await inAct(() => f.receive(change(3, 'user_mail_log:shared', '1', { id: 'm1' })))
  await inAct(() => f.receive(change(4, 'user_inbox', '1', { id: 'm1', reactions: [] }))); assert.equal(reactions!.size, 0)
})

test('DR3 the same answer about the tabs draws nothing; another one does', async (t) => {
  useFakeClock(); const f = feed(), inner = globalThis.fetch; let own = false, draws = 0
  f.receive({ type: 'record_snapshot', cursor: { ...at, rev: 1 }, records: [] } as never)
  globalThis.fetch = (async () => new Response(JSON.stringify({ work: { own, team: false }, presented: { own: false, team: false } }), { status: 200 })) as typeof fetch
  const Tabs = () => { draws++; return <b>{String(useDeskReaderAvailability('org', 'dr3')?.work.own)}</b> }, tabs = <Tabs />
  const v = await mountView(<OrgRecordContext.Provider value={{ slug: 'org', session: f }}>{tabs}</OrgRecordContext.Provider>, el => el.textContent)
  t.after(async () => { await v.unmount(); f.dispose(); globalThis.fetch = inner; realClock() })
  await inAct(flush); assert.equal(v.el.textContent, 'false'); draws = 0
  await inAct(() => f.receive(change(1, 'ticket', '7', {}))); await advance(2100); await inAct(() => f.receive(change(2, 'ticket', '7', {}))); await advance(16000)
  assert.equal(draws, 0)
  own = true; await inAct(() => f.receive(change(3, 'ticket', '7', {}))); await inAct(flush)
  assert.equal(v.el.textContent, 'true')
})

test('DR4 a new map gives every desk its names once: no desk draws the others again, and a reader without a map still hears of it', async (t) => {
  const row = (id: string) => [id, { id, state: 'live', tier: 'opus' }] as const
  let draws = 0, names = ''
  const Desk = ({ map }: { map: Map<string, { id: string; state: string; tier: string }> }) => { draws++; useOrgMentionCandidates('dr4', null, map); return null }
  const Other = () => { names = useOrgMentionCandidates('dr4').map(c => c.id).join(); return null }, other = <Other />
  const all = (map: Parameters<typeof Desk>[0]['map']) => <>{[1, 2, 3, 4, 5].map(i => <Desk key={i} map={map} />)}{other}</>
  const v = await mountView(all(new Map([row('a')])), () => null)
  t.after(() => v.unmount())
  assert.equal(names, 'a'); draws = 0
  await v.render(all(new Map([row('a'), row('b')])))
  assert.equal(draws, 5); assert.equal(names, 'a,b')
})

test('DR5 an answer about an agent draws only the desks that asked about it', async (t) => {
  const inner = globalThis.fetch, view = { catalog_revision: 'c1', present: ['lead'], missing: [] } as unknown as Parameters<typeof useAgentOutcome>[2], agents = new Map([['lead', 1]])
  let draws = 0, verdict = '', tell = () => {}
  const real = agentReferences.get.bind(agentReferences), known = new Map<string, string | null>(), subscribe = agentReferences.subscribe.bind(agentReferences), told = new Set<() => void>()
  agentReferences.get = ((_o: string, _c: string, id: string) => known.has(id) ? { ref: known.get(id) } : undefined) as unknown as typeof agentReferences.get
  agentReferences.subscribe = (fn) => { told.add(fn); return () => { told.delete(fn) } }
  agentReferences.request = (() => {}) as typeof agentReferences.request
  tell = () => { for (const fn of [...told]) fn() }
  const Desk = () => { draws++; const judge = useAgentOutcome('org', agents, view)!; useMemo(() => { verdict = judge('gone') }, [judge]); return null }, desk = <Desk />
  const v = await mountView(desk, () => null)
  t.after(async () => { await v.unmount(); agentReferences.get = real; agentReferences.subscribe = subscribe; delete (agentReferences as { request?: unknown }).request; globalThis.fetch = inner })
  await inAct(flush); assert.equal(verdict, 'pending'); draws = 0
  known.set('somebody-else', null); await inAct(tell); assert.equal(draws, 0)
  known.set('gone', null); await inAct(tell); assert.equal(verdict, 'absent'); assert.ok(draws > 0)
})

test('DR6 a text with the same inputs is not drawn again with its desk; another text is', async (t) => {
  let reads = 0
  const text = (s: string) => ({ get __html() { reads++; return s } }), one = text('one'), Desk = ({ html, n }: { html: { __html: string }; n: number }) => <div data-n={n}><RefMdBody className="md" html={html} /></div>
  const v = await mountView(<Desk html={one} n={0} />, el => el.textContent)
  t.after(() => v.unmount())
  assert.ok(reads > 0); reads = 0
  await v.render(<Desk html={one} n={1} />); assert.equal(reads, 0)
  await v.render(<Desk html={text('two')} n={2} />); assert.equal(v.el.textContent, 'two')
})
