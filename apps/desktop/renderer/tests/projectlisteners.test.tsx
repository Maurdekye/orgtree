// projectlisteners.test.tsx — a project's EVENT LISTENERS on the desktop
// (Orgtree 4.4.0; docket `project-event-listeners-sync-monitor-watchdogs-l`,
// user 2026-10-19 07:40Z + 07:41Z: cyan listener lines completing the CMY
// triplet, cyan header/near-zoom cards, a magenta mail-queue card, and a
// "listeners" desk tab).
//
// WHAT THIS FILE HOLDS THE CODE TO:
//   §1 the listener state and cards from the tree's watchdogs: armed dogs
//      count (paused do not), a dark count card, one bright x/y card per
//      armed watch, nothing when nobody listens;
//   §2 the canvas lines (listener and watch, paused dimmed) and the
//      mail-queue card: waiting count, the ack-mode in-flight count only
//      in ack mode, nothing when the queue is empty;
//   §3 the two kinds' own words in the watchdog detail description,
//      including the fire-time tool calls;
//   §4 the desk: no Listeners tab while the project's event listeners are
//      off, the tab while they are on, empty or not (user 2026-10-20 10:50Z,
//      replacing "from the first registered listener, for good" of 06:22Z;
//      listenersetting.test.tsx holds the setting itself); with dogs, the
//      header cards, the tab's badge, its rows and the fire control sending
//      fire_project_event; §4b the tab as ONE table like the
//      slots and mail listeners tables (user 2026-10-19 21:08Z-21:11Z,
//      2026-10-20 06:22Z-06:36Z): header row, section rows, the desk tables'
//      one column order with the watchdog last, only the columns with data,
//      no mode words (the shared watchdog chip shows one-shot or
//      continuous), Fired and Last fired empty for one-shot dogs, a dash
//      while one never fired, Waited counting since arming or last fire;
//   §5 the near-zoom card's listener and queue badges.
//   §6 the magenta mail-listeners card (fair-queue count, user 2026-10-19
//      17:11Z): beside the queue card on desk + near card, opens inbox.
//   §7 the Mail tab's listeners folder (user 2026-10-19 19:05Z-19:33Z,
//      2026-10-20 06:22Z): the mail card opens it: Working (ack mode), the
//      Line in the engine's delivery order and the history, as the slots
//      view's table, with live Waited/Held times (Held, Acked and Ack only in
//      ack mode; nothing in a Line row's Held).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs projectlisteners

import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { advance, FakeServer, flush, inAct, installFetch, mountView, realClock, useFakeClock } from './harness'
import { ProjectDesk } from '../src/canvas/projectdesk'
import { forgetDeskMemory } from '../src/canvas/desktabs'
import { ProjectSquare } from '../src/canvas/projectcard'
import {
  fireActionTools, listenerCards, listenerLinks, mailListenerState, mailQueueCard, projectListenerState, queueAckMode,
} from '../src/canvas/listeners'
import { MailListenersView, mailListenerRows } from '../src/canvas/maillisteners'
import { ListenersView } from '../src/canvas/listenersdesk'
import { DeskDogsProvider } from '../src/canvas/deskdogs'
import { slotEndedTimeStyle, slotTimeStyle } from '../src/canvas/slottime'
import { watchdogDescription } from '../src/canvas/watchdogdescription'
import type { CanvasNode, MailRow, OpRequest, OpResult } from '../src/canvas/shared'
import type { TreePayload, Watchdog } from '../src/types'
import { installWrapBackend } from './mentionwrap.fixture'
import { watchAppFeed } from '../src/appfeed'

const noop = () => {}
const refs = { world: { org: 'org' }, onOpen: noop } as never

function project(scope: Record<string, unknown> = {}, extra: Record<string, unknown> = {}): CanvasNode {
  return {
    id: 'sync', title: 'sync', tier: 'project', kind: 'project', state: 'live', model_id: '',
    seat: 0, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] }, configured_scope: { tools: {}, add_dirs: [], ...scope },
    parent: 'boss', charter: 'A rendezvous.',
    children: [{ id: 'sa', title: 'sa', tier: 'haiku', state: 'live', busy: false, children: [] }],
    lineage: [], turns: [], audiences_held: [], mail_pending: 0, mail_held: 0,
    last_status: null, occupancy: 0, context_window: 0, busy: false, activity: null, ...extra,
  } as unknown as CanvasNode
}

const dog = (kind: Watchdog['kind'], owner: string, name: string, extra: Partial<Watchdog> = {}): Watchdog =>
  ({ id: owner + '/' + name, owner, name, kind, target: 'sync', interval_s: 5, state: 'armed',
    at: '2026-10-19T07:00:00.000Z', fired: 0, once: true, spent: false, ...extra } as Watchdog)

// two armed listeners, one paused, one on another project; one armed watch
// carrying the sync's fire action, one paused
const dogs = [
  dog('project_listener', 'sa', 'ready-a'),
  dog('project_listener', 'sb', 'ready-b', { once: false }),
  dog('project_listener', 'sc', 'ready-c', { state: 'paused' }),
  { ...dog('project_listener', 'sx', 'elsewhere'), target: 'other' },
  dog('listener_watch', 'boss', 'all-in', { count: 2,
    fire_actions: [{ tool: 'orgtree_project', args: { action: 'fire_event', name: 'sync' } }] }),
  dog('listener_watch', 'boss', 'later', { count: 3, state: 'paused' }),
  dog('project_listener', 'gone', 'spent', { state: 'spent', spent: true }),
  // the mail listeners (§6): two armed fair-queue watchers, one paused
  dog('fair_queue', 'sa', 'mail-a', { once: false }),
  dog('fair_queue', 'sb', 'mail-b', { once: false }),
  dog('fair_queue', 'sc', 'mail-c', { state: 'paused', once: false }),
]

/* ─── §1 the state and the cards ─────────────────────────────────────────── */

test('§1 armed listeners count (paused, spent and other projects do not); cards read the same', () => {
  const s = projectListenerState('sync', dogs)
  assert.deepEqual(s.armed.map((w) => w.owner), ['sa', 'sb'], 'only the armed listeners on this project')
  assert.deepEqual(s.armedWatches.map((w) => w.name), ['all-in'], 'the paused watch is out')
  assert.equal(s.listeners.length, 3, 'the tab lists the paused listener too')
  const cards = listenerCards('sync', s)
  assert.equal(cards.length, 1, 'one card for the one armed watch')
  assert.equal(cards[0].text, 'listeners 2/2')
  assert.equal(cards[0].bright, true, 'a watch card is the bright cyan')
  assert.match(cards[0].title, /boss's listener watch "all-in" fires when 2 event listeners are armed on project sync/)
  // no watch: the dark count card; nobody listening: no card
  const bare = projectListenerState('sync', dogs.filter((w) => w.kind === 'project_listener'))
  const dark = listenerCards('sync', bare)
  assert.deepEqual(dark.map((c) => [c.text, c.bright]), [['listeners 2', false]], 'darker cyan without a watch')
  assert.match(dark[0].title, /2 event listeners armed on project sync: sa, sb/)
  assert.deepEqual(listenerCards('sync', projectListenerState('sync', [])), [], 'nothing when nobody listens')
  // two watches: one card each
  const two = listenerCards('sync', projectListenerState('sync', [
    dogs[0], dogs[4], dog('listener_watch', 'boss2', 'three', { count: 3, once: false }),
  ]))
  assert.deepEqual(two.map((c) => c.text), ['listeners 1/2', 'listeners 1/3'], 'one cyan card per watch, count over threshold')
})

/* ─── §2 the lines and the queue card ────────────────────────────────────── */

test('§2 one cyan line per listener and watch on canvas; paused dimmed; spent and off-canvas nothing', () => {
  const links = listenerLinks(dogs, (p) => p === 'sync')
  assert.deepEqual(links.map((l) => [l.owner, l.watch, l.paused]), [
    ['sa', false, false], ['sb', false, false], ['sc', false, true], ['boss', true, false], ['boss', true, true],
  ], 'listeners then watches, the paused marked')
  assert.equal(new Set(links.map((l) => l.key)).size, links.length, 'unique keys')
  assert.deepEqual(listenerLinks(dogs, () => false), [], 'no project on canvas, no lines')
})

test('§2 the merged mail card counts listeners, waiting mail and, only in ack mode, the in-flight jobs (user 2026-10-19 18:17Z)', () => {
  assert.equal(queueAckMode(project({ mail_queue: 'ack' })), true)
  assert.equal(queueAckMode(project()), false, 'round-robin by default')
  assert.equal(mailQueueCard('sync', 0, 0, false, []), null, 'nothing waiting and nobody listening shows nothing')
  assert.equal(mailQueueCard('sync', 0, 0, true, []), null)
  const plain = mailQueueCard('sync', 3, 2, false, [])!
  assert.equal(plain.text, "3 q'd", 'the short user wording; no in-flight outside ack mode')
  assert.match(plain.title, /3 mails waiting in project sync's mail queue/)
  const ack = mailQueueCard('sync', 3, 2, true, [])!
  assert.equal(ack.text, "3 q'd · 2 in flight")
  assert.match(ack.title, /2 handed out awaiting an ack/)
  const heldOnly = mailQueueCard('sync', 0, 1, true, [])!
  assert.equal(heldOnly.text, '1 in flight', 'zero parts are left out; in-flight alone still shows in ack mode')
  assert.equal(mailQueueCard('sync', 0, 1, false, []), null, 'and never outside it')
  const merged = mailQueueCard('sync', 3, 1, true, dogs)!
  assert.equal(merged.text, "2 listeners · 3 q'd · 1 in flight", 'one card: listeners, queue, in flight')
  assert.match(merged.title, /2 mail listeners \(fair_queue\) armed on project sync: sa, sb/)
  assert.match(merged.title, /3 mails waiting in project sync's ack queue and 1 handed out awaiting an ack/)
  assert.equal(mailQueueCard('sync', 0, 0, false, dogs)!.text, '2 listeners', 'listeners alone still show')
  assert.equal(mailQueueCard('other', 0, 0, false, dogs), null, 'another project\'s listeners do not count')
  assert.deepEqual(fireActionTools(dogs[4]), ['orgtree_project'])
  assert.deepEqual(fireActionTools(dogs[0]), [])
})

/* ─── §3 the detail words ────────────────────────────────────────────────── */

test('§3 both kinds describe themselves, with the fire-time tool calls', () => {
  const l = watchdogDescription(dogs[1], dogs)
  assert.equal(l.type, 'Project event listener')
  assert.match(l.summary, /Listens on project sync and wakes sb each time its event is fired/)
  assert.match(l.cadence, /no polling interval/)
  const w = watchdogDescription(dogs[4], dogs)
  assert.equal(w.type, 'Project listener watch')
  assert.match(w.summary, /fires when their count reaches 2|when their count reaches 2/)
  assert.match(w.summary, /also runs orgtree_project as boss/)
  assert.match(w.fireMode, /armed listener count reaches its count/)
  assert.equal(l.polling, false, 'pushed kinds never claim a next check')
  assert.equal(w.polling, false)
})

/* ─── §4 the desk ────────────────────────────────────────────────────────── */

function serve(t: TestContext) {
  const had = (globalThis as { fetch?: typeof fetch }).fetch
  installFetch(new FakeServer())
  const inner = globalThis.fetch
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (new URL(String(url), 'http://x').pathname === '/api/app-settings/runtime')
      return Promise.resolve(new Response(JSON.stringify({ working_checkups_enabled: true }),
        { status: 200, headers: { 'Content-Type': 'application/json' } }))
    return inner(url, init)
  }) as typeof fetch
  t.after(() => { (globalThis as { fetch?: typeof fetch }).fetch = had })
}

const agentNode = (id: string): CanvasNode => ({
  id, state: 'live', tier: 'haiku', model_id: 'haiku', children: [], seat: 1, grant: 0, free: 0,
  scope: { tools: {}, add_dirs: [] },
} as unknown as CanvasNode)

/** the engine's `mail_queue_history` for the desk: in ack mode sa holds a
 *  job handed at 08:00 after waiting from its arming at 07:00, and sb's job
 *  handed at 07:32 was acked at 07:40; in round-robin, that job delivered */
function mailHistory(ack: boolean) {
  const fq = (owner: string, name: string) => ({ id: `${owner}/${name}`, owner, name, kind: 'fair_queue', once: false, state: 'armed', gone: false })
  return ack ? {
    project: 'sync', ack: true, max_attempts: 3, dead_letters: true,
    working: [{ mail: 'm1', gist: 'build it', copy: 'c1', agent: 'sa', dog: fq('sa', 'mail-a'), attempts: 1,
      waited_from: '2026-10-19T07:00:00.000Z', held_at: '2026-10-19T08:00:00.000Z' }],
    history: [{ id: 7, mail: 'm2', gist: 'test it', copy: 'c2', agent: 'sb', dog: fq('sb', 'mail-b'), how: 'acked', attempt: 1,
      waited_from: '2026-10-19T07:00:00.000Z', held_at: '2026-10-19T07:32:00.000Z', ended_at: '2026-10-19T07:40:00.000Z',
      ack: 'a2', ack_gist: 'tested, all green' }],
    history_next: null,
  } : {
    project: 'sync', ack: false, history: [{ id: 9, copy: 'c2', agent: 'sb', mail: 'm2', gist: 'test it', dog: fq('sb', 'mail-b'),
      held_at: '2026-10-19T07:32:00.000Z', waited_from: '2026-10-19T07:00:00.000Z' }], history_next: null,
  }
}

async function desk(t: TestContext, nd: CanvasNode, withDogs = true) {
  serve(t)
  // each test opens the desk on Summary and its Mail tab on the inbox folder,
  // not on what an earlier test picked
  forgetDeskMemory()
  const ops: OpRequest[] = []
  const tree = { slug: 'org', roots: [], watchdogs: withDogs ? dogs : [], slot_leases: [] } as unknown as TreePayload
  const view = await mountView(<ProjectDesk node={nd} slug="org" tree={tree}
    map={new Map([[nd.id, nd], ...['sa', 'sb', 'sc', 'boss'].map(id => [id, agentNode(id)] as [string, CanvasNode])])}
    op={(b) => {
      ops.push(b)
      return Promise.resolve((b.op === 'mail_queue_history' ? mailHistory(queueAckMode(nd))
        : b.op === 'listener_history' ? { project: 'sync', history: [] }
          : { project: 'sync', listeners_armed: 2 }) as unknown as OpResult)
    }}
    toast={noop} refs={refs} />, (el) => el)
  t.after(() => view.unmount())
  await flush(2)
  return { view, ops }
}

test('§4 while the event listeners are off (the default): no cards and no Listeners tab; the Mail tab keeps its listeners folder', async (t) => {
  const { view } = await desk(t, project(), false)
  assert.equal(Boolean(view.el.querySelector('.project-listeners-card')), false, 'no cyan card')
  assert.equal(Boolean(view.el.querySelector('.project-queue-card')), false, 'no queue card')
  assert.equal(view.el.querySelector('.cc-tabs button[data-tab="listeners"]') === null, true,
    'hidden by default: no Listeners tab while the event listeners are off')
  await inAct(async () => { view.el.querySelector<HTMLButtonElement>('.cc-tabs button[data-tab="inbox"]')!.click(); await flush(4) })
  const folder = [...view.el.querySelectorAll<HTMLButtonElement>('.mail-folders > button')].find((b) => b.textContent?.startsWith('listeners'))
  assert.ok(folder, "the inbox's Listeners folder is always there too")
  await inAct(async () => { folder!.click(); await flush(3) })
  assert.match(view.el.querySelector('.mail-listeners-table .mail-line td.slot-empty')?.textContent ?? '', /Nobody listens for sync's mail/,
    'showing its empty state')
})

test('§4 while the event listeners are on the tab shows, empty or not (user 2026-10-20 10:50Z)', async (t) => {
  const { view } = await desk(t, project({ event_listeners: true }), false)
  const tab = view.el.querySelector<HTMLButtonElement>('.cc-tabs button[data-tab="listeners"]')
  assert.ok(tab, 'the setting is on: the tab is there with nobody listening now')
  assert.equal(tab!.textContent, 'events', 'no count while none is armed')
  await inAct(async () => { tab!.click(); await flush(3) })
  const empties = [...view.el.querySelectorAll('.project-listeners .listeners-table td.slot-empty')].map((c) => c.textContent ?? '')
  assert.equal(empties.length, 3, 'its three sections say they are empty')
  assert.match(empties[2] ?? '', /No event has been fired on this project yet/)
})

test('§4 the header cards, the tab, its rows and the fire control', async (t) => {
  const nd = project({ mail_queue: 'ack', event_listeners: true }, { mail_pending: 3, mail_held: 1 })
  const { view, ops } = await desk(t, nd)
  const cyan = view.el.querySelector<HTMLButtonElement>('.project-listeners-card')
  assert.equal(cyan?.textContent, 'listeners 2/2', 'the bright watch card in the header')
  assert.equal(cyan?.classList.contains('bright'), true)
  const queue = view.el.querySelector<HTMLButtonElement>('.project-queue-card')
  assert.equal(queue?.textContent, "2 listeners · 3 q'd · 1 in flight", 'the one merged magenta mail card beside it')
  const tab = view.el.querySelector<HTMLButtonElement>('.cc-tabs button[data-tab="listeners"]')
  assert.ok(tab, 'the listeners tab')
  assert.match(tab!.textContent ?? '', /^events 2$/, 'its badge counts the armed listeners')
  await inAct(async () => { cyan!.click(); await flush(3) })
  assert.equal(view.el.querySelector('.cc-tabs button[data-tab="listeners"]')?.classList.contains('on'), true,
    'the card opens the listeners tab')
  const panel = view.el.querySelector('.project-listeners')!
  assert.ok(panel, 'the listeners panel')
  const sections = [...panel.querySelectorAll('h4')].map((h) => h.textContent)
  assert.deepEqual(sections, ['Event listeners', 'Listener watches', 'Recently Fired'])
  const rows = [...panel.querySelectorAll('.listener-row')].map((r) => r.textContent ?? '')
  assert.equal(rows.length, 5, 'three listeners and two watches, paused included')
  assert.match(rows[0], /ready-a/)
  assert.match(rows[3], /all-in/); assert.match(rows[3], /2\/2/); assert.match(rows[3], /orgtree_project/)
  // the fire control sends the op, message first as written
  const input = panel.querySelector<HTMLInputElement>('.listener-fire input')!
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(input, 'go now')
  input.dispatchEvent(new Event('input', { bubbles: true }))
  await inAct(async () => { panel.querySelector<HTMLButtonElement>('button[data-action="fire-event"]')!.click(); await flush(3) })
  assert.deepEqual(ops.filter((o) => o.op === 'fire_project_event'),
    [{ op: 'fire_project_event', node: 'sync', body: 'go now' }], 'firing from the desk runs the same op as the agent tool')
})

/* ─── §4b the tab as one table (user 2026-10-19 21:08Z-21:11Z) ──────────── */

/** the tab's dogs, timed from the (fake) clock: a one-shot listener, a
 *  continuous one that fired 3 minutes ago, one that never fired, a paused
 *  one-shot; a one-shot watch carrying the sync's fire action, and a paused,
 *  passive continuous watch that fired 2 hours ago */
function tableDogs(): Watchdog[] {
  const before = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString()
  const armed = { at: before(3600) }
  return [
    dog('project_listener', 'sa', 'ready-a', armed),
    dog('project_listener', 'sb', 'ready-b', { ...armed, once: false, fired: 3, last_fired: before(180) }),
    dog('project_listener', 'sd', 'ready-d', { ...armed, once: false }),
    dog('project_listener', 'sc', 'ready-c', { ...armed, state: 'paused' }),
    dog('listener_watch', 'boss', 'all-in', { ...armed, count: 4,
      fire_actions: [{ tool: 'orgtree_project', args: { action: 'fire_event', name: 'sync' } }] }),
    dog('listener_watch', 'boss', 'later', { at: before(10800), count: 5, once: false, state: 'paused', notice: true, fired: 1, last_fired: before(7200) }),
  ]
}

/** the tab on its own, under the canvas's dog route (its open recorded) */
async function listenersTable(t: TestContext, list: Watchdog[], opened: string[] = []) {
  const map = new Map(['sa', 'sb', 'sc', 'sd', 'boss'].map((id) => [id, agentNode(id)] as [string, CanvasNode]))
  const view = await mountView(<DeskDogsProvider value={{ org: 'org', dogs: list, open: (id) => { opened.push(id) } }}>
    <ListenersView node={project()} dogs={list} map={map} op={() => Promise.resolve({} as OpResult)} toast={noop} />
  </DeskDogsProvider>, (el) => el)
  t.after(() => view.unmount())
  await inAct(() => flush(2))
  return view
}
const listenerHeaders = (el: Element) => [...el.querySelectorAll('.listeners-table thead th')].map((h) => h.textContent)
const listenerRows = (el: Element) => [...el.querySelectorAll<HTMLTableRowElement>('.listeners-table tbody tr.listener-row')]
const listenerRow = (el: Element, id: string) =>
  el.querySelector<HTMLTableRowElement>(`.listeners-table tbody tr.listener-row[data-object-id="${id}"]`)!
const rowCells = (row: Element) => [...row.children].map((c) => (c.textContent ?? '').replace(/\s+/g, ' ').trim())

test('§4b one table like the slots and mail listeners tables: header row, two section rows, aligned values (user 21:08Z)', async (t) => {
  useFakeClock()
  t.after(() => realClock())
  const opened: string[] = []
  const view = await listenersTable(t, tableDogs(), opened)
  const panel = view.el.querySelector('.project-listeners')!
  assert.ok(panel.querySelector('.listener-fire input'), 'the fire box stays above the table')
  assert.equal(panel.querySelectorAll('.slots-table-scroll > table.slots-table.listeners-table').length, 1,
    'ONE table, in the slots table style')
  assert.deepEqual(listenerHeaders(view.el), ['Position', 'Agent', 'Waited', 'Last fired', 'Armed', 'Fired', 'On fire', 'Watchdog'],
    "the desk tables' one column order, the watchdog last as in the Mail tab's listeners (user 2026-10-20 06:22Z-06:36Z)")
  assert.deepEqual([...view.el.querySelectorAll('.listeners-table tr.slot-section h4')].map((h) => h.textContent),
    ['Event listeners', 'Listener watches', 'Recently Fired'], 'the kinds and the history as section rows, as the slots table\'s')
  const rows = listenerRows(view.el)
  assert.equal(rows.length, 6, 'four listeners and two watches, paused included')
  for (const r of rows) {
    assert.equal(r.children.length, 8, 'every row fills every column, so the sections line up')
    assert.ok(r.classList.contains('slot-row'), "the slots table's row style")
    assert.equal(r.getAttribute('data-object-nav'), 'watchdog', 'a watchdog row, as the slots line and the mail listeners')
  }
  assert.equal(listenerRow(view.el, 'sa/ready-a').querySelector('.slot-agent [data-copy-agent-name]')?.getAttribute('data-copy-agent-name'),
    'sa', 'the agent, as a link with its model card')
  // Last fired, Armed, Fired, On fire
  const rest = (id: string) => rowCells(listenerRow(view.el, id)).slice(3, 7)
  assert.deepEqual(rest('sa/ready-a'), ['', '', '', ''], 'a one-shot listener: no fired count and no last fire (user 21:11Z)')
  assert.deepEqual(rest('sb/ready-b'), ['3m ago', '', '3', ''], 'a continuous one: how often and how long ago it fired (user 21:10Z)')
  assert.deepEqual(rest('sd/ready-d'), ['—', '', '0', ''], 'a dash while it never fired')
  assert.deepEqual(rest('sc/ready-c'), ['', '', '', ''])
  assert.deepEqual(rest('boss/all-in'), ['', '3/4', '', 'orgtree_project'],
    'a watch: the armed listeners over its count, and the tool calls it runs on fire')
  assert.deepEqual(rest('boss/later'), ['2h ago', '3/5', '1', ''])
  // Waited (user 2026-10-20 06:36Z, A1): an armed dog listens since its arming or its last fire, counting up
  assert.equal(rowCells(listenerRow(view.el, 'sb/ready-b'))[2], '3m', "sb's continuous listener: since its last fire")
  assert.ok(listenerRow(view.el, 'sb/ready-b').querySelector('.slot-wait .slot-time.live'), 'an open wait, counting up')
  assert.ok(listenerRow(view.el, 'boss/all-in').querySelector('.slot-wait .slot-time.live'), 'a watch waits for its count too')
  assert.equal(rowCells(listenerRow(view.el, 'sc/ready-c'))[2], '', 'a paused dog listens for nothing')
  // the mode is the chip's: no words in the table (user 21:09Z)
  assert.doesNotMatch(view.el.querySelector('.listeners-table')!.textContent ?? '', /continuous|one-shot/,
    'no "continuous" or "one-shot" words')
  const chip = (id: string) => listenerRow(view.el, id).querySelector<HTMLElement>('.listener-dog-cell .watchdog-link')!
  assert.ok(chip('sa/ready-a').classList.contains('oneshot'), "a one-shot listener: the watchdog card's one-shot outline")
  assert.equal(chip('sb/ready-b').classList.contains('oneshot'), false, 'a continuous one: the plain outline')
  assert.ok(chip('sb/ready-b').classList.contains('listener'), "the listener kind's cyan")
  assert.ok(chip('boss/all-in').classList.contains('listener-watch'), "a watch: the watch's double outline")
  assert.match(chip('sb/ready-b').title, /continuous/, 'hovering the chip names the mode')
  assert.match(chip('sa/ready-a').title, /once|one-shot/)
  await inAct(async () => { chip('sb/ready-b').click(); await flush(2) })
  assert.deepEqual(opened, ['sb/ready-b'], "clicking the chip opens the dog's detail, as on the canvas")
  // paused in the Position column, as the mail listeners' Line says it; passive beside the chip
  assert.ok(listenerRow(view.el, 'sc/ready-c').classList.contains('out'), 'a paused dog: a dimmed row')
  assert.equal(rowCells(listenerRow(view.el, 'sc/ready-c'))[0], 'paused')
  assert.equal(rowCells(listenerRow(view.el, 'boss/later'))[0], 'paused')
  assert.equal(rowCells(listenerRow(view.el, 'sb/ready-b'))[0], '', 'an armed listener has no place: every one is reached at once')
  assert.match(rowCells(listenerRow(view.el, 'boss/later'))[7], /passive/)
  // Last fired is the slots table's Ended time: its format and colours, ageing with the shared clock
  const last = listenerRow(view.el, 'sb/ready-b').querySelector<HTMLElement>('.listener-last')!
  const time = last.querySelector<HTMLElement>('.slot-time')!
  const norm = (c: string) => { const i = document.createElement('i'); i.style.color = c; return i.style.color }
  assert.ok(time.getAttribute('style'), 'a coloured time')
  assert.equal(time.style.color, norm(slotEndedTimeStyle(180).color), "the slots table's Ended colour")
  assert.match(last.title, /^last fired /, 'the full time on hover')
  await advance(120_000, 1000)
  assert.equal(rowCells(listenerRow(view.el, 'sb/ready-b'))[3], '5m ago', 'it ages with the shared clock')
})

test('§4b only the columns that carry data; empty sections as the slots table (user 21:08:19Z)', async (t) => {
  const listeners = tableDogs().filter((w) => w.kind === 'project_listener')
  const view = await listenersTable(t, listeners)
  assert.deepEqual(listenerHeaders(view.el), ['Position', 'Agent', 'Waited', 'Last fired', 'Fired', 'Watchdog'],
    'no Armed column without a watch, no On fire column without fire actions, no Mail column without kept fires')
  for (const r of listenerRows(view.el)) assert.equal(r.children.length, 6)
  const empty = view.el.querySelector<HTMLTableCellElement>('.listeners-table td.slot-empty')!
  assert.match(empty.textContent ?? '', /No listener watch is armed/, "the watches section's empty row")
  assert.equal(empty.colSpan, 6, 'spanning the table')
  const none = await listenersTable(t, [])
  const empties = [...none.el.querySelectorAll('.listeners-table td.slot-empty')].map((c) => c.textContent ?? '')
  assert.equal(empties.length, 3, 'every section says it is empty')
  assert.match(empties[0]!, /No agent listens on this project/)
  assert.match(empties[1]!, /No listener watch is armed/)
  assert.match(empties[2]!, /No event has been fired on this project yet/)
})

/* ─── §5 the near-zoom card ──────────────────────────────────────────────── */

test('§5 the near card carries the listener and queue badges', async (t) => {
  installFetch(new FakeServer())
  const nd = project({ mail_queue: 'ack' }, { mail_pending: 3, mail_held: 1 })
  const tree = { slug: 'org', roots: [], watchdogs: dogs, slot_leases: [] } as unknown as TreePayload
  const view = await mountView(
    <ProjectSquare node={nd} pos={{ x: 0, y: 0 }} lod="norm" tree={tree}
      map={new Map([[nd.id, nd]])} dragging={false} isDrop={false}
      op={() => Promise.resolve({} as OpResult)} slug="org" toast={noop} zoom={1}
      hire={{ tiers: [] } as never} seats={{}} onHire={noop} onNewProject={noop} onInbox={noop}
      onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />, (el) => el)
  t.after(() => view.unmount())
  const badges = [...view.el.querySelectorAll('.project-listeners-badge')].map((b) => b.textContent)
  assert.deepEqual(badges, ['listeners 2/2'], 'the near card reads the same watch card')
  assert.equal(view.el.querySelector('.project-listeners-badge')?.classList.contains('bright'), true)
  assert.match(view.el.querySelector('.project-listeners-badge')?.getAttribute('title') ?? '', /listener watch "all-in"/,
    'its tooltip says what the card means')
  assert.equal(view.el.querySelector('.project-queue-badge')?.textContent, "2 listeners · 3 q'd · 1 in flight")
  const activity = view.el.querySelector('.project-activity')
  assert.ok(activity, 'the activity count on the near card')
  assert.equal(activity!.classList.contains('chip'), false,
    'the x/y count is plain text now, no chip box (user 2026-10-19 17:22Z)')
  assert.match(activity!.querySelector('.project-counts')?.textContent ?? '', /^\d+\/\d+$/, 'the bold x/y count')
  assert.equal(view.el.querySelector('.project-maillisteners-badge'), null,
    'one merged badge now, no separate mail-listeners badge (user 2026-10-19 18:17Z)')
})

/* ─── §6 the merged mail card (user 2026-10-19 18:17Z) ─────────────────── */

test('§6 the merged card counts armed fair-queue watchers only', () => {
  const card = mailQueueCard('sync', 0, 0, false, dogs)!
  assert.equal(card.text, '2 listeners', 'armed fair-queue dogs; the paused one takes no mail')
  assert.match(card.title, /2 mail listeners \(fair_queue\) armed on project sync: sa, sb/)
  assert.equal(mailQueueCard('sync', 0, 0, false, dogs.filter((w) => w.kind !== 'fair_queue')), null,
    'no card while nobody listens and nothing waits')
})

test('§6 the desk header carries ONE merged mail card, and clicking it opens the inbox tab', async (t) => {
  const nd = project({ mail_queue: 'ack' }, { mail_pending: 3, mail_held: 1 })
  const { view } = await desk(t, nd)
  const card = view.el.querySelector<HTMLButtonElement>('.project-queue-card')
  assert.equal(card?.textContent, "2 listeners · 3 q'd · 1 in flight")
  assert.equal(view.el.querySelector('.project-maillisteners-card'), null, 'no separate mail-listeners card')
  await inAct(async () => { card!.click(); await flush(3) })
  assert.equal(view.el.querySelector('.cc-tabs button[data-tab="inbox"]')?.classList.contains('on'), true,
    'clicking the merged card opens the inbox tab (user 2026-10-19 17:12Z, merged 18:17Z)')
})

test('§6 no mail card without a watcher, waiting mail or in-flight job', async (t) => {
  const { view } = await desk(t, project(), false)
  assert.equal(Boolean(view.el.querySelector('.project-queue-card')), false)
})

/* ─── §7 the inbox's listeners folder (user 2026-10-19 19:05Z-19:33Z) ───── */

/** the project's mailbox as the inbox polls it: a job handed to sa at 08:00
 *  and not yet acked; one handed to sb at 07:32 and acked at 07:40 */
function serveInbox(t: TestContext) {
  const inner = globalThis.fetch
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (new URL(String(url), 'http://x').pathname === '/api/orgs/org/nodes/sync/inbox')
      return Promise.resolve(new Response(JSON.stringify({ pending: [], sent: [], delivered: [
        { id: 'm1', from: 'boss', kind: 'message', body: 'build it\nall of it', at: '2026-10-19T07:59:00.000Z',
          queue: { held_by: 'sa', ack: true, held_at: '2026-10-19T08:00:00.000Z' } },
        { id: 'm2', from: 'boss', kind: 'message', body: 'test it', at: '2026-10-19T07:30:00.000Z',
          queue: { held_by: 'sb', ack: true, held_at: '2026-10-19T07:32:00.000Z', acked_at: '2026-10-19T07:40:00.000Z' } },
      ] }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
    return inner(url, init)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = inner })
}
// the strip's own folder buttons: the project's controls end the same row (Purge, Join mail queue)
const folders = (el: Element) => [...el.querySelectorAll('.mail-folders > button')]
  .map((b) => (b.textContent ?? '').replace(/\s+/g, ' ').trim())
const openFolder = (el: Element) => (el.querySelector('.mail-folders > button.on')?.textContent ?? '').replace(/\s+\d+$/, '').trim()
const tabOn = (el: Element, tab: string) => el.querySelector(`.cc-tabs button[data-tab="${tab}"]`)?.classList.contains('on')
const showTab = (el: Element, tab: string) => inAct(async () => {
  el.querySelector<HTMLButtonElement>(`.cc-tabs button[data-tab="${tab}"]`)!.click(); await flush(4)
})
const clickFolder = (el: Element, name: string) => inAct(async () => {
  [...el.querySelectorAll<HTMLButtonElement>('.mail-folders > button')].find((b) => b.textContent?.startsWith(name))!.click()
  await flush(3)
})
const clickCard = (el: Element) => inAct(async () => {
  el.querySelector<HTMLButtonElement>('.project-queue-card')!.click(); await flush(6)
})
const headers = (el: Element) => [...el.querySelectorAll('.mail-listeners-table thead th')].map((h) => h.textContent)
const tableRows = (el: Element) => [...el.querySelectorAll<HTMLTableRowElement>('.mail-listeners-table tbody tr.listener-row')]
const cells = (row: Element) => [...row.children].map((c) => (c.textContent ?? '').replace(/\s+/g, ' ').trim())

test('§7 the mail card opens the inbox on a new listeners folder after inbox and sent', async (t) => {
  // its event listeners are on too, so the desk-level Listeners tab is there to stay off
  const nd = project({ mail_queue: 'ack', event_listeners: true }, { mail_pending: 3, mail_held: 1 })
  const { view } = await desk(t, nd)
  serveInbox(t)
  await clickCard(view.el)
  assert.equal(tabOn(view.el, 'inbox'), true, 'the inbox tab')
  assert.deepEqual(folders(view.el), ['inbox 3', 'sent', 'listeners 2'], 'a third folder, its badge counting the armed mail listeners')
  assert.equal(openFolder(view.el), 'listeners', 'opened on the listeners folder')
  assert.equal(tabOn(view.el, 'listeners'), false, 'not the desk-level event listeners tab, which stays as it is')
  assert.ok(view.el.querySelector('.cc-tabs button[data-tab="listeners"]'), 'that tab is still there')
  assert.equal(view.el.querySelector('.project-listeners'), null, 'the event listeners panel is not drawn here')
})

const sectionTitles = (el: Element) => [...el.querySelectorAll('.mail-listeners-table tr.slot-section h4')].map((h) => h.textContent)
const lineRows = (el: Element) => [...el.querySelectorAll<HTMLTableRowElement>('.mail-listeners-table .mail-line tr.listener-row')]

test("§7 one aligned table, values only, as the slots view: Working, Line and Recently Finished in ack mode (user 19:28Z-19:33Z, 2026-10-20 06:22Z)", async (t) => {
  const ackDesk = await desk(t, project({ mail_queue: 'ack' }, { mail_pending: 3, mail_held: 1 }))
  serveInbox(t)
  await clickCard(ackDesk.view.el)
  assert.deepEqual(headers(ackDesk.view.el), ['Position', 'Agent', 'Mail waited', 'Agent waited', 'Held', 'Acked', 'Mail', 'Ack', 'Batch', 'Handed', 'Watchdog', 'Action'],
    "ack mode: three time columns as the slots table's, the job and its ack, the desk tables' one order")
  assert.deepEqual(sectionTitles(ackDesk.view.el), ['Working', 'Line', 'Waiting mail', 'Recently Finished'], 'as the slots tab, with the waiting mail above the history (USER 2026-11-27 m7472b6f3a603)')
  const [first, paused] = lineRows(ackDesk.view.el)
  const c = cells(first!)
  assert.deepEqual(lineRows(ackDesk.view.el).map((r) => r.querySelector('[data-copy-agent-name]')?.getAttribute('data-copy-agent-name')),
    ['sb', 'sc'], 'sa holds its batch: it is in Working, not the Line')
  assert.equal(cells(paused!)[0], 'paused', 'a paused listener stays in the Line, out of the order')
  assert.equal(c[0], '1st', 'the place in the order, as the slots line')
  assert.equal(first!.querySelector('.slot-agent [data-copy-agent-name]')?.getAttribute('data-copy-agent-name'), 'sb',
    'the agent, as a link with its model card')
  assert.equal(c[2], '', 'Mail waited: a Line row has no mail')
  assert.match(c[3]!, /^\d+(s|m|h \d+m)$/, 'Agent waited: a time and nothing else')
  assert.deepEqual(c.slice(4, 8), ['', '', '', ''], "a Line row's Held is empty (user 2026-10-20 06:22Z), and it holds no mail")
  assert.equal(c[8], '1', 'Batch')
  assert.equal(c[9], '0', "Handed: the watchdog's engine count, a bare number")
  assert.equal(first!.querySelector('.watchdog-link-name')?.textContent, 'mail-b')
  assert.ok(!!first!.querySelector('.watchdog-link.fair-queue .wd-glyph'), 'watchdog identity includes its kind icon and outline')
  const rr = await desk(t, project({}, { mail_pending: 3 }))
  await clickCard(rr.view.el)
  assert.deepEqual(headers(rr.view.el), ['Position', 'Agent', 'Mail waited', 'Agent waited', 'Delivered', 'Mail', 'Batch', 'Handed', 'Watchdog'],
    'round robin: no Held, Acked or Ack, and Delivered says when (user 2026-10-20 06:22Z, 06:36Z)')
  assert.deepEqual(sectionTitles(rr.view.el), ['Line', 'Waiting mail', 'Recently Delivered'], 'round robin: no Working')
})

test("§7 the order is the engine's pick: never woken first, then least recently woken, then the oldest dog; ack holders after the free, the rest last", () => {
  const fq = (owner: string, extra: Partial<Watchdog> = {}) => dog('fair_queue', owner, 'mail-' + owner, { once: false, ...extra })
  const listeners = [
    fq('sa', { last_fired: '2026-10-19T09:00:00.000Z' }),
    fq('sb', { at: '2026-10-19T06:00:00.000Z' }),
    fq('sc', { state: 'paused' }),
    fq('sd'),
    fq('se', { last_fired: '2026-10-19T08:00:00.000Z' }),
  ]
  const map = new Map(['sa', 'sb', 'sc', 'sd', 'se'].map((id) => [id, agentNode(id)] as [string, CanvasNode]))
  const st = mailListenerState('sync', listeners)
  assert.deepEqual(mailListenerRows(st, map, [], false).map((r) => [r.dog.owner, r.position, r.out]),
    [['sb', 1, null], ['sd', 2, null], ['se', 3, null], ['sa', 4, null], ['sc', null, 'paused']],
    'round robin: the never woken (older dog first), then by last hand-out; a paused dog takes none')
  const jobs = [{ mail: 'm1', agent: 'se', held_at: '2026-10-19T08:00:00.000Z' }]
  const halted = new Map(map)
  halted.set('sd', { ...agentNode('sd'), halt: { phase: 'halted', requested_at: '2026-10-19T08:30:00.000Z', by: 'user' } } as CanvasNode)
  assert.deepEqual(mailListenerRows(st, halted, jobs, true).map((r) => [r.dog.owner, r.position, r.out]),
    [['sb', 1, null], ['sa', 2, null], ['se', null, 'holding'], ['sc', null, 'paused'], ['sd', null, 'halted']],
    'ack mode: a holder and a halted agent are handed nothing; holders follow the free listeners')
})

test('§7 Working: a held job\'s marked row, its Held counts up, its wait ended at the hand-out, and its mail opens in the inbox (user 19:28Z-19:30Z, 2026-10-20 06:22Z)', async (t) => {
  const nd = project({ mail_queue: 'ack' }, { mail_pending: 3, mail_held: 1 })
  const { view } = await desk(t, nd)
  serveInbox(t)
  await clickCard(view.el)
  const row = view.el.querySelector<HTMLTableRowElement>('.mail-listeners-table .mail-working tr.listener-row')!
  assert.ok(row.querySelector('[data-copy-agent-name="sa"]'), "sa's job")
  assert.ok(row.classList.contains('held-job'), 'the held job is marked')
  const c = cells(row)
  assert.equal(c[0], '', 'a holder has no place in the order until it acks')
  assert.equal(c[3], '1h 0m', 'Agent waited: armed 07:00, handed its job 08:00')
  assert.equal(row.querySelector('.slot-wait .slot-time')?.classList.contains('live'), false, 'that wait is over')
  assert.ok(row.querySelector('.slot-held .slot-time.live'), 'its work on the job is counting up')
  const link = row.querySelector<HTMLButtonElement>('.listener-mail-link button.ref-chip.ref-mail.ref-message')!
  assert.equal(link.textContent, 'build it', "the job's first line")
  await inAct(async () => { link.click(); await flush(6) })
  assert.equal(openFolder(view.el), 'inbox', 'the link opens the inbox folder')
  assert.match(view.el.querySelector('.mailrow.on')?.textContent ?? '', /build it/, 'with that mail selected')
})

test('§7 open times count up with the shared second clock, in the shared slot time colours', async (t) => {
  useFakeClock()
  t.after(() => realClock())
  const at = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString()
  const listeners = [dog('fair_queue', 'sa', 'mail-a', { once: false, at: at(3600) }),
    dog('fair_queue', 'sb', 'mail-b', { once: false, at: at(30) })]
  const working = [{ mail: 'm1', gist: 'job', agent: 'sa', waited_from: at(3600), held_at: at(5) }]
  const map = new Map(['sa', 'sb'].map((id) => [id, agentNode(id)] as [string, CanvasNode]))
  const view = await mountView(<MailListenersView node={project({ mail_queue: 'ack' })} state={mailListenerState('sync', listeners)}
    map={map} rows={[] as MailRow[]} ack
    op={async () => ({ project: 'sync', ack: true, working, history: [] }) as unknown as OpResult} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(() => flush(3))
  const live = () => tableRows(view.el).map((r) => r.querySelector('.slot-time.live')?.textContent)
  assert.deepEqual(live(), ['5s', '30s'], "sa works on its job (Working), sb waits (1st in the Line)")
  await advance(1000)
  assert.deepEqual(live(), ['6s', '31s'], 'both count up together')
  const sbWait = tableRows(view.el)[1]!.querySelector<HTMLElement>('.slot-time.live')!
  const norm = (c: string) => { const i = document.createElement('i'); i.style.color = c; return i.style.color }
  assert.equal(sbWait.style.color, norm(slotTimeStyle(31).color), 'the shared colour scale')
})

test('§7 opening the inbox from its tab starts on the inbox folder again; the card switches an open inbox to listeners', async (t) => {
  const nd = project({ mail_queue: 'ack' }, { mail_pending: 3, mail_held: 1 })
  const { view } = await desk(t, nd)
  serveInbox(t)
  await clickCard(view.el)
  assert.equal(openFolder(view.el), 'listeners')
  await showTab(view.el, 'desk')
  await showTab(view.el, 'inbox')
  assert.equal(openFolder(view.el), 'inbox', 'the tab strip opens the inbox folder, not the last card click')
  await clickFolder(view.el, 'sent')
  assert.equal(openFolder(view.el), 'sent')
  await clickCard(view.el)
  assert.equal(openFolder(view.el), 'listeners', 'a card click switches the open inbox to its listeners')
})

test('§7 a mail card naming only waiting mail opens the inbox folder; the empty listeners folder says how to listen', async (t) => {
  const nd = project({}, { mail_pending: 3 })
  const { view } = await desk(t, nd, false)
  serveInbox(t)
  const card = view.el.querySelector<HTMLButtonElement>('.project-queue-card')!
  assert.equal(card.textContent, "3 q'd")
  await clickCard(view.el)
  assert.equal(tabOn(view.el, 'inbox'), true)
  assert.equal(openFolder(view.el), 'inbox', 'no listener to show: the waiting mail')
  assert.deepEqual(folders(view.el), ['inbox 3', 'sent', 'listeners'], 'the folder is there without a badge')
  await clickFolder(view.el, 'listeners')
  assert.match(view.el.querySelector('.project-mail-listeners')?.textContent ?? '', /kind=fair_queue target=sync/,
    'the empty folder says how an agent starts listening')
})

// USER 2026-12-11 16:46:17Z m598e6e40d110 "clicking any of these mail links does nothing" (docket
// mail-links-in-a-project-s-mail-tab-do-nothing-wh). A project desk lives UNDER the canvas viewport, whose pointerdown takes
// pointer capture (OrgCanvas.tsx onPointerDown), and a captured pointer's release and click go to the viewport, not to the
// pressed control. The desk keeps a control's press to itself; with "Wrap object mentions" on, every mail link is a
// <span role="button"> (mentionwrap.tsx), and a press on one must stay the link's too. The stand-in below does what Chromium
// does: a press that reaches it captures, and the click then lands on it instead of the link.
test('§7 every mail link of the listeners folder opens the mail with object mentions wrapping too (USER 2026-12-11 m598e6e40d110)', async (t) => {
  const backend = installWrapBackend('listener-links'), had = { WebSocket: globalThis.WebSocket }
  globalThis.WebSocket = backend.Socket as unknown as typeof WebSocket
  t.after(() => { globalThis.WebSocket = had.WebSocket; document.documentElement.classList.remove('wrap-object-mentions') })
  serve(t)
  forgetDeskMemory()
  const inner = globalThis.fetch
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    const p = new URL(String(url), 'http://x').pathname
    if (p === '/api/app/records') return backend.fetcher(url, init)
    if (p === '/api/orgs/org/nodes/sync/inbox')
      return Promise.resolve(new Response(JSON.stringify({ sent: [],
        pending: [{ id: 'm3', from: 'boss', kind: 'message', body: 'ship it', at: '2026-10-19T08:10:00.000Z' }],
        delivered: [
          { id: 'm1', from: 'boss', kind: 'message', body: 'build it', at: '2026-10-19T07:59:00.000Z',
            queue: { held_by: 'sa', ack: true, held_at: '2026-10-19T08:00:00.000Z' } },
          { id: 'm2', from: 'boss', kind: 'message', body: 'test it', at: '2026-10-19T07:30:00.000Z',
            queue: { held_by: 'sb', ack: true, held_at: '2026-10-19T07:32:00.000Z', acked_at: '2026-10-19T07:40:00.000Z' } },
        ] }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
    return inner(url, init)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = inner })
  const stop = watchAppFeed(() => {})
  t.after(() => stop())
  const nd = project({ mail_queue: 'ack' }, { mail_pending: 1, mail_held: 1 })
  let captured = false
  const tree = { slug: 'org', roots: [], watchdogs: dogs, slot_leases: [] } as unknown as TreePayload
  const view = await mountView(<div className="viewport-stand-in" onPointerDown={() => { captured = true }}>
    <ProjectDesk node={nd} slug="org" tree={tree}
      map={new Map([[nd.id, nd], ...['sa', 'sb', 'sc', 'boss'].map(id => [id, agentNode(id)] as [string, CanvasNode])])}
      op={(b) => Promise.resolve((b.op === 'mail_queue_history' ? mailHistory(true)
        : b.op === 'listener_history' ? { project: 'sync', history: [] } : { project: 'sync', listeners_armed: 2 }) as unknown as OpResult)}
      toast={noop} refs={refs} /></div>, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(8); backend.emit(true); await flush(6) })
  assert.equal(document.documentElement.classList.contains('wrap-object-mentions'), true, 'object mentions wrap')
  await clickCard(view.el)
  const standIn = view.el.querySelector<HTMLElement>('.viewport-stand-in')!
  const link = (cell: string) => view.el.querySelector<HTMLElement>(`.mail-listeners-table ${cell} .listener-mail-link .ref-chip.ref-mail`)
  const cases: [string, string][] = [['Working', '.mail-working .listener-mail'], ['Waiting mail', '.mail-waiting .listener-mail'],
    ['Recently Finished mail', '.mail-history .listener-mail'], ['Recently Finished ack', '.mail-history .listener-ack']]
  for (const [name, cell] of cases) {
    if (openFolder(view.el) !== 'listeners') await clickFolder(view.el, 'listeners')
    const el = link(cell)
    assert.ok(el, `${name}: its mail link`)
    assert.equal(el!.getAttribute('role'), 'button', `${name}: a wrapping mail link is a span with the button role`)
    captured = false
    await inAct(async () => {
      el!.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, cancelable: true, button: 0 }))
      ;(captured ? standIn : el!).dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }))
      await flush(6)
    })
    assert.equal(captured, false, `${name}: the press stays the link's; the canvas does not capture it`)
    assert.equal(openFolder(view.el), 'inbox', `${name}: the click opens the mail in the inbox`)
  }
})
