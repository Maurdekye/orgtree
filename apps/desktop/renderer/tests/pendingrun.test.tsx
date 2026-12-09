import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { observeTranscriptCenter } from './transcriptscroll.fixture'
import { DeskChat } from '../src/canvas/desk'
import { addPending, failPending, refreshConvo, resetConvos } from '../src/convo'
import { storeReply } from '../src/eventReply'
import { draftKey } from '../src/draftstore'
import type { CanvasNode } from '../src/canvas/shared'

const node: CanvasNode = { id: 'worker', generation: 2, state: 'live', tier: 'haiku',
  children: [], seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] } }
const desk = (slug: string) => <DeskChat node={node} map={new Map([[node.id, node]])}
  slug={slug} op={async () => ({})} toast={() => {}} bare />
const runs = (el: HTMLElement) => [...el.querySelectorAll<HTMLDetailsElement>('details.pending-run')]
const refresh = async (slug: string) => inAct(async () => {
  await refreshConvo(slug, node.id, { force: true }); await flush(5)
})
const toggle = async (run: HTMLDetailsElement) => inAct(async () => {
  run.querySelector('summary')!.click(); await new Promise(resolve => setTimeout(resolve, 5))
})
function fill(s: FakeServer, count: number, prefix = 'm') {
  for (let i = 0; i < count; i++) {
    const row = s.postMail(`Message ${prefix}${i}`, `${prefix}${i}`)
    row.event_id = `event-${prefix}${i}`
  }
}

test('five default visible; six default collapsed; all groups toggle and manual choices survive updates', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'pending-run-threshold', s = new FakeServer(); fill(s, 5); installFetch(s)
  const view = await mountView(desk(slug), el => el)
  t.after(async () => { await view.unmount(); resetConvos() })
  await refresh(slug)
  const run = runs(view.el)[0]
  assert.equal(run.open, true)
  assert.equal(run.querySelector('summary')!.hidden, false)
  const first = run.querySelector('.pendrow')!
  s.postMail('Sixth', 'sixth'); await refresh(slug)
  assert.equal(runs(view.el)[0] === run, true, 'stable wrapper at threshold')
  assert.equal(run.open, false)
  assert.match(run.querySelector('summary')!.textContent!, /6 queued \/ undelivered/)
  assert.match(run.querySelector('summary')!.getAttribute('aria-label')!, /^Show 6 queued/)
  assert.equal(run.querySelector('.pendrow') === first, true, 'cards stay mounted')
  const before = JSON.stringify(s.pending_mail)
  await toggle(run)
  assert.equal(run.open, true)
  assert.match(run.querySelector('summary')!.getAttribute('aria-label')!, /^Hide 6 queued/)
  s.postMail('Seventh', 'seventh'); await refresh(slug)
  assert.equal(run.open, true, 'arrival does not close an expanded run')
  await toggle(run)
  assert.equal(run.open, false)
  assert.equal(JSON.stringify(s.pending_mail.slice(0, 6)), before, 'view toggle never changes mail')
  assert.equal(run.querySelectorAll('button[title="retract (undelivered)"]').length, 7)
  s.pending_mail.splice(0, 2); await refresh(slug)
  assert.equal(run.open, false, 'manual Hide survives falling below threshold')
  assert.equal(run.querySelector('summary')!.hidden, false)
  s.pending_mail = []; await refresh(slug)
  assert.equal(runs(view.el).length, 0)
  assert.equal(!!view.el.querySelector('.pending-divider'), false)
})

test('current-turn input stays visible above response; one waiting group includes failed and optimistic sends', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'pending-run-order', s = new FakeServer(); fill(s, 6, 'now'); s.drain()
  s.liveRow('text', 'Live response'); fill(s, 6, 'later'); installFetch(s)
  const view = await mountView(desk(slug), el => el)
  t.after(async () => { await view.unmount(); resetConvos() })
  await refresh(slug)
  const [later] = runs(view.el)
  assert.equal(runs(view.el).length, 1)
  assert.equal(later.open, false)
  const now = [...view.el.querySelectorAll('.pendrow')].filter(el => !el.closest('.pending-run'))
  assert.equal(now.length, 6)
  const live = view.el.querySelector('.msg.live')!
  assert.ok(now[5].compareDocumentPosition(live) & Node.DOCUMENT_POSITION_FOLLOWING)
  assert.ok(live.compareDocumentPosition(later) & Node.DOCUMENT_POSITION_FOLLOWING)
  await inAct(() => {
    addPending(slug, node.id, 'Still sending')
    const failed = addPending(slug, node.id, 'Failed send')
    failPending(slug, node.id, failed, 'Network failure')
  })
  assert.equal(view.el.querySelectorAll('.pendghost').length, 2)
  for (const ghost of view.el.querySelectorAll('.pendghost')) assert.equal(ghost.closest('details') === later, true)
  assert.ok(view.el.querySelector('.pendghost.failed .ghost-acts button'))
  assert.match(view.el.querySelector('.pending-divider')!.textContent!, /8 queued/)
  await toggle(later)
  assert.equal(later.open, true)
  assert.equal(now.every(el => !el.closest('details')), true, 'current-turn input is never folded')
  assert.equal(live.closest('details') === null, true)
  assert.deepEqual(now.map(el => el.getAttribute('data-reply-event')),
    Array.from({ length: 6 }, (_, i) => `event-now${i}`))
})

test('threshold counts surviving rendered events, including typed notices; delivery remains visible in transcript', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'pending-run-dedup', s = new FakeServer(); fill(s, 6)
  s.pending_mail[5].event_id = s.pending_mail[4].event_id
  s.pending_mail[0].notice = true
  s.pending_mail[0].ev = { v: 1, variant: 'ordinary.message', actor: { kind: 'user', id: '@user' },
    object: null, engine_authored: false, body: 'Typed notice' }
  installFetch(s)
  const view = await mountView(desk(slug), el => el)
  t.after(async () => { await view.unmount(); resetConvos() })
  await refresh(slug)
  const run = runs(view.el)[0]
  assert.equal(run.querySelectorAll('.pendrow').length, 5)
  assert.equal(run.open, true)
  assert.equal(run.querySelector('summary')!.hidden, false)
  assert.ok(run.querySelector('.turn-mail.passive'))
  s.pending_mail[5].event_id = 'event-unique'; await refresh(slug)
  assert.equal(run.open, false)
  s.drain(); s.echo(); await refresh(slug)
  assert.equal(runs(view.el).length, 0)
  assert.match(view.el.textContent!, /Message m0/)
})

test('reply locate opens a collapsed pending target before scrolling and keeps it open', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'pending-run-reply', s = new FakeServer(); fill(s, 6); installFetch(s)
  storeReply(draftKey(slug, node.id, 2), { org: slug, agent: node.id, generation: 2,
    eventId: 'event-m0', quote: 'Message m0' })
  const view = await mountView(desk(slug), el => el)
  t.after(async () => { await view.unmount(); resetConvos() })
  await refresh(slug)
  const run = runs(view.el)[0], target = run.querySelector<HTMLElement>('[data-reply-event="event-m0"]')!
  assert.equal(run.open, false)
  let calls = 0
  const scroller = view.el.querySelector<HTMLElement>('.msgs')!
  observeTranscriptCenter(scroller, target, () => {
    assert.equal(run.open, true, 'reveal precedes scroll'); calls++
  })
  await inAct(async () => {
    view.el.querySelector<HTMLButtonElement>('.reply-preview-composing')!.click()
    await new Promise(resolve => setTimeout(resolve, 5))
  })
  assert.equal(calls, 1)
  assert.equal(scroller.scrollTop, 520, 'the transcript centers the revealed target')
  await refresh(slug)
  assert.equal(run.open, true)
})

test('disclosure keeps bottom follow but does not pull a reader who scrolled upward', async t => {
  resetConvos(); localStorage.clear()
  const slug = 'pending-run-follow', s = new FakeServer(); fill(s, 6); installFetch(s)
  const view = await mountView(desk(slug), el => el)
  t.after(async () => { await view.unmount(); resetConvos() })
  await refresh(slug)
  const run = runs(view.el)[0], scroller = view.el.querySelector<HTMLElement>('.msgs')!
  // jsdom has no layout: model the disclosure's height change explicitly, and a scrollTop that stops at the end
  // as a browser's does (jsdom's keeps any number, and "the end" used to be read off as scrollHeight itself)
  const height = () => run.open ? 1200 : 300
  let top = 0
  Object.defineProperties(scroller, {
    scrollHeight: { configurable: true, get: height },
    clientHeight: { configurable: true, value: 100 },
    scrollTop: { configurable: true, get: () => Math.min(top, height() - 100),
      set: (v: number) => { top = Math.max(0, Math.min(Number(v) || 0, height() - 100)) } },
  })
  scroller.scrollTop = 300
  await toggle(run)
  assert.equal(scroller.scrollTop, 1100, 'the transcript follows the disclosure to its new end')
  await inAct(() => {
    scroller.dispatchEvent(new window.WheelEvent('wheel', { bubbles: true, deltaY: -100 }))
    scroller.scrollTop = 75
  })
  await toggle(run)
  assert.equal(scroller.scrollTop, 75, 'upward intent remains respected')
})
