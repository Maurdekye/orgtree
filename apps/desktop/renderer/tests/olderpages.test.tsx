// olderpages.test.tsx - a list paged by scrolling must read on when its first page is too short to scroll (docket
// restyle-the-slots-and-event-listeners-tabs-like-m; USER 2026-12-04 17:40:41Z "\"scroll for older holds\" is now broken,
// i cant scroll anymore since the content doesnt reach the bottom of the page", 17:40:46Z "check that this isnt broken
// anywhere else"). The desk history tables load their older row as it comes into view (loadmore.ts useLoadWhenSeen) and
// it is a button too; the other scroll-paged lists run their near-the-end test as pages land (useCheckWhenShort).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs olderpages
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import path from 'node:path'
import { flush, inAct, mountView } from './harness'
import { SlotsView } from '../src/canvas/slotsdesk'
import { ListenersView } from '../src/canvas/listenersdesk'
import { MailListenersView } from '../src/canvas/maillisteners'
import { mailListenerState } from '../src/canvas/listeners'
import { MailList } from '../src/canvas/mail'
import { MailTagPicker } from '../src/canvas/mailtagpicker'
import { PilePicker } from '../src/canvas/modals'
import { AgentFilesView } from '../src/canvas/files'
import type { CanvasNode, OpRequest, OpResult } from '../src/canvas/shared'
import type { Watchdog } from '../src/types'

declare const __SRC_DIR__: string
const settle = () => inAct(async () => { await flush(4) })
const project = { id: 'build', kind: 'project', tier: 'project', state: 'live', children: [] } as unknown as CanvasNode

/** a stand-in IntersectionObserver: `seen()` reports every observed target in view (as statesview-lazy.test does) */
function fakeObserver(t: TestContext) {
  const live = new Set<{ cb: (e: { isIntersecting: boolean }[]) => void }>()
  const g = globalThis as Record<string, unknown>
  const had = g.IntersectionObserver
  g.IntersectionObserver = class {
    entry: { cb: (e: { isIntersecting: boolean }[]) => void }
    constructor(cb: (e: { isIntersecting: boolean }[]) => void) { this.entry = { cb } }
    observe() { live.add(this.entry) }
    disconnect() { live.delete(this.entry) }
    unobserve() { live.delete(this.entry) }
  }
  t.after(() => { g.IntersectionObserver = had })
  return { count: () => live.size, seen: () => inAct(async () => { for (const o of [...live]) o.cb([{ isIntersecting: true }]); await flush(4) }) }
}

/** every element matching `selector` measures as a tall box holding a short page: 600px high, 200px of content */
function tallBox(t: TestContext, selector: string) {
  const proto = HTMLElement.prototype
  const had = { client: Object.getOwnPropertyDescriptor(proto, 'clientHeight'), scroll: Object.getOwnPropertyDescriptor(proto, 'scrollHeight') }
  const box = (el: HTMLElement, tall: number, other: number) => el.matches?.(selector) ? tall : other
  Object.defineProperty(proto, 'clientHeight', { configurable: true, get() { return box(this, 600, 0) } })
  Object.defineProperty(proto, 'scrollHeight', { configurable: true, get() { return box(this, 200, 0) } })
  // the getters live on Element.prototype: take the stand-ins off HTMLElement.prototype again
  t.after(() => {
    if (had.client) Object.defineProperty(proto, 'clientHeight', had.client); else delete (proto as unknown as Record<string, unknown>).clientHeight
    if (had.scroll) Object.defineProperty(proto, 'scrollHeight', had.scroll); else delete (proto as unknown as Record<string, unknown>).scrollHeight
  })
}

// --- the three desk history tables -------------------------------------------------------------------------------

const hold = (lease: string) => ({ lease, agent: 'worker', slot: 1, since: '2026-12-04T10:00:00Z', ended: '2026-12-04T11:00:00Z' })
const slotPage = (ids: string[], next: string | null) =>
  ({ project: 'build', slots: 1, held: 0, holders: [], line: [], history: ids.map(hold), history_next: next })

async function slots(t: TestContext) {
  const requests: OpRequest[] = []
  const op = async (req: OpRequest) => {
    requests.push(req)
    if (req.op === 'slot_status') return slotPage(['s9', 's8'], 'c1') as unknown as OpResult
    const before = (req as { history_before?: string }).history_before
    return (before === 'c1' ? slotPage(['s7'], 'c2') : slotPage(['s6'], null)) as unknown as OpResult
  }
  const v = await mountView(<SlotsView node={project} state={{ total: 1, held: [], line: [] }} map={new Map()} op={op} toast={() => {}} />, (el) => el)
  t.after(() => v.unmount())
  await settle()
  return { el: v.el, older: () => requests.filter((r) => r.op === 'slot_history').map((r) => (r as { history_before?: string }).history_before) }
}

const fire = (id: number) => ({ id, at: '2026-12-04T10:00:00Z', kind: 'event', by: 'boss', message: `fire ${id}`, listeners: [] })
async function events(t: TestContext) {
  const before: (string | undefined)[] = []
  const op = async (req: OpRequest) => {
    const cursor = (req as { history_before?: string }).history_before
    if (cursor) before.push(cursor)
    return (cursor === 'c1' ? { history: [fire(7)], history_next: 'c2' } : cursor ? { history: [fire(6)], history_next: null }
      : { history: [fire(9), fire(8)], history_next: 'c1' }) as unknown as OpResult
  }
  const v = await mountView(<ListenersView node={project} dogs={[]} map={new Map()} op={op} toast={() => {}} />, (el) => el)
  t.after(() => v.unmount())
  await settle()
  return { el: v.el, older: () => before }
}

const delivered = (n: number) => ({ id: n, copy: `c${n}`, mail: `m${n}`, gist: `job ${n}`, agent: 'worker', held_at: '2026-12-04T10:00:00Z' })
async function mailListeners(t: TestContext) {
  const before: (string | undefined)[] = []
  const fq = { id: 'worker/take', owner: 'worker', name: 'take', kind: 'fair_queue', target: 'build', interval_s: 5, state: 'armed',
    at: '2026-12-04T09:00:00Z', fired: 1, once: false, spent: false } as unknown as Watchdog
  const op = async (req: OpRequest) => {
    const cursor = (req as { history_before?: string }).history_before
    if (cursor) before.push(cursor)
    return { project: 'build', ack: false, working: [],
      ...(cursor === 'c1' ? { history: [delivered(7)], history_next: 'c2' } : cursor ? { history: [delivered(6)], history_next: null }
        : { history: [delivered(9), delivered(8)], history_next: 'c1' }) } as unknown as OpResult
  }
  const v = await mountView(<MailListenersView node={project} state={mailListenerState('build', [fq])} map={new Map()} rows={[]} ack={false}
    dogs={[fq]} onOpenMail={() => {}} op={op} toast={() => {}} />, (el) => el)
  t.after(() => v.unmount())
  await settle()
  return { el: v.el, older: () => before }
}

const TABLES = [['Slots', 'holds', slots], ['Event listeners', 'fires', events], ['Mail listeners', 'mail', mailListeners]] as const

for (const [name, what, mount] of TABLES) {
  test(`${name}: a short first page whose older row is in view reads on until the history ends`, async (t) => {
    const io = fakeObserver(t)
    const view = await mount(t)
    assert.ok(view.el.querySelector('.slot-history-more'), `${name} shows its older row`)
    assert.deepEqual(view.older(), [], 'nothing read before the row is seen')
    await io.seen()
    assert.deepEqual(view.older(), ['c1'], 'the row in view reads the next page, with no scroll')
    await io.seen()
    assert.deepEqual(view.older(), ['c1', 'c2'], 'a page that leaves the row in view reads the next one')
    await io.seen()
    assert.deepEqual(view.older(), ['c1', 'c2'], 'and stops at the end of the history')
    assert.equal(view.el.querySelector('.slot-history-more'), null)
  })

  test(`${name}: "Scroll for older ${what}" is a button too, for a list with nothing to scroll`, async (t) => {
    const view = await mount(t)
    const more = view.el.querySelector<HTMLButtonElement>('.slot-history-more button[data-action="load-older"]')
    assert.ok(more, 'the older line is a button: clickable and in the tab order')
    assert.equal(more.textContent, `Scroll for older ${what}`)
    assert.ok(more.title, 'its tooltip says what it does')
    await inAct(async () => { more.click(); await flush(4) })
    assert.deepEqual(view.older(), ['c1'])
  })
}

// --- the scroll-paged lists ----------------------------------------------------------------------------------------

test('the mail list: a first page shorter than its box asks for the next page without a scroll', async (t) => {
  tallBox(t, '.mailer-list')
  let asked = 0
  const row = { id: 'one', from: 'lead', kind: 'message', at: '2026-12-04T10:00:00Z', body: 'only mail' }
  const v = await mountView(<MailList delivered={[row]} hasMore onLoadMore={() => { asked++ }} />, (el) => el)
  t.after(() => v.unmount())
  await settle()
  assert.ok(asked >= 1, 'the inbox reads its next page')
})

test('the mail list: a hidden (unmeasured) list never pages by itself', async (t) => {
  let asked = 0
  const row = { id: 'one', from: 'lead', kind: 'message', at: '2026-12-04T10:00:00Z', body: 'only mail' }
  const v = await mountView(<MailList delivered={[row]} hasMore onLoadMore={() => { asked++ }} />, (el) => el)
  t.after(() => v.unmount())
  await settle()
  assert.equal(asked, 0)
})

test('the tag picker: a short page of tag choices asks for the next page when it opens', async (t) => {
  tallBox(t, '.mail-tag-options')
  let asked = 0
  const v = await mountView(<MailTagPicker selected={[]} choices={['Alpha', 'Beta']} onChange={() => {}} hasMore
    onLoadMore={() => { asked++ }} />, (el) => el)
  t.after(() => v.unmount())
  const trigger = v.el.querySelector<HTMLButtonElement>('button[aria-label="Filter mail by tags"]')!
  await inAct(async () => { trigger.click(); await flush(4) })
  assert.ok(asked >= 1, 'the next page of tags is read')
})

test('the retired pile: a short first page reads the next without a scroll', async (t) => {
  tallBox(t, '.pile-rows')
  const node = (id: string) => ({ id, state: 'archived', tier: 'sol', children: [], turns: [] } as unknown as CanvasNode)
  const urls: URL[] = []
  const old = globalThis.fetch
  globalThis.fetch = (async (input: unknown) => {
    const url = new URL(String(input), 'http://fixture.invalid'); urls.push(url)
    const last = !!url.searchParams.get('cursor')
    return new Response(JSON.stringify({ agents: (last ? ['last'] : ['first']).map(node), next_cursor: last ? null : 'page2' }),
      { headers: { 'content-type': 'application/json' } })
  }) as typeof fetch
  const pile = { key: 'boss|a', parent: 'boss', kind: 'a' as const, list: ['preview'], front: 'preview', total: 2 }
  const v = await mountView(<PilePicker pile={pile} map={new Map([['preview', node('preview')]])} close={() => {}} onPick={() => {}} org="org" />,
    (el) => el)
  t.after(async () => { await v.unmount(); globalThis.fetch = old })
  await settle(); await settle()
  assert.deepEqual(urls.map((u) => u.searchParams.get('cursor')), [null, 'page2'], 'the second page is read; the list then ends')
})

test('the files list: a first page too short to scroll reads the older files', async (t) => {
  tallBox(t, '.agent-files-scroll')
  const calls: string[] = []
  const old = globalThis.fetch
  const file = (id: string) => ({ delivery_id: id, name: `${id}.log`, path: `C:/snapshot/${id}.log`, bytes: 1, at: '2026-12-04T10:00:00Z' })
  globalThis.fetch = (async (input: unknown) => {
    const url = String(input); calls.push(url)
    return new Response(JSON.stringify(url.includes('before=') ? { node: 'maker', files: [file('f1')], next_cursor: null }
      : { node: 'maker', files: [file('f2')], next_cursor: 'c1' }), { headers: { 'content-type': 'application/json' } })
  }) as typeof fetch
  const v = await mountView(<AgentFilesView slug="fixture" nid="maker" />, (el) => el)
  t.after(async () => { await v.unmount(); globalThis.fetch = old })
  await settle(); await settle()
  assert.equal(calls.filter((u) => u.includes('before=c1')).length, 1, 'the older page is read once, then the list ends')
})

// --- every scroll-paged list has a way on when nothing scrolls -----------------------------------------------------

/** lists with their own fill: the transcript's fillViewport (desk.tsx) and the chat's idle pages (DmPanel.tsx) */
const OWN_FILL = new Set(['canvas/desk.tsx', 'dm/DmPanel.tsx'])
const LOADER = /\b(loadMore|loadOlder|onLoadMore)\s*\??\.?\(|load\('older'\)/

test('every list that pages on scroll also pages when its page does not fill its box', () => {
  const files: string[] = []
  const walk = (dir: string) => {
    for (const name of readdirSync(dir)) {
      const p = path.join(dir, name)
      if (statSync(p).isDirectory()) walk(p)
      else if (/\.tsx$/.test(name)) files.push(p)
    }
  }
  walk(__SRC_DIR__)
  const stuck: string[] = []
  for (const file of files) {
    const rel = path.relative(__SRC_DIR__, file).replace(/\\/g, '/')
    if (OWN_FILL.has(rel)) continue
    const src = readFileSync(file, 'utf8')
    // an onScroll handler, or a function it calls, reaching a page loader
    if (!/onScroll=/.test(src) || !LOADER.test(src)) continue
    if (!/useLoadWhenSeen\(|useCheckWhenShort\(/.test(src)) stuck.push(rel)
  }
  assert.deepEqual(stuck, [], 'these lists page on scroll only, so a short first page stops them')
})
