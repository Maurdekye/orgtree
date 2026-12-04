// orgthreadstab.test.tsx — THE ORG MAILBOX WINDOW'S THREADS TAB, mounted (4.9.0-alpha.1 feedback, USER 2026-12-04):
//   m6a7c6adcbae2 "this ui when clicking a thread and opening the threads tab in the org mailbox looks bad, restyle
//     it and clean it up";
//   13:01Z "these dropdowns get super unwieldly to work with when there are many agents, make it a "searchable"
//     custom dropdwon component ... do this for all locations in the app where an agent may be selected";
//   13:34Z "same rework for this contact selection menu".
//
//   §1 one bar to make a thread, then one row per thread: the thread and its contact, who handles it, what can be
//      done; open ones first, a closed one says so, and no row lists a side's activity
//   §2 binding, moving and adding a weak link choose from THE searchable picker, and picking sends the action
//   §3 a new thread: the contact is typed or taken from the list, the binder is chosen in the picker
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs orgthreadstab
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import type { HubThread } from '../src/types'
import { OrgThreadsTab } from '../src/canvas/hubthreadsui'

const W = () => document.defaultView!
const PEER = '@net:alex.3f9c2a'
const th = (over: Partial<HubThread> = {}): HubThread => ({
  peer: PEER, name: 'auth-fix', open: true, hubs: ['h1'], known: true,
  binder: { name: 'scout', kind: 'agent', pending: false }, weak: [],
  listening: true, active_now: true, peer_listening: true, peer_active_now: false, state_by: null, ...over,
} as unknown as HubThread)
const THREADS = [th(), th({ name: 'billing', binder: null, weak: [{ name: 'kid' }] as HubThread['weak'] }), th({ name: 'old', open: false })]
const NODES = [
  { id: 'boss', state: 'live', tier: 'opus', created: '2026-12-01T00:00:00Z' },
  { id: 'scout', state: 'live', tier: 'opus', created: '2026-12-02T00:00:00Z' },
  { id: 'kid', state: 'live', tier: 'sol', created: '2026-12-03T00:00:00Z' },
  { id: 'queue', state: 'live', kind: 'project', created: '2026-12-01T12:00:00Z' },
  { id: 'gone', state: 'retired', tier: 'opus' },
]
const NET = { slug: 'acme', hubs: [{ enabled: true, features: ['threads'], roster: [{ slug: 'alex.3f9c2a', username: 'Alex' }, { slug: 'sam.77aa01' }] }] }

type Sent = Record<string, unknown>
function engine(t: TestContext): Sent[] {
  const sent: Sent[] = [], old = globalThis.fetch
  globalThis.fetch = (async (url: unknown, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    // the newest mail with each contact (the picker's order): sam was written to last, alex never
    if (path === '/api/orgs/acme/net/recent') return new Response(JSON.stringify({ recent: { 'sam.77aa01': '2026-12-04T09:00:00Z' } }))
    if (path !== '/api/orgs/acme/org_inbox/threads') return new Response('unexpected', { status: 500 })
    if ((init?.method ?? 'GET') === 'POST') { sent.push(JSON.parse(String(init!.body)) as Sent); return new Response('{}') }
    return new Response(JSON.stringify({ threads: THREADS }))
  }) as typeof fetch
  t.after(() => { globalThis.fetch = old })
  return sent
}
const mount = async (t: TestContext) => {
  const toasts: string[] = []
  const view = await mountView(<OrgThreadsTab slug="acme" inbox={{ threads: THREADS }} net={NET as never} nodes={NODES} toast={(lines) => { toasts.push(...lines) }} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(8) })
  return { view, toasts }
}
const typeInto = async (el: HTMLInputElement, value: string) => {
  await inAct(() => {
    Object.getOwnPropertyDescriptor(W().HTMLInputElement.prototype, 'value')!.set!.call(el, value)
    el.dispatchEvent(new (W().Event)('input', { bubbles: true }))
  })
}
const down = async (el: Element) => { await inAct(async () => { el.dispatchEvent(new (W().MouseEvent)('mousedown', { bubbles: true, cancelable: true })); await flush(4) }) }
const offered = () => [...document.querySelectorAll('.pick-list .agent-mention-item .agent-mention-name')].map((b) => b.textContent)
const by = (el: ParentNode, label: string) => el.querySelector<HTMLElement>(`[aria-label="${label}"]`)

test('§1 one bar, then one row per thread: thread and contact, who handles it, what can be done', async (t) => {
  engine(t)
  const { view } = await mount(t)
  const rows = [...view.el.querySelectorAll('.org-threads-row')]
  assert.equal(rows.length, 3, 'POSITIVE CONTROL: the three threads are listed')
  const cells = (r: Element) => [...r.children].map((c) => c.className)
  assert.deepEqual(cells(rows[0]!), ['org-threads-id', 'org-threads-links', 'org-threads-actions'])
  assert.deepEqual([...view.el.querySelector('.org-threads-head')!.children].map((c) => c.textContent), ['thread', 'handled by', ''])
  // open ones first, then the closed one, set a little apart and saying so
  assert.deepEqual(rows.map((r) => r.querySelector('.ref-thread, .thread-link, [data-objectnav-kind="thread"]')?.textContent ?? r.querySelector('.org-threads-id')!.textContent).map((s) => /auth-fix|billing|old/.exec(s ?? '')?.[0]),
    ['auth-fix', 'billing', 'old'])
  assert.deepEqual(rows.map((r) => r.className), ['org-threads-row', 'org-threads-row', 'org-threads-row closed first-closed'])
  assert.deepEqual(rows.map((r) => r.querySelector('.org-threads-state')?.textContent ?? ''), ['', '', 'closed'])
  // no row lists a side's activity (it was "this org: Active now · contact: Active")
  assert.doesNotMatch(view.el.querySelector('.org-threads-rows')!.textContent ?? '', /this org|Active|Inactive/)
  // who handles it: the binder's node link, or that nobody does; a weak link after it
  assert.match(rows[0]!.querySelector('.org-threads-links')!.textContent ?? '', /scout/)
  assert.equal(rows[1]!.querySelector('.org-threads-nobinder')!.textContent, 'no binder')
  assert.match(rows[1]!.querySelector('.weak-link')!.textContent ?? '', /kid/)
  // USER 2026-12-04 md23462e065a1 ("these chips on the org mailbox threads tab look wrong"): they are the chips of
  // the mailbox's own holders (HolderChips in mail.tsx): the audience badge, the hearing mark, the tier chip and the
  // name as the badge's own text, and the icon ✕. No link chip inside a badge, and no bare settings button.
  const chips = [...view.el.querySelectorAll('.org-threads-links .badge')]
  assert.ok(chips.length >= 2, 'POSITIVE CONTROL: a binder and a weak link are drawn')
  for (const c of chips) {
    assert.ok(c.classList.contains('aud-badge') && c.classList.contains('free'), c.className)
    assert.equal(c.querySelector('.ref-chip'), null, 'no link chip inside the badge')
    assert.ok(c.querySelector(':scope > svg'), 'the hearing mark')
    assert.ok(c.querySelector(':scope > .cc-name'), "the name is the badge's own text")
    assert.ok(c.querySelector(':scope > button.chip-x > svg'), 'the icon ✕, not a letter')
    assert.doesNotMatch(c.textContent ?? '', /✕/)
  }
  assert.ok(rows[0]!.querySelector('.org-threads-links .badge > .tier, .org-threads-links .badge > .project-mark'), 'the tier chip')
  // what can be done, per row
  const acts = (r: Element) => [...r.querySelectorAll('.org-threads-actions button')].map((b) => b.getAttribute('aria-label') ?? b.textContent)
  assert.deepEqual(acts(rows[0]!), ['Move to…', 'Add weak link…', 'Close'])
  assert.deepEqual(acts(rows[1]!), ['Bind to…', 'Add weak link…', 'Close'])
  assert.deepEqual(acts(rows[2]!).at(-1), 'Reopen')
  assert.equal(view.el.querySelector('select'), null, 'no plain dropdown is left in the tab')
})

test('§2 binding, moving and a weak link choose from the searchable picker; picking sends the action', async (t) => {
  const sent = engine(t)
  const { view, toasts } = await mount(t)
  const rows = [...view.el.querySelectorAll('.org-threads-row')]
  // move auth-fix: live agents and projects, never its binder, never a retired agent; the latest to work first
  await inAct(() => { by(rows[0]!, 'Move to…')!.click() })
  assert.deepEqual(offered(), ['kid', 'queue', 'boss'])
  const box = by(rows[0]!, 'Move to…') as HTMLInputElement
  assert.equal(box.tagName, 'INPUT', 'opened, the button is a search box')
  await typeInto(box, 'qu')
  assert.deepEqual(offered(), ['queue'])
  assert.ok(document.querySelector('.pick-list .project-mark'), 'a project wears its mark')
  await down(document.querySelector('.pick-list .agent-mention-item')!)
  assert.deepEqual(sent, [{ action: 'grant', peer: PEER, thread: 'auth-fix', project: 'queue', role: 'primary' }])
  assert.deepEqual(toasts, ['project queue now holds the thread auth-fix'])
  // a weak link on billing: agents only, and not the one that has it
  await inAct(() => { by(rows[1]!, 'Add weak link…')!.click() })
  assert.deepEqual(offered(), ['scout', 'boss'])
  await down(document.querySelectorAll('.pick-list .agent-mention-item')[1]!)
  assert.deepEqual(sent.at(-1), { action: 'grant', peer: PEER, thread: 'billing', agent: 'boss', role: 'weak' })
})

test('§3 a new thread: its contact typed or taken from the list, its binder chosen in the picker', async (t) => {
  const sent = engine(t)
  const { view } = await mount(t)
  const form = view.el.querySelector('form.org-threads-new')!
  const create = form.querySelector<HTMLButtonElement>('button[type="submit"]')!
  assert.equal(create.disabled, true, 'POSITIVE CONTROL: nothing to create yet')
  const contact = by(form, 'Contact') as HTMLInputElement
  await inAct(() => { contact.focus() })
  assert.deepEqual(offered(), ['sam.77aa01', 'Alex'], 'the contacts the hubs know, the one last written with first')
  await down(document.querySelectorAll('.pick-list .agent-mention-item')[1]!)
  assert.equal(contact.value, 'alex.3f9c2a')
  await typeInto(by(form, 'Thread name') as HTMLInputElement, 'release-notes')
  assert.equal(create.textContent, 'Create thread')
  assert.equal(by(form, 'Binder of the new thread')!.textContent, 'no binder▾')
  await inAct(() => { by(form, 'Binder of the new thread')!.click() })
  assert.deepEqual(offered(), ['no binder', 'kid', 'scout', 'queue', 'boss'])
  await down(document.querySelectorAll('.pick-list .agent-mention-item')[1]!)
  assert.match(by(form, 'Binder of the new thread')!.textContent ?? '', /kid/)
  assert.equal(create.textContent, 'Create and bind')
  await inAct(async () => { create.click(); await flush(4) })
  assert.deepEqual(sent, [{ action: 'create', peer: PEER, thread: 'release-notes', agent: 'kid', role: 'primary' }])
})

declare const __SRC_DIR__: string

// Review 2026-12-04 (@threads-neon, mounted at e7ca474): a chip too long for its column was clipped mid-letter.
// The name is a flex item of the audience badge, a block of its own: it ends in an ellipsis, and the ✕ stays whole.
test('a long name in a chip of the Threads tab ends in an ellipsis', () => {
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  const rule = /\.org-threads-links \.aud-badge \.cc-name \{([^}]*)\}/.exec(css)?.[1] ?? ''
  for (const part of ['overflow: hidden', 'text-overflow: ellipsis']) assert.ok(rule.includes(part), `${part} in: ${rule}`)
  const name = /\.aud-badge \.cc-name,\s*\.settings \.aud-badge button\.cc-name \{([^}]*)\}/.exec(css)?.[1] ?? ''
  for (const part of ['min-width: 0', 'flex: 0 1 auto', 'white-space: nowrap']) assert.ok(name.includes(part), `${part} in: ${name}`)
  assert.match(css, /\.org-threads-links \.badge \{[^}]*overflow: hidden/, 'and the chip itself clips')
  assert.doesNotMatch(css, /\.org-threads-links[^{]*\.ref-chip/, 'no rule for a link chip that is no longer there')
})
