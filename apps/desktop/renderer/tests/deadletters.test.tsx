// deadletters.test.tsx — a project's DEAD LETTERS on the desktop (Orgtree 4.4.0;
// docket `project-dead-letter-queue-failed-ack-queue-jobs-a`, user 2026-10-18
// 19:38Z-19:40Z).
//
// WHAT THIS FILE HOLDS THE CODE TO:
//   §1 the project desk's Dead letters tab: only while the project holds open
//      dead letters, with their count; one row per letter (sender, job,
//      attempts, last holder, final reason as one sentence); the whole job
//      text folds like a transcript card's, and "Details" opens the attempts
//      like its "Context" (USER 2026-12-31); no tool names, no details button;
//   §2 retry sends one dead_letter_retry for that letter;
//   §3 drop asks for a reason first and sends dead_letter_drop with it;
//   §4 "show dropped" re-reads the list with include_dropped and a dropped
//      letter offers no retry or drop.
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs deadletters

import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import { ProjectDesk } from '../src/canvas/projectdesk'
import { DeadLettersView } from '../src/canvas/deaddesk'
import { DEAD_TEXT } from '../src/canvas/deskpress'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { windowOp } from '../src/orgop'
import type { CanvasNode, OpRequest, OpResult } from '../src/canvas/shared'
import type { TreePayload } from '../src/types'

declare const __SRC_DIR__: string
const noop = () => {}
const refs = { world: { org: 'org' }, onOpen: noop } as never

const agentNode = (id: string, extra: Partial<CanvasNode> = {}): CanvasNode => ({
  id, state: 'live', tier: 'haiku', model_id: 'haiku', children: [], seat: 1, grant: 0, free: 0,
  scope: { tools: {}, add_dirs: [] }, ...extra,
} as unknown as CanvasNode)

function project(dead: number): CanvasNode {
  return {
    id: 'dl', title: 'dl', tier: 'project', kind: 'project', state: 'live', model_id: '',
    seat: 0, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] }, configured_scope: { tools: {}, add_dirs: [] },
    parent: 'boss', charter: 'Dead letters.',
    children: [{ id: 'dz', title: 'dz', tier: 'haiku', state: 'live', busy: false, children: [] }],
    lineage: [], turns: [], audiences_held: [], mail_pending: 0, dead_letters: dead,
    last_status: null, occupancy: 0, context_window: 0, busy: false, activity: null,
  } as unknown as CanvasNode
}

const letter = {
  id: 'm111', from: '@user', kind: 'notice', at: '2026-10-18T19:00:00.000Z', preview: 'Doomed task', attempts: 2,
  by: 'dz', why: 'was halted', how: 'released', dead_at: '2026-10-18T19:05:00.000Z',
}
const dropped = { ...letter, id: 'm222', preview: 'Old job', dropped: { by: 'boss', reason: 'obsolete', at: '2026-10-18T19:10:00.000Z' } }
const detail = {
  ...letter, project: 'dl', body: 'Doomed task: please build the thing.', reason: 'was halted',
  history: [
    { n: 1, by: 'dz', at: '2026-10-18T19:01:00.000Z', ended: { how: 'released', why: 'was halted', at: '2026-10-18T19:02:00.000Z' } },
    { n: 2, by: 'dz', at: '2026-10-18T19:03:00.000Z', ended: { how: 'timed_out', why: 'did not ack it after 3 reminders', at: '2026-10-18T19:05:00.000Z' } },
  ],
}

function serve(t: TestContext) {
  const had = (globalThis as { fetch?: typeof fetch }).fetch
  installFetch(new FakeServer())
  t.after(() => { (globalThis as { fetch?: typeof fetch }).fetch = had })
}

async function desk(t: TestContext, nd: CanvasNode) {
  serve(t)
  const ops: OpRequest[] = []
  const answer = (b: OpRequest) => {
    if (b.op === 'dead_letters' && b.id) return detail
    if (b.op === 'dead_letters') {
      return b.include_dropped
        ? { project: 'dl', total: 1, dropped: 1, letters: [letter, dropped] }
        : { project: 'dl', total: 1, dropped: 1, letters: [letter] }
    }
    return { ok: true }
  }
  const view = await mountView(<ProjectDesk node={nd} slug="org" tree={{ slug: 'org', roots: [] } as unknown as TreePayload}
    map={new Map([[nd.id, nd], ['dz', agentNode('dz')]])} onJump={noop}
    op={(b) => { ops.push(b); return Promise.resolve(answer(b) as unknown as OpResult) }}
    toast={noop} refs={refs} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(2) })
  return { view, ops }
}
const tabButton = (el: HTMLElement) => el.querySelector<HTMLButtonElement>('.cc-tabs button[data-tab="dead"]')
async function openTab(view: { el: HTMLElement }) {
  await inAct(async () => { tabButton(view.el)!.click(); await flush(3) })
  return view.el.querySelector<HTMLElement>('.project-dead-letters')!
}
const typeInto = (input: HTMLInputElement, value: string) => {
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(input, value)
  input.dispatchEvent(new Event('input', { bubbles: true }))
}

test('§1 no Dead letters tab without dead letters', async (t) => {
  const { view } = await desk(t, project(0))
  assert.equal(tabButton(view.el) === null, true, 'no tab')
})

test('§1 the tab shows the count; a row says who sent the job, what it is and why it was given up', async (t) => {
  const { view, ops } = await desk(t, project(1))
  assert.match(tabButton(view.el)?.textContent ?? '', /^dead letters\s*1$/)
  const panel = await openTab(view)
  assert.ok(panel, 'the panel')
  assert.deepEqual(ops.filter((o) => o.op === 'dead_letters' && !o.id), [{ op: 'dead_letters', node: 'dl', include_dropped: false }])
  const row = panel.querySelector<HTMLElement>('[data-dead="m111"]')!
  assert.ok(row, 'one row for the letter')
  assert.match(row.textContent ?? '', /@user/)
  assert.match(row.querySelector('.dead-why')?.textContent ?? '', /^Given up .+ ago after 2 attempts: .*dz was halted$/)
  assert.deepEqual([...row.querySelectorAll('.dead-summary button[data-action]')].map((b) => b.textContent), ['retry', 'drop'], 'no details button')
  assert.doesNotMatch(panel.textContent ?? '', /orgtree_project|project\.dead_letter|ack queue/, 'no tool names')
  assert.match(panel.textContent ?? '', /Jobs that no agent finished\. Each one stays here until you retry or drop it\./)
})

test('§1 the whole job text is read once, shown once and folds as on a transcript card', async (t) => {
  const { view, ops } = await desk(t, project(1))
  const panel = await openTab(view)
  const row = panel.querySelector<HTMLElement>('[data-dead="m111"]')!
  assert.deepEqual(ops.filter((o) => o.id), [{ op: 'dead_letters', node: 'dl', id: 'm111' }])
  assert.ok(row.querySelector('.turn-mail-preview .turn-mail-body'), 'the fold of a transcript card')
  assert.equal((row.textContent ?? '').split('Doomed task').length - 1, 1, 'the text appears once')
  assert.match(row.textContent ?? '', /please build the thing/)
})

test('§1 Details opens in place under the reason, as Context does on a transcript card, with a line per attempt', async (t) => {
  const { view } = await desk(t, project(1))
  const row = (await openTab(view)).querySelector<HTMLElement>('[data-dead="m111"]')!
  const fold = row.querySelector<HTMLDetailsElement>('details.event-context')!
  assert.equal(fold.open, false)
  assert.equal(fold.querySelector(':scope > summary')?.textContent, 'Details')
  const lines = [...fold.querySelectorAll('.dead-attempt')].map((e) => e.textContent ?? '')
  assert.equal(lines.length, 2)
  assert.match(lines[0]!, /^Attempt 1.*dz.*was halted.*started .+ ago$/)
  assert.match(lines[1]!, /^Attempt 2.*dz.*did not acknowledge it after 3 reminders/)
  assert.doesNotMatch(row.textContent ?? '', /timed_out|released:/)
})

test('§1 a long list reads only the jobs in view, once each, and a read refreshes nothing', async (t) => {
  serve(t)
  const watched = new Map<Element, () => void>()
  const had = (globalThis as { IntersectionObserver?: unknown }).IntersectionObserver
  class Seen {
    mine: Element[] = []
    constructor(private tell: (e: { isIntersecting: boolean }[]) => void) {}
    observe(el: Element) { this.mine.push(el); watched.set(el, () => this.tell([{ isIntersecting: true }])) }
    disconnect() { for (const el of this.mine) watched.delete(el) }
    unobserve() {}
  }
  ;(globalThis as { IntersectionObserver?: unknown }).IntersectionObserver = Seen
  t.after(() => { (globalThis as { IntersectionObserver?: unknown }).IntersectionObserver = had })
  const letters = Array.from({ length: 50 }, (_, i) => ({ ...letter, id: `m${i}`, preview: `Job ${i}` }))
  const ops: [OpRequest, { read?: boolean } | undefined][] = []
  const op = (b: OpRequest, o?: { read?: boolean }) => { ops.push([b, o])
    return Promise.resolve((b.id ? { ...detail, id: b.id, body: `Whole ${b.id}` } : { project: 'dl', total: 180, dropped: 7, letters }) as unknown as OpResult) }
  const show = (dead: number) => <DeadLettersView node={project(dead)} map={new Map()} toast={noop} op={op} />
  const view = await mountView(show(50), (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(3) })
  assert.equal(view.el.querySelectorAll('.dead-row').length, 50)
  assert.equal(ops.filter(([b]) => b.id).length, 0, 'nothing in view yet')
  assert.match(view.el.textContent ?? '', /Showing the newest 50 of 180\./)
  const see = (id: string) => inAct(async () => { watched.get(view.el.querySelector(`[data-dead="${id}"] .dead-text`)!)?.(); await flush(3) })
  await see('m0'); await see('m1'); await see('m1')
  assert.deepEqual(ops.filter(([b]) => b.id).map(([b]) => b.id), ['m0', 'm1'])
  assert.match(view.el.querySelector('[data-dead="m1"]')?.textContent ?? '', /Whole m1/)
  await view.render(show(49)); await inAct(async () => { await flush(3) })
  assert.equal(ops.filter(([b]) => !b.id).length, 2, 'the list is read again when the count moves')
  await see('m0')
  assert.equal(ops.filter(([b]) => b.id).length, 2, 'a job already read is not read again')
  assert.ok(ops.every(([, o]) => o?.read), 'reads say so, and the window refreshes no tree after them')
  await inAct(async () => { view.el.querySelector<HTMLButtonElement>('[data-dead="m0"] [data-action="retry"]')!.click(); await flush(2) })
  assert.deepEqual(ops.filter(([b]) => b.op === 'dead_letter_retry').map(([, o]) => o?.read), [undefined], 'a retry is no read')
})

test('a window operation refreshes the tree and the organizations; a read does not, and a quiet failure says nothing', async () => {
  const seen: string[] = []
  const on = { run: (b: OpRequest) => b.op === 'bad' ? Promise.reject(Error('no')) : Promise.resolve({} as OpResult), renamed: noop, warnings: noop,
    refresh: () => { seen.push('refresh') }, failed: (m: string) => { seen.push(m) } }
  await windowOp({ op: 'dead_letters' }, { read: true }, on)
  assert.deepEqual(seen, [])
  await windowOp({ op: 'dead_letter_retry' }, undefined, on)
  assert.deepEqual(seen, ['refresh'])
  await windowOp({ op: 'bad' }, { quiet: true }, on).catch(noop)
  await windowOp({ op: 'bad' }, undefined, on).catch(noop)
  assert.deepEqual(seen, ['refresh', 'no'])
})

test('§1 a job that cannot be read says so and can be tried again', async (t) => {
  serve(t)
  let refuse = true
  const op = (b: OpRequest) => b.id && refuse ? Promise.reject(Error('no')) : Promise.resolve((b.id ? detail
    : { project: 'dl', total: 1, dropped: 0, letters: [letter] }) as unknown as OpResult)
  const view = await mountView(<DeadLettersView node={project(1)} map={new Map()} toast={noop} op={op} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(3) })
  const fold = view.el.querySelector<HTMLDetailsElement>('details.event-context')!
  assert.match(view.el.querySelector('.dead-unread')?.textContent ?? '', /^Couldn’t read the whole job\. Try again$/)
  assert.doesNotMatch(fold.textContent ?? '', /reading/)
  assert.match(view.el.textContent ?? '', /Doomed task/, 'the short text stays')
  refuse = false
  await inAct(async () => { view.el.querySelector<HTMLButtonElement>('[data-action="read-again"]')!.click(); await flush(3) })
  assert.equal(view.el.querySelector('.dead-unread'), null)
  assert.equal(fold.querySelectorAll('.dead-attempt').length, 2)
})

test('§1 without open jobs a sentence says so', async (t) => {
  serve(t)
  const view = await mountView(<DeadLettersView node={project(0)} map={new Map()} toast={noop}
    op={() => Promise.resolve({ project: 'dl', total: 0, dropped: 1, letters: [] } as unknown as OpResult)} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(3) })
  assert.match(view.el.textContent ?? '', /No open jobs here\. Tick Show dropped to see the dropped ones\./)
})

test('§2 retry sends one dead_letter_retry for the letter', async (t) => {
  const { view, ops } = await desk(t, project(1))
  const panel = await openTab(view)
  await inAct(async () => { panel.querySelector<HTMLButtonElement>('[data-dead="m111"] button[data-action="retry"]')!.click(); await flush(3) })
  assert.deepEqual(ops.filter((o) => o.op === 'dead_letter_retry'), [{ op: 'dead_letter_retry', node: 'dl', id: 'm111' }])
})

test('§3 drop asks for a reason first; with one it sends dead_letter_drop', async (t) => {
  const { view, ops } = await desk(t, project(1))
  const panel = await openTab(view)
  await inAct(async () => { panel.querySelector<HTMLButtonElement>('[data-dead="m111"] button[data-action="drop"]')!.click(); await flush(1) })
  const confirm = () => panel.querySelector<HTMLButtonElement>('button[data-action="confirm-drop"]')!
  assert.equal(confirm().disabled, true, 'no drop without a reason')
  await inAct(async () => { confirm().click(); await flush(2) })
  assert.equal(ops.some((o) => o.op === 'dead_letter_drop'), false, 'nothing sent')
  await inAct(async () => { typeInto(panel.querySelector<HTMLInputElement>('input[data-field="drop-reason"]')!, 'obsolete request'); await flush(1) })
  assert.equal(confirm().disabled, false)
  await inAct(async () => { confirm().click(); await flush(3) })
  assert.deepEqual(ops.filter((o) => o.op === 'dead_letter_drop'),
    [{ op: 'dead_letter_drop', node: 'dl', id: 'm111', reason: 'obsolete request' }])
})

test('§4 show dropped re-reads with include_dropped; a dropped letter offers no retry or drop', async (t) => {
  const { view, ops } = await desk(t, project(1))
  const panel = await openTab(view)
  assert.equal(panel.querySelector('[data-dead="m222"]') === null, true, 'hidden by default')
  await inAct(async () => { panel.querySelector<HTMLInputElement>('input[data-action="show-dropped"]')!.click(); await flush(3) })
  assert.ok(ops.some((o) => o.op === 'dead_letters' && !o.id && o.include_dropped === true), 're-read including dropped')
  const row = panel.querySelector<HTMLElement>('[data-dead="m222"]')!
  assert.ok(row, 'the dropped letter is listed')
  assert.match(row.textContent ?? '', /Dropped .+ ago by boss: obsolete/)
  assert.ok(row.querySelector('details.event-context'), 'its details open the same way')
  assert.equal(row.querySelector('button[data-action="retry"]') === null && row.querySelector('button[data-action="drop"]') === null, true)
})

// USER-FACING FAULT FOUND WHILE FILMING (2026-12-31): on the canvas a real click on "Details" did nothing. A project desk lives
// under the canvas viewport, whose pointerdown captures the pointer, and the release and click then go there. The stand-in
// does what Chromium does (projectlisteners.test.tsx §7).
test('§5 on the canvas a press on anything to click or mark in the tab stays its own; a press beside it still drags the canvas', async (t) => {
  serve(t)
  const nd = project(1)
  let captured = false
  const op = (b: OpRequest) => Promise.resolve((b.id ? detail : { project: 'dl', total: 1, dropped: 0, letters: [letter] }) as unknown as OpResult)
  const desk = () => <div onPointerDown={() => { captured = true }}><ProjectDesk node={nd} slug="org" tree={{ slug: 'org', roots: [] } as unknown as TreePayload}
    map={new Map([[nd.id, nd], ['dz', agentNode('dz')]])} onJump={noop} op={op} toast={noop} refs={refs} /></div>
  const press = async (el: Element | null | undefined, what: string) => {
    assert.ok(el, what)
    captured = false
    await inAct(async () => { el!.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, cancelable: true, button: 0 })); await flush(1) })
    return captured
  }
  const view = await mountView(desk(), (el) => el)
  t.after(() => view.unmount())
  const panel = await openTab(view)
  const row = panel.querySelector('[data-dead="m111"]')!
  for (const [what, el] of [['Details', row.querySelector('details > summary')], ['the text of a job, which expands by click', row.querySelector('.turn-mail-body')],
    ['the reason', row.querySelector('.dead-why')], ['an attempt', row.querySelector('.dead-attempt')], ['retry', row.querySelector('[data-action="retry"]')],
    ['Show dropped', panel.querySelector('.docket-check')]] as const) assert.equal(await press(el, what), false, `${what}: the canvas does not take the press`)
  assert.equal(await press(panel, 'the panel'), true, 'the empty part of the tab still drags the canvas')
  assert.equal(await press(row.querySelector('.dead-summary .spacer'), 'beside the sender'), true, 'and so does the empty part of a row')
})

test('§5 on the canvas a press on Try again stays its own, and text that keeps its press can be marked', async (t) => {
  serve(t)
  const nd = project(1)
  let captured = false
  const op = (b: OpRequest) => b.id ? Promise.reject(Error('no')) : Promise.resolve({ project: 'dl', total: 1, dropped: 0, letters: [letter] } as unknown as OpResult)
  const view = await mountView(<div onPointerDown={() => { captured = true }}><ProjectDesk node={nd} slug="org" tree={{ slug: 'org', roots: [] } as unknown as TreePayload}
    map={new Map([[nd.id, nd]])} onJump={noop} op={op} toast={noop} refs={refs} /></div>, (el) => el)
  t.after(() => view.unmount())
  const panel = await openTab(view)
  await inAct(async () => { panel.querySelector('[data-action="read-again"]')!.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0 })); await flush(1) })
  assert.equal(captured, false)
  // the canvas switches marking off; it comes back only where a press can never drag the canvas (styles.css .viewport)
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  const marks = css.slice(css.indexOf('.viewport input, .viewport textarea')).match(/^[^{]*/)![0]
  for (const text of DEAD_TEXT.split(', ')) assert.ok(marks.includes(`.viewport ${text}`), `${text} can be marked on the canvas`)
  for (const file of ['canvas/projectdesk.tsx', 'canvas/OrgCanvas.tsx']) assert.match(readFileSync(path.join(__SRC_DIR__, file), 'utf8'), /closest\(PROJECT_DESK_PRESS\)/, `${file} uses the one shared list`)
})
