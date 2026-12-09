// "Mark read" context-menu entry for DMs in the Orgtree chats panel
// (docket mark-read-context-menu-entry-for-dms-in-hubchat-a).
// Mounted real UserMailbox / DmPanel against a synthetic engine: no live writes,
// no OS windows, no real clipboard.
//
// Run: ORGTREE_TEST_DEPS=S:/orgtree/orgtree/package.json node apps/desktop/renderer/tests/run.mjs -- dmmarkread

import './harness'
import React from 'react'
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { UserMailbox } from '../src/App'
import { CurrentOrg } from '../src/popout'
import { CLASSIC_MAILBOX_KEY, OPEN_CHAT_ON_REPLY_KEY } from '../src/mailboxpref'
import { resetLocalReads, unconfirmedReads } from '../src/mailread'
import { resetComposerDrafts } from '../src/composerdrafts'
import { summarizePending, waitingNow } from '../src/pending-attention'
import { withoutMailTransfers } from './mailtransfers.fixture'
import type { TreePayload } from '../src/types'

const W = window as unknown as Window & typeof globalThis
if (!W.HTMLElement.prototype.scrollIntoView) W.HTMLElement.prototype.scrollIntoView = () => {}

/** The open chat's timeline with a browser's geometry (500 px of content in a 200 px view; jsdom has none and its
 *  scrollTop keeps any number), and a reader who scrolled up to `at`. The chat follows its newest message through
 *  the follow-bottom module (src/lib/followbottom.ts): its first look at its real size puts it at the end, and it
 *  is the reader's own move up (their wheel, then the scroll it makes) that leaves it. */
async function readerAt(timeline: HTMLElement, at: number) {
  let top = 0
  Object.defineProperty(timeline, 'scrollHeight', { value: 500, configurable: true })
  Object.defineProperty(timeline, 'clientHeight', { value: 200, configurable: true })
  Object.defineProperty(timeline, 'scrollTop', { configurable: true, get: () => top, set: (v: number) => { top = Math.max(0, Math.min(Number(v) || 0, 300)) } })
  await inAct(async () => { timeline.dispatchEvent(new W.Event('scroll')); await flush(2) })
  await inAct(async () => {
    timeline.dispatchEvent(new W.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: -100 }))
    timeline.scrollTop = at; timeline.dispatchEvent(new W.Event('scroll')); await flush(2)
  })
}
const USER = '@user'
const SYSTEM = '@system'

const node = (id: string, children: unknown[] = [], extra: Record<string, unknown> = {}) => ({
  id, title: id, tier: 'opus', model_id: 'opus', state: 'live', seat: 1, grant: 0, free: 0, ui_order: 0,
  cost_usd: 0, occupancy: null, context_window: null, charter: null, mail_pending: 0, limit_locked: false,
  last_status: null, prev_status: null, inflight_at: null, last_denials: [], turns: [], frozen: null,
  audiences_held: [], bearer_state: null, generation: 0, children, lineage: [],
  scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' }, ...extra,
})

const tree = (extra: Record<string, unknown> = {}) => ({
  slug: 'mine', name: 'Mine', tiers: { opus: { name: 'Opus' } },
  roots: [
    node('lead', [
      node('worker'),
      node('desk', [node('runner')], { kind: 'project', tier: 'project', model_id: '' }),
    ]),
    node('solo'),
  ],
  default_tools: { bash: true, web: true, edit: true, subagents: true, mcp: [] },
  default_visibility: 'full', ...extra,
}) as unknown as TreePayload

const mail = (id: string, from: string, at: string, extra: Record<string, unknown> = {}) =>
  ({ id, from, at, kind: 'message', body: `body of ${id}`, ...extra })
const sent = (id: string, to: string, at: string, extra: Record<string, unknown> = {}) =>
  ({ id, from: USER, to, at, kind: 'message', body: `body of ${id}`, ...extra })
const grant = (grantee: string) => ({ grantee, grantor: USER, granted_at: '2026-11-01T00:00:00Z', reason: '' })

interface Call { method: string; path: string; body: Record<string, unknown> | null }
interface World {
  pending?: unknown[]
  delivered?: unknown[]
  sent?: unknown[]
  audiences?: unknown[]
  requests?: unknown[]
  refuseRead?: boolean
}

function engine(world: World) {
  const calls: Call[] = []
  const json = (body: unknown, status = 200) =>
    new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
  const fetcher = withoutMailTransfers((async (url: RequestInfo | URL, init?: RequestInit) => {
    const path = String(url)
    const method = (init?.method ?? 'GET').toUpperCase()
    const body = typeof init?.body === 'string' ? JSON.parse(init.body) as Record<string, unknown> : null
    if (method !== 'GET') calls.push({ method, path, body })
    if (/\/audiences$/.test(path)) {
      return json({ audiences: world.audiences ?? [], requests: world.requests ?? [] })
    }
    if (/\/inbox\/read$/.test(path)) {
      if (world.refuseRead) return json({ detail: 'read failed on purpose' }, 500)
      const ids = (body as { ids: string[] }).ids
      const read = (world.pending ?? []).filter(m => ids.includes((m as { id: string }).id))
      world.pending = (world.pending ?? []).filter(m => !ids.includes((m as { id: string }).id))
      world.delivered = [...(world.delivered ?? []), ...read]
      return json({ read: read.length })
    }
    if (/\/inbox(\?|$)/.test(path)) {
      const q = new URL(path, 'http://x').searchParams
      if (q.get('folder') === 'chat') {
        const peer = q.get('peer')!
        const unread = new Set((world.pending ?? []).map(m => (m as { id: string }).id))
        const received = [...(world.pending ?? []), ...(world.delivered ?? [])] as { id: string; from: string; at: string }[]
        const written = [...(world.sent ?? [])] as { id: string; to: string; at: string }[]
        const rows = [
          ...received.filter(m => m.from === peer).map(m => ({ m, sent: false })),
          ...written.filter(m => m.to === peer).map(m => ({ m, sent: true })),
        ].sort((a, b) => (a.m.at < b.m.at ? 1 : a.m.at > b.m.at ? -1 : 0))
        return json({
          pending: rows.filter(r => !r.sent && unread.has(r.m.id)).map(r => r.m),
          delivered: rows.filter(r => !r.sent && !unread.has(r.m.id)).map(r => r.m),
          sent: rows.filter(r => r.sent).map(r => r.m),
          next_cursor: null,
        })
      }
      return json({ pending: world.pending ?? [], delivered: world.delivered ?? [], sent: world.sent ?? [], next_cursor: null })
    }
    return json({})
  }) as typeof fetch)
  return { calls, fetcher }
}

async function setup(t: TestContext, world: World, opts: {
  tree?: TreePayload
  active?: boolean
  openChat?: { peer: string; seq: number } | null
} = {}) {
  const oldFetch = globalThis.fetch
  const server = engine(world)
  globalThis.fetch = server.fetcher
  const oldFocus = Object.getOwnPropertyDescriptor(document, 'hasFocus')
  Object.defineProperty(document, 'hasFocus', { value: () => opts.active !== false, configurable: true })
  window.localStorage.removeItem(CLASSIC_MAILBOX_KEY)
  window.localStorage.removeItem(OPEN_CHAT_ON_REPLY_KEY)
  window.localStorage.removeItem('orgtree-dm-open:mine')
  window.sessionStorage.clear()
  resetLocalReads()
  resetComposerDrafts()
  const state = { toasts: [] as string[] }
  const view = await mountView(
    <CurrentOrg.Provider value="mine">
      <UserMailbox slug="mine" tree={opts.tree ?? tree()} toast={(lines) => { state.toasts.push(...lines) }}
        close={() => {}} openChat={opts.openChat ?? null} />
    </CurrentOrg.Provider>,
    el => el,
  )
  t.after(async () => {
    await view.unmount()
    globalThis.fetch = oldFetch
    if (oldFocus) Object.defineProperty(document, 'hasFocus', oldFocus)
    else delete (document as unknown as Record<string, unknown>).hasFocus
    window.localStorage.removeItem(CLASSIC_MAILBOX_KEY)
    window.localStorage.removeItem(OPEN_CHAT_ON_REPLY_KEY)
    window.localStorage.removeItem('orgtree-dm-open:mine')
  })
  await inAct(async () => { await flush(12) })
  const all = <T extends Element>(sel: string) => [...document.querySelectorAll<T>(sel)]
  const row = (peer: string) => all<HTMLElement>('.dm-row').find(r => r.dataset.dmChat === peer)
  const openPeer = () => document.querySelector('.dm-head')?.getAttribute('data-dm-peer') ?? null
  const menuOn = async (el: Element | null | undefined, what: string) => {
    assert.ok(el, `${what} is on screen`)
    await inAct(async () => {
      el!.dispatchEvent(new W.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 20, clientY: 20 }))
      await flush(4)
    })
    return all<HTMLButtonElement>('.ctxmenu button[role="menuitem"]')
  }
  const closeMenu = async () => {
    await inAct(async () => {
      document.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
      await flush(3)
    })
  }
  const click = async (el: Element | null | undefined, what: string) => {
    assert.ok(el, `${what} is on screen`)
    await inAct(async () => { (el as HTMLElement).click(); await flush(8) })
  }
  const labelsOf = (items: HTMLButtonElement[]) => items.map(i => i.textContent?.trim() ?? '')
  return { state, server, all, row, openPeer, menuOn, closeMenu, click, labelsOf }
}

const readPosts = (calls: Call[]) => calls.filter(c => c.method === 'POST' && /\/inbox\/read$/.test(c.path))
const nonReadPosts = (calls: Call[]) => calls.filter(c => c.method === 'POST' && !/\/inbox\/read$/.test(c.path))

test('row context menu shows "Mark read" first (with no icon) only when unread received messages exist, across agent, project, system and outside chats', async (t) => {
  const ask = {
    id: 'ask-solo', node: 'solo', kind: 'question', status: 'open', at: '2026-11-29T09:00:00Z',
    question: 'Approve?', options: [{ label: 'Yes' }],
  }
  const s = await setup(t, {
    audiences: [grant('worker'), grant('desk')],
    delivered: [mail('d-lead', 'lead', '2026-11-29T09:00:00Z')],
    sent: [sent('pjob', 'desk', '2026-11-29T09:01:00Z')],
    pending: [
      mail('u-worker', 'worker', '2026-11-29T09:10:00Z'),
      mail('u-desk', 'runner', '2026-11-29T09:11:00Z', { reply_to: { id: 'pjob' } }),
      mail('u-sys', SYSTEM, '2026-11-29T09:12:00Z'),
      mail('u-out', '@net:maya.e71f2b', '2026-11-29T09:13:00Z'),
    ],
  }, { tree: tree({ asks: [ask] }), openChat: { peer: 'lead', seq: 1 } })

  for (const peer of ['worker', 'desk', SYSTEM, '@net:maya.e71f2b']) {
    const items = await s.menuOn(s.row(peer), `unread row ${peer}`)
    const labels = s.labelsOf(items)
    assert.equal(labels[0], 'Mark read', `${peer}: Mark read is first (got ${JSON.stringify(labels)})`)
    assert.equal(labels[1], 'Open chat', `${peer}: Open chat follows Mark read (got ${JSON.stringify(labels)})`)
    assert.equal(items[0]!.querySelector('svg'), null, `${peer}: Orgtree menus show no icon on Mark read`)
    await s.closeMenu()
  }

  // Read chat (`lead`) and open-ask-only chat (`solo`, 0 unread received mail): no Mark read
  for (const peer of ['lead', 'solo']) {
    const labels = s.labelsOf(await s.menuOn(s.row(peer), `read row ${peer}`))
    assert.equal(labels.includes('Mark read'), false, `${peer}: hidden when unread is 0 (got ${JSON.stringify(labels)})`)
    assert.equal(labels[0], 'Open chat', `${peer}: Open chat stays first`)
    await s.closeMenu()
  }
})

test('selecting "Mark read" on closed rows marks only that chat read via /inbox/read, clears badges and attention, opens/switches/scrolls nothing, and wakes nothing', async (t) => {
  const s = await setup(t, {
    audiences: [grant('worker'), grant('desk')],
    delivered: [mail('d-lead', 'lead', '2026-11-29T09:00:00Z')],
    sent: [sent('pjob', 'desk', '2026-11-29T09:01:00Z')],
    pending: [
      mail('w1', 'worker', '2026-11-29T09:10:00Z', { urgent: true }),
      mail('w2', 'worker', '2026-11-29T09:11:00Z'),
      mail('proj1', 'runner', '2026-11-29T09:12:00Z', { reply_to: { id: 'pjob' } }),
      mail('runner-dm', 'runner', '2026-11-29T09:13:00Z'),
      mail('sys1', SYSTEM, '2026-11-29T09:14:00Z'),
      mail('ext1', '@net:maya.e71f2b', '2026-11-29T09:15:00Z'),
    ],
  }, { openChat: { peer: 'lead', seq: 1 } })

  assert.equal(s.openPeer(), 'lead')
  const timeline = document.querySelector<HTMLElement>('.dm-timeline')!
  await readerAt(timeline, 123)

  // Attention summary with w1 urgent notice before Mark read
  const noticeProjection = summarizePending([{
    id: 'mail:w1', source_id: 'w1', org: 'mine', kind: 'urgent-mail', title: 'worker', body: 'body of w1',
  }])
  assert.equal(waitingNow(noticeProjection).length, 1, 'precondition: urgent mail awaits attention')

  // 1) Mark worker read from closed row
  const wItems = await s.menuOn(s.row('worker'), 'worker row')
  const wMark = wItems.find(i => i.textContent?.trim() === 'Mark read')
  await s.click(wMark, 'Mark read on worker')

  assert.equal(readPosts(s.server.calls).length, 1)
  assert.deepEqual((readPosts(s.server.calls)[0]!.body as { ids: string[] }).ids.sort(), ['w1', 'w2'], 'posts only worker unread IDs')
  assert.equal(nonReadPosts(s.server.calls).length, 0, 'never sends or wakes any agent')
  assert.equal(s.openPeer(), 'lead', 'open chat does not switch')
  assert.equal(timeline.scrollTop, 123, 'open chat does not scroll')
  assert.equal(s.row('worker')?.querySelector('.dm-badge'), null, 'worker unread badge clears')
  assert.equal(s.row('worker')?.classList.contains('unread'), false, 'worker unread class clears')
  assert.equal(waitingNow(noticeProjection).length, 0, 'urgent mail toolbar attention clears on click')
  assert.equal(s.row('desk')?.querySelector('.dm-badge')?.textContent, '1', 'project unread stays untouched')
  assert.equal(s.row('runner')?.querySelector('.dm-badge')?.textContent, '1', 'project member direct unread stays untouched')

  // 2) Mark project `desk` read: only its folded project-thread mail (`proj1`), NOT runner's separate DM (`runner-dm`)
  const pItems = await s.menuOn(s.row('desk'), 'desk project row')
  await s.click(pItems.find(i => i.textContent?.trim() === 'Mark read'), 'Mark read on desk')
  assert.equal(readPosts(s.server.calls).length, 2)
  assert.deepEqual((readPosts(s.server.calls)[1]!.body as { ids: string[] }).ids, ['proj1'], 'only project thread mail marked read')
  assert.equal(s.openPeer(), 'lead', 'open chat still lead')
  assert.equal(s.row('desk')?.querySelector('.dm-badge'), null, 'desk badge clears')
  assert.equal(s.row('runner')?.querySelector('.dm-badge')?.textContent, '1', 'runner direct chat stays unread')

  // 3) Mark @system read
  const sysItems = await s.menuOn(s.row(SYSTEM), 'system row')
  await s.click(sysItems.find(i => i.textContent?.trim() === 'Mark read'), 'Mark read on @system')
  assert.deepEqual((readPosts(s.server.calls)[2]!.body as { ids: string[] }).ids, ['sys1'])
  assert.equal(s.openPeer(), 'lead')
  assert.equal(s.row(SYSTEM)?.querySelector('.dm-badge'), null)

  // 4) Mark outside (@net:) chat read: clears and leaves the list cleanly without opening
  const extItems = await s.menuOn(s.row('@net:maya.e71f2b'), 'outside row')
  await s.click(extItems.find(i => i.textContent?.trim() === 'Mark read'), 'Mark read on outside chat')
  assert.deepEqual((readPosts(s.server.calls)[3]!.body as { ids: string[] }).ids, ['ext1'])
  assert.equal(s.openPeer(), 'lead')
  assert.equal(s.row('@net:maya.e71f2b'), undefined, 'no-audience outside chat leaves list once read')

  // 5) Opening worker later shows no unread divider (.dm-newmark)
  await s.click(s.row('worker'), 'open worker')
  assert.equal(s.openPeer(), 'worker')
  assert.equal(document.querySelector('.dm-newmark'), null, 'no unread divider when opening already-marked-read chat')
})

test('open chat header menu (.dm-head) shows "Mark read" first only when unread (including System), clears unread and .dm-newmark without scrolling', async (t) => {
  const s = await setup(t, {
    audiences: [grant('worker')],
    pending: [
      mail('w1', 'worker', '2026-11-29T09:10:00Z'),
      mail('s1', SYSTEM, '2026-11-29T09:12:00Z'),
    ],
  }, { active: false })

  assert.equal(s.openPeer(), 'worker')
  assert.ok(document.querySelector('.dm-newmark'), 'precondition: open unfocused unread chat shows .dm-newmark')
  const timeline = document.querySelector<HTMLElement>('.dm-timeline')!
  await readerAt(timeline, 77)

  // Header menu on unread agent chat
  const headItems = await s.menuOn(document.querySelector('.dm-head .dm-av'), 'worker header')
  assert.deepEqual(s.labelsOf(headItems), ['Mark read', 'Copy mention'], 'Mark read first in header menu')
  await s.click(headItems[0], 'Mark read from header')
  assert.equal(readPosts(s.server.calls).length, 1)
  assert.deepEqual((readPosts(s.server.calls)[0]!.body as { ids: string[] }).ids, ['w1'])
  assert.equal(document.querySelector('.dm-newmark'), null, 'open chat .dm-newmark clears')
  assert.equal(timeline.scrollTop, 77, 'header Mark read does not scroll the open chat')
  assert.equal(s.row('worker')?.querySelector('.dm-badge'), null)

  // Header menu once read: Mark read hidden
  const afterItems = await s.menuOn(document.querySelector('.dm-head .dm-av'), 'read worker header')
  assert.deepEqual(s.labelsOf(afterItems), ['Copy mention'])
  await s.closeMenu()

  // Open unread @system chat: header menu offers ['Mark read'], then nothing once read
  await s.click(s.row(SYSTEM), 'open system chat')
  assert.equal(s.openPeer(), SYSTEM)
  const sysHead = await s.menuOn(document.querySelector('.dm-head .dm-av'), 'unread system header')
  assert.deepEqual(s.labelsOf(sysHead), ['Mark read'])
  await s.click(sysHead[0], 'Mark read on system header')
  assert.deepEqual((readPosts(s.server.calls)[1]!.body as { ids: string[] }).ids, ['s1'])
  const sysAfter = await s.menuOn(document.querySelector('.dm-head .dm-av'), 'read system header')
  assert.deepEqual(s.labelsOf(sysAfter), [], 'read system header opens no menu')
})

test('control: individual message bubble menu keeps per-message "Mark as read" and never adds "Mark read"', async (t) => {
  const s = await setup(t, {
    audiences: [grant('worker')],
    pending: [mail('w1', 'worker', '2026-11-29T09:10:00Z')],
  }, { active: false, openChat: { peer: 'worker', seq: 1 } })

  const bubble = document.querySelector<HTMLElement>('.dm-msg[data-dm-entry="w1"] .dm-bubble')
  const labels = s.labelsOf(await s.menuOn(bubble, 'unread message bubble'))
  assert.equal(labels.includes('Mark as read'), true, 'existing per-message Mark as read stays')
  assert.equal(labels.includes('Mark read'), false, 'chat-level Mark read is not added to message bubbles')
})

test('failed /inbox/read restores unread state, keeps .dm-newmark and shows an error toast', async (t) => {
  const s = await setup(t, {
    audiences: [grant('worker')],
    pending: [mail('w1', 'worker', '2026-11-29T09:10:00Z')],
    refuseRead: true,
  }, { active: false })

  const headItems = await s.menuOn(document.querySelector('.dm-head .dm-av'), 'worker header')
  await s.click(headItems[0], 'Mark read when failing')
  assert.ok(s.state.toasts.some(t => /could not mark read/i.test(t)), 'error toast shown')
  assert.equal(s.row('worker')?.querySelector('.dm-badge')?.textContent, '1', 'unread badge restored on failure')
  assert.equal(unconfirmedReads('mine').all, 0, 'optimistic local read rolled back')
  assert.ok(document.querySelector('.dm-newmark'), 'unread divider preserved on failure')
})
