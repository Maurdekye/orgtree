// Chats panel Unsend for own-agent & project mail, exact composer restore,
// Ctrl/Cmd+Z in an empty box, and pure-question ask reopening
// (@ticket:orgtree/orgtree-chats-panel-unsend-for-hub-chats-mail-hu;
// USER 2026-12-06 16:48:55Z mee0ddfbe8aa9).
//
// Run:  node apps/desktop/renderer/tests/run.mjs dmunsend

import './harness'
import React from 'react'
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { UserMailbox } from '../src/App'
import { CurrentOrg } from '../src/popout'
import { CLASSIC_MAILBOX_KEY, OPEN_CHAT_ON_REPLY_KEY, setClassicMailbox } from '../src/mailboxpref'
import { resetLocalReads } from '../src/mailread'
import { resetComposerDrafts, writeComposerDraft, writeDraftList } from '../src/composerdrafts'
import { resetSubmittedAsks } from '../src/asksubmitted'
import { withoutMailTransfers } from './mailtransfers.fixture'
import { dmDraftKey } from '../src/dm/DmPanel'
import { isAlreadyReadSilent, isSilentAlreadyReadRefusal } from '../src/dm/unsend'
import { HistorySurface } from '../src/historyui'
import { HistoryController } from '../src/historycontroller'
import type { TreePayload } from '../src/types'

const W = window as unknown as Window & typeof globalThis & { orgtreeDesktop?: { platform?: string } }
if (!W.HTMLElement.prototype.scrollIntoView) W.HTMLElement.prototype.scrollIntoView = () => {}
const USER = '@user'

const node = (id: string, children: unknown[] = [], extra: Record<string, unknown> = {}) => ({
  id, title: id, tier: 'opus', model_id: 'opus', state: 'live', seat: 1, grant: 0, free: 0, ui_order: 0,
  cost_usd: 0, occupancy: null, context_window: null, charter: null, mail_pending: 0, limit_locked: false,
  last_status: null, prev_status: null, inflight_at: null, last_denials: [], turns: [], frozen: null,
  audiences_held: [], bearer_state: null, generation: 0, children, lineage: [],
  scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' }, ...extra,
})

const tree = (extra: Record<string, unknown> = {}, soloExtra: Record<string, unknown> = {}) => ({
  slug: 'mine', name: 'Mine', tiers: { opus: { name: 'Opus' } },
  roots: [
    node('solo', [], soloExtra),
    node('crew', [node('worker')], { kind: 'project', tier: 'project', audiences_held: [USER], audiences_explicit: [USER] }),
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

interface RetractResponse {
  status?: number
  body?: Record<string, unknown>
}

interface World {
  pending?: unknown[]
  delivered?: unknown[]
  sent?: unknown[]
  audiences?: unknown[]
  retractHandler?: (nid: string, mid: string) => RetractResponse | Promise<RetractResponse>
  sendHandler?: (nid: string, body: Record<string, unknown> | null) => Promise<Response> | Response
  batchHandler?: (nid: string, body: Record<string, unknown> | null) => Promise<Response> | Response
}

function makeEngine(world: World) {
  const calls: Call[] = []
  const json = (body: unknown, status = 200) =>
    new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
  const fetcher = withoutMailTransfers((async (url: RequestInfo | URL, init?: RequestInit) => {
    const path = String(url)
    const method = (init?.method ?? 'GET').toUpperCase()
    const body = typeof init?.body === 'string' ? JSON.parse(init.body) as Record<string, unknown> : null
    if (method !== 'GET') calls.push({ method, path, body })
    if (/\/audiences$/.test(path)) return json({ audiences: world.audiences ?? [grant('crew')], requests: [] })
    if (/\/inbox\/read$/.test(path)) return json({ read: 0 })
    const retract = method === 'DELETE' ? path.match(/\/nodes\/([^/]+)\/mail\/([^/?]+)$/) : null
    if (retract) {
      const nid = decodeURIComponent(retract[1]!)
      const mid = decodeURIComponent(retract[2]!)
      if (world.retractHandler) {
        const res = await world.retractHandler(nid, mid)
        if ((res.status ?? 200) >= 400) return json(res.body ?? { detail: "Already delivered, so it can't be unsent" }, res.status ?? 409)
        world.sent = (world.sent ?? []).map(m => (m as { id: string }).id === mid ? { ...(m as object), retracted: true, delivered: undefined } : m)
        return json({ retracted: mid, ...(res.body ?? {}) }, res.status ?? 200)
      }
      const row = (world.sent ?? []).find(m => (m as { id: string }).id === mid) as { body?: string } | undefined
      world.sent = (world.sent ?? []).map(m => (m as { id: string }).id === mid ? { ...(m as object), retracted: true, delivered: undefined } : m)
      return json({ retracted: mid, ...(row?.body != null ? { body: row.body } : {}) })
    }
    const sendMatch = method === 'POST' ? path.match(/\/nodes\/([^/]+)\/(message|reply)$/) : null
    if (sendMatch) {
      if (world.sendHandler) return await world.sendHandler(decodeURIComponent(sendMatch[1]!), body)
      return json({ accepted: true, id: 'm-sent-1', ref: '@mail:m-sent-1' })
    }
    const batchMatch = method === 'POST' ? path.match(/\/nodes\/([^/]+)\/batch$/) : null
    if (batchMatch) {
      if (world.batchHandler) return await world.batchHandler(decodeURIComponent(batchMatch[1]!), body)
      return json({ resolved: 'q-1', node: decodeURIComponent(batchMatch[1]!) })
    }
    if (/\/mention-candidates(\?|$)/.test(path)) return json({ items: [], next_cursor: null, nodes: [], outside: [] })
    if (/\/inbox(\?|$)/.test(path)) {
      const q = new URL(path, 'http://x').searchParams
      if (q.get('folder') === 'chat') {
        const peer = q.get('peer')!
        const received = [...(world.pending ?? []), ...(world.delivered ?? [])] as { id: string; from: string; at: string }[]
        const written = [...(world.sent ?? [])] as { id: string; to: string; at: string }[]
        const unread = new Set((world.pending ?? []).map(m => (m as { id: string }).id))
        const rows = [...received.filter(m => m.from === peer).map(m => ({ m, sent: false })), ...written.filter(m => m.to === peer).map(m => ({ m, sent: true }))]
          .sort((a, b) => (a.m.at < b.m.at ? 1 : a.m.at > b.m.at ? -1 : 0))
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

async function setup(t: TestContext, world: World, opts: { tree?: TreePayload; platform?: string } = {}) {
  setClassicMailbox(false)
  const oldFetch = globalThis.fetch
  const server = makeEngine(world)
  globalThis.fetch = server.fetcher
  const oldFocus = Object.getOwnPropertyDescriptor(document, 'hasFocus')
  Object.defineProperty(document, 'hasFocus', { value: () => true, configurable: true })
  const oldConfirm = window.confirm
  const confirms: string[] = []
  window.confirm = (text?: string) => { confirms.push(String(text)); return true }
  const oldDesktop = W.orgtreeDesktop
  if (opts.platform) W.orgtreeDesktop = { ...(oldDesktop ?? {}), platform: opts.platform }
  window.localStorage.removeItem(CLASSIC_MAILBOX_KEY)
  window.localStorage.removeItem(OPEN_CHAT_ON_REPLY_KEY)
  window.localStorage.removeItem('orgtree-dm-open:mine')
  window.sessionStorage.clear()
  resetLocalReads()
  resetComposerDrafts()
  resetSubmittedAsks()
  const state = { toasts: [] as string[], refreshed: 0 }
  let currentTree = opts.tree ?? tree()
  const renderPanel = (tr: TreePayload) => (
    <CurrentOrg.Provider value="mine">
      <UserMailbox slug="mine" tree={tr} toast={(lines) => { state.toasts.push(...lines) }}
        refresh={() => { state.refreshed++ }} close={() => {}} jumpTo={null} jumpSeq={null} />
    </CurrentOrg.Provider>
  )
  const view = await mountView(renderPanel(currentTree), el => el)
  let cleaned = false
  const unmount = async () => {
    if (cleaned) return
    cleaned = true
    await view.unmount()
    globalThis.fetch = oldFetch
    window.confirm = oldConfirm
    W.orgtreeDesktop = oldDesktop
    if (oldFocus) Object.defineProperty(document, 'hasFocus', oldFocus)
    else delete (document as unknown as Record<string, unknown>).hasFocus
    window.localStorage.removeItem(CLASSIC_MAILBOX_KEY)
    window.localStorage.removeItem(OPEN_CHAT_ON_REPLY_KEY)
    window.localStorage.removeItem('orgtree-dm-open:mine')
    resetComposerDrafts()
    resetSubmittedAsks()
  }
  t.after(unmount)
  await inAct(async () => { await flush(12) })
  const all = <T extends Element>(sel: string) => [...document.querySelectorAll<T>(sel)]
  const click = async (el: Element | null | undefined, what = 'the control') => {
    assert.ok(el, `${what} is on screen`)
    await inAct(async () => { (el as HTMLElement).click(); await flush(8) })
  }
  const openChat = async (peer: string) => {
    const row = all<HTMLElement>('.dm-row').find(r => r.dataset.dmChat === peer)
    await click(row, `chat row for ${peer}`)
  }
  const bubble = (id: string) => document.querySelector<HTMLElement>(`.dm-msg[data-dm-entry="${id}"]`)
  const openMenuOn = async (el: Element | null | undefined) => {
    assert.ok(el, 'menu target exists')
    await inAct(async () => {
      el!.dispatchEvent(new W.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 20, clientY: 20 }))
      await flush(6)
    })
    const menus = all<HTMLElement>('[role="menu"]')
    return menus.length ? menus[menus.length - 1]! : null
  }
  const closeMenu = async () => {
    await inAct(async () => { document.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); await flush(4) })
  }
  const type = async (text: string) => {
    const ta = document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')
    assert.ok(ta, 'composer textarea is on screen')
    await inAct(async () => {
      Object.getOwnPropertyDescriptor(W.HTMLTextAreaElement.prototype, 'value')?.set?.call(ta, text)
      ta.dispatchEvent(new W.Event('input', { bubbles: true }))
      await flush(2)
    })
  }
  const draft = () => document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')?.value ?? null
  const updateTree = async (tr: TreePayload) => {
    currentTree = tr
    await inAct(async () => { view.render(renderPanel(currentTree)); await flush(10) })
  }
  return { server, confirms, state, all, click, openChat, bubble, openMenuOn, closeMenu, type, draft, updateTree, unmount }
}

test('Unsend replaces Retract with Hubchat menu placement (danger, UndoIcon, bottom after sep), corner Undo button, and project waiting-job support', async (t) => {
  const world: World = {
    delivered: [mail('in-1', 'solo', '2026-12-06T10:00:00Z')],
    sent: [
      sent('u-pending', 'solo', '2026-12-06T10:01:00Z', { delivered: false }),
      sent('u-delivered', 'solo', '2026-12-06T10:02:00Z', { delivered: true }),
      sent('u-delivering', 'solo', '2026-12-06T10:03:00Z', { delivered: false, delivering: true }),
      sent('u-credit-ans', 'solo', '2026-12-06T10:04:00Z', {
        delivered: false,
        ev: {
          v: 1, variant: 'answer.batch', actor: { kind: 'user', id: USER }, engine_authored: false,
          object: { kind: 'batch', org: 'mine', id: 'q-cred', node: 'solo' },
          sections: [{ kind: 'credit', outcome: 'approved', old: 1, asked: 2, granted: 2, now: 2 }],
        },
      }),
      sent('p-wait', 'crew', '2026-12-06T10:05:00Z', { delivered: false }),
      sent('p-held', 'crew', '2026-12-06T10:06:00Z', { delivered: true, queue: { held_by: 'worker' } }),
    ],
  }
  const s = await setup(t, world)
  await s.openChat('solo')

  // Controls on solo: only u-pending gets Unsend
  const btn = (id: string) => s.bubble(id)?.querySelector<HTMLButtonElement>('button.dm-retract') ?? null
  assert.ok(btn('u-pending'), 'pending own mail has corner Unsend button')
  assert.equal(btn('u-pending')!.title, 'Unsend')
  assert.equal(btn('u-pending')!.getAttribute('aria-label'), 'Unsend')
  assert.ok(btn('u-pending')!.querySelector('svg'), 'corner Unsend button carries an icon')
  assert.equal(btn('u-delivered'), null, 'delivered mail has no Unsend button')
  assert.equal(btn('u-delivering'), null, 'delivering mail has no Unsend button')
  assert.equal(btn('u-credit-ans'), null, 'credit/scope decision mail has no Unsend button')
  assert.equal(btn('in-1'), null, 'incoming mail has no Unsend button')

  // Hover action bar stays Reply / Forward / Copy (no Unsend button inside .dm-actions)
  const hoverLabels = [...s.bubble('u-pending')!.querySelectorAll('.dm-actions button')].map(b => b.getAttribute('aria-label'))
  assert.equal(hoverLabels.includes('Unsend'), false, `hover bar stays clean (${hoverLabels.join(', ')})`)

  // Context menu on u-pending: "Unsend" is the LAST item, after a separator, danger, with UndoIcon; no "Retract (undelivered)"
  const menu = await s.openMenuOn(s.bubble('u-pending')!.querySelector('.dm-bubble'))
  assert.ok(menu, 'bubble menu opens')
  const children = [...menu!.children]
  const items = [...menu!.querySelectorAll<HTMLElement>('[role="menuitem"]')]
  const labels = items.map(i => i.textContent?.trim())
  assert.equal(labels.includes('Retract (undelivered)'), false, 'old Retract label is gone')
  assert.equal(labels[labels.length - 1], 'Unsend', `Unsend is last in menu (${labels.join(' | ')})`)
  const unsendEl = items[items.length - 1]!
  assert.ok(unsendEl.classList.contains('danger'), 'Unsend menu item uses danger styling')
  assert.ok(unsendEl.querySelector('.ctxmenu-icon svg'), 'Unsend menu item renders UndoIcon')
  assert.equal(children[children.length - 2]?.getAttribute('role'), 'separator', 'separator precedes Unsend')
  await s.closeMenu()

  // Negative controls: delivered, incoming, and credit decision bubbles have NO Unsend menu item
  for (const id of ['u-delivered', 'in-1', 'u-credit-ans']) {
    const m = await s.openMenuOn(s.bubble(id)!.querySelector('.dm-bubble'))
    const ls = m ? [...m.querySelectorAll('[role="menuitem"]')].map(i => i.textContent?.trim()) : []
    assert.equal(ls.includes('Unsend'), false, `${id} must not offer Unsend`)
    await s.closeMenu()
  }

  // Project chat: waiting project job CAN be unsent; held job cannot
  await s.openChat('crew')
  assert.ok(btn('p-wait'), 'waiting project job has corner Unsend button')
  assert.equal(btn('p-held'), null, 'held project job has no corner Unsend button')
  const pMenu = await s.openMenuOn(s.bubble('p-wait')!.querySelector('.dm-bubble'))
  const pUnsend = [...pMenu!.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(i => i.textContent?.trim() === 'Unsend')
  assert.ok(pUnsend, 'waiting project job menu has Unsend')
  await s.click(pUnsend, 'project Unsend menu item')
  assert.deepEqual(
    s.server.calls.filter(c => c.method === 'DELETE').map(c => c.path.replace(/^.*\/api/, '')),
    ['/orgs/mine/nodes/crew/mail/p-wait'],
  )
  assert.equal(s.bubble('p-wait'), null, 'unsent project job disappears cleanly')
  assert.equal(s.draft(), 'body of p-wait', 'project job text restored into composer')
})

test('Unsend restores text, attachments, mail/object/selection replies, notice & urgent — overwriting any existing draft', async (t) => {
  const selSnapshot = {
    version: 1 as const,
    selector: { part: 'body', projection: 'source-v1' as const, unit: 'unicode-scalar' as const, expected_sha256: 'abc', start: 0, end: 5 },
    revision: 1,
    excerpt: 'hello',
    prefix: '',
    suffix: '',
    state: 'exact' as const,
  }
  const world: World = {
    delivered: [
      mail('in-draft', 'solo', '2026-12-06T09:58:00Z', { body: 'existing draft reply target' }),
      mail('in-target', 'solo', '2026-12-06T09:59:00Z', { body: 'original incoming message' }),
    ],
    sent: [
      sent('u-old', 'solo', '2026-12-06T10:00:00Z', { body: 'earlier delivered message', delivered: true }),
      sent('u-rich', 'solo', '2026-12-06T10:01:00Z', {
        body: 'truncated feed body…',
        truncated: true,
        delivered: false,
        notice: true,
        urgent: true,
        urgent_reason: 'ship blocker',
        attachments: [
          { name: 'spec.md', path: 'uploads/mine/solo/u1-spec.md', bytes: 120 },
          { name: 'gone.png', path: 'uploads/mine/solo/u2-gone.png', bytes: 42 },
        ],
        replies: [
          { id: 'in-target', kind: 'mail', from: 'solo', gist: 'original incoming message' },
          { id: 'fix-login', kind: 'work_item', org: 'mine', title: 'Fix login', gist: 'docket item fix-login: Fix login' },
          { id: 'in-target', kind: 'mail', org: 'mine', selection: selSnapshot },
        ],
      }),
    ],
    retractHandler: () => ({
      body: {
        body: 'Full exact unsent text from engine',
        missing_attachments: ['gone.png'],
        missing_paths: ['uploads/mine/solo/u2-gone.png'],
      },
    }),
  }
  const s = await setup(t, world, { tree: tree({}, { dnd: true }) })
  // Seed pre-existing draft text, attachment, and reply target that MUST be overwritten
  const dk = dmDraftKey('mine', 'solo')
  writeComposerDraft(dk, {
    text: 'Draft that must be overwritten',
    attached: [{ name: 'old-draft.txt', path: 'uploads/mine/solo/old-draft.txt', bytes: 9 }],
  })
  writeDraftList(dk, ['in-draft'])
  await s.openChat('solo')
  assert.equal(s.draft(), 'Draft that must be overwritten', 'POSITIVE CONTROL: existing draft is loaded')
  assert.ok(document.querySelector('.dm-replybar-text')?.textContent?.includes('existing draft reply target'), 'POSITIVE CONTROL: existing reply target is loaded')
  assert.ok(document.querySelector('.dm-compose .attach-chip')?.textContent?.includes('old-draft.txt'), 'POSITIVE CONTROL: existing draft attachment is loaded')

  // Unsend u-rich from right-click menu
  const menu = await s.openMenuOn(s.bubble('u-rich')!.querySelector('.dm-bubble'))
  const unsendEl = [...menu!.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(i => i.textContent?.trim() === 'Unsend')
  await s.click(unsendEl, 'Unsend menu item')

  assert.deepEqual(s.confirms, [], 'no confirmation modal')
  assert.equal(s.bubble('u-rich'), null, 'unsent bubble is completely removed')
  assert.equal(s.draft(), 'Full exact unsent text from engine', 'untruncated engine body overwrote existing draft')
  const chips = s.all('.dm-compose .attach-chip').map(el => el.textContent ?? '')
  assert.equal(chips.length, 1, `only surviving attachment restored (${chips.join(' | ')})`)
  assert.ok(chips[0]!.includes('spec.md'), 'surviving attachment kept')
  const replyTexts = s.all('.dm-replybar-text').map(el => el.textContent ?? '')
  assert.deepEqual(replyTexts, ['original incoming message'], 'mail reply target overwritten with unsent message target')
  assert.ok(document.querySelector('.dm-compose')?.textContent?.includes('Fix login'), 'object reply target restored')
  assert.ok(document.querySelector('.selection-drafts')?.textContent?.includes('hello'), 'selection reply draft restored')
  assert.ok(document.querySelector('.cc-notice-toggle.armed'), 'notice toggle restored as armed')
  assert.ok(document.querySelector('.cc-composer.urgent-armed'), 'urgent option restored as armed')
  // Chat list preview falls back to earlier message
  const soloRow = s.all<HTMLElement>('.dm-row').find(r => r.dataset.dmChat === 'solo')
  assert.ok(soloRow?.textContent?.includes('earlier delivered message'), `chat list preview fell back (${soloRow?.textContent})`)
  assert.ok(s.state.toasts.includes("Message unsent — couldn't restore gone.png"), `missing attachment toast shown (${s.state.toasts.join(' | ')})`)
})

test('Unsend strips old attachment-only placeholder and keeps draft intact on closed-window refusal', async (t) => {
  const world: World = {
    sent: [
      sent('u-file-only', 'solo', '2026-12-06T10:00:00Z', {
        body: '(file attached)',
        delivered: false,
        attachments: [{ name: 'clip.txt', path: 'uploads/mine/solo/u1-clip.txt', bytes: 5 }],
      }),
      sent('u-race', 'solo', '2026-12-06T10:01:00Z', { body: 'too late', delivered: false }),
    ],
    retractHandler: (_nid, mid) => {
      if (mid === 'u-race') return { status: 409, body: { detail: "Already read, so it can't be unsent" } }
      return { body: { body: '(file attached)' } }
    },
  }
  const s = await setup(t, world)
  await s.openChat('solo')
  await s.type('keep this draft on refusal')

  // Menu Unsend on u-race -> refused 409 -> toast shows reason, bubble stays, draft untouched
  const menu = await s.openMenuOn(s.bubble('u-race')!.querySelector('.dm-bubble'))
  const unsendEl = [...menu!.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(i => i.textContent?.trim() === 'Unsend')
  await s.click(unsendEl, 'Unsend on raced message')
  assert.ok(s.bubble('u-race'), 'refused bubble stays in timeline')
  assert.equal(s.draft(), 'keep this draft on refusal', 'existing draft is NOT overwritten when unsend is refused')
  assert.ok(s.state.toasts.includes("Already read, so it can't be unsent"), `refusal toast shown (${s.state.toasts.join(' | ')})`)

  // Unsend attachment-only message -> text is empty, not "(file attached)"
  await s.click(s.bubble('u-file-only')!.querySelector('button.dm-retract'), 'corner Unsend on file-only message')
  assert.equal(s.draft(), '', 'attachment-only placeholder stripped on restore')
  assert.ok(document.querySelector('.attach-chip')?.textContent?.includes('clip.txt'), 'file chip restored')
  assert.ok(s.state.toasts.includes('Message unsent'), 'plain success toast shown')
})

test('Ctrl+Z in empty box unsends latest own message silently, never reaches past delivered, and leaves non-empty box and ArrowUp untouched', async (t) => {
  let refuseRace = false
  const world: World = {
    sent: [
      sent('u-1', 'solo', '2026-12-06T10:00:00Z', { body: 'first pending', delivered: false }),
      sent('u-2', 'solo', '2026-12-06T10:01:00Z', { body: 'second pending', delivered: false }),
    ],
    retractHandler: () => refuseRace ? { status: 409, body: { detail: "Already delivered, so it can't be unsent" } } : {},
  }
  const s = await setup(t, world, { platform: 'win32' })
  await s.openChat('solo')
  const ta = () => document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!

  // Non-empty box: Ctrl+Z does NOT trigger unsend
  await s.type('typing something')
  await inAct(async () => {
    ta().dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.equal(s.server.calls.filter(c => c.method === 'DELETE').length, 0, 'non-empty box does not unsend')

  // Clear box -> Ctrl+Z unsends latest (u-2)
  await s.type('')
  await inAct(async () => {
    ta().dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(10)
  })
  assert.deepEqual(
    s.server.calls.filter(c => c.method === 'DELETE').map(c => c.path.replace(/^.*\/api/, '')),
    ['/orgs/mine/nodes/solo/mail/u-2'],
  )
  assert.equal(s.bubble('u-2'), null, 'latest own message unsent via Ctrl+Z')
  assert.equal(s.draft(), 'second pending', 'unsent text restored into box')

  // Clear box, flip race refusal -> Ctrl+Z on u-1 MUST show the same refusal toast as the menu (never silent)
  await s.type('')
  s.state.toasts.length = 0
  refuseRace = true
  await inAct(async () => {
    ta().dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(10)
  })
  assert.equal(s.server.calls.filter(c => c.method === 'DELETE').length, 2, 'DELETE attempted for u-1')
  assert.ok(s.bubble('u-1'), 'refused bubble remains')
  assert.ok(
    s.state.toasts.includes("Already delivered, so it can't be unsent"),
    `Ctrl+Z 409 refusal must show refusal toast (${s.state.toasts.join(' | ')})`,
  )
})

test('Ctrl+Z never reaches past a delivered latest own message and shows its refusal notice even with focus outside textarea', async (t) => {
  const world: World = {
    sent: [
      sent('u-old-pending', 'solo', '2026-12-06T10:00:00Z', { body: 'older pending', delivered: false }),
      sent('u-latest-read', 'solo', '2026-12-06T10:01:00Z', { body: 'latest delivered', delivered: true }),
    ],
  }
  const s1 = await setup(t, world, { platform: 'win32' })
  await s1.openChat('solo')
  const ta1 = document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!
  await inAct(async () => {
    ta1.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.equal(s1.server.calls.filter(c => c.method === 'DELETE').length, 0, 'never reaches past delivered newest own message')
  assert.ok(s1.bubble('u-old-pending'), 'older pending bubble stays untouched')
  assert.ok(
    s1.state.toasts.includes("Already read, so it can't be unsent"),
    `Ctrl+Z on already-read latest message must show refusal toast (${s1.state.toasts.join(' | ')})`,
  )

  // Focus outside textarea (on timeline, e.g. right after clicking a bubble menu) with empty box still handles Ctrl+Z
  s1.state.toasts.length = 0
  const tl = document.querySelector<HTMLElement>('.dm-timeline')!
  tl.focus()
  await inAct(async () => {
    tl.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.ok(
    s1.state.toasts.includes("Already read, so it can't be unsent"),
    `Ctrl+Z from timeline focus must still show refusal toast (${s1.state.toasts.join(' | ')})`,
  )

  // Focus on document.body (after a portal context menu closes) still handles Ctrl+Z; search input does NOT hijack it
  s1.state.toasts.length = 0
  const search = document.querySelector<HTMLInputElement>('.dm-search')!
  search.focus()
  await inAct(async () => {
    search.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(6)
  })
  assert.deepEqual(s1.state.toasts, [], 'Ctrl+Z inside search input keeps native undo and does not trigger unsend')
  search.blur()
  await inAct(async () => {
    document.body.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.ok(
    s1.state.toasts.includes("Already read, so it can't be unsent"),
    `Ctrl+Z from document.body focus must still show refusal toast (${s1.state.toasts.join(' | ')})`,
  )

  // Durable org-history HistorySurface (mounted on window capture) must yield to open Chats modal
  // on timeline/body Ctrl+Z, while pinned Chats yields body-focused Ctrl+Z back to org history.
  Object.defineProperty(document, 'hidden', { configurable: true, value: false })
  const orgUndos: number[] = []
  const hCtrl = new HistoryController({
    read: async () => ({
      bound: 100,
      undo: { id: 9, kind: 'move', label: 'Move 9', at: '2026-12-07T10:00:00Z' },
      redo: null,
      entries: [],
    }),
    report: () => {},
    changed: () => {},
    apply: async (_dir, id) => {
      orgUndos.push(id)
      return { status: 'undone', id, label: 'Move 9', history: { bound: 100, undo: null, redo: null, entries: [] } }
    },
  })
  await hCtrl.refresh()
  const hView = await mountView(<HistorySurface controller={hCtrl} />, el => el)
  t.after(async () => { await hView.unmount(); hCtrl.dispose() })

  s1.state.toasts.length = 0
  await inAct(async () => {
    tl.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.deepEqual(orgUndos, [], 'HistorySurface must NOT steal Ctrl+Z from timeline focus in Chats')
  assert.ok(s1.state.toasts.includes("Already read, so it can't be unsent"), 'Chats refusal toast shown over HistorySurface')

  s1.state.toasts.length = 0
  await inAct(async () => {
    document.body.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.deepEqual(orgUndos, [], 'HistorySurface must NOT steal body-focused Ctrl+Z while Chats modal is open')
  assert.ok(s1.state.toasts.includes("Already read, so it can't be unsent"), 'Chats refusal toast shown on body Ctrl+Z')

  // When Chats is pinned (.modalpin-win), body-focused Ctrl+Z belongs to org history (canvas undo)
  const panelEl = document.querySelector<HTMLElement>('.dm-panel')!
  panelEl.classList.add('modalpin-win')
  s1.state.toasts.length = 0
  await inAct(async () => {
    document.body.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.deepEqual(orgUndos, [9], 'Pinned Chats yields body-focused Ctrl+Z back to org HistorySurface')
  assert.deepEqual(s1.state.toasts, [], 'Pinned Chats does not hijack body-focused Ctrl+Z')
  panelEl.classList.remove('modalpin-win')
})

test('macOS Cmd+Z unsends latest own message while Ctrl+Z does not', async (t) => {
  const world: World = {
    sent: [sent('u-mac', 'solo', '2026-12-06T10:00:00Z', { body: 'hello mac', delivered: false })],
  }
  const s = await setup(t, world, { platform: 'darwin' })
  await s.openChat('solo')
  const ta = document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!
  // Ctrl+Z on macOS must NOT trigger unsend
  await inAct(async () => {
    ta.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.equal(s.server.calls.filter(c => c.method === 'DELETE').length, 0, 'Ctrl+Z ignored on darwin')
  // Cmd+Z on macOS DOES trigger unsend
  await inAct(async () => {
    ta.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', metaKey: true, bubbles: true, cancelable: true }))
    await flush(10)
  })
  assert.deepEqual(
    s.server.calls.filter(c => c.method === 'DELETE').map(c => c.path.replace(/^.*\/api/, '')),
    ['/orgs/mine/nodes/solo/mail/u-mac'],
  )
  assert.equal(s.draft(), 'hello mac')
})

test('Ctrl+Z immediately after sending unsends an in-flight/local message once its id lands and restores replies', async (t) => {
  let resolveSend!: (r: Response) => void
  const sendPromise = new Promise<Response>(r => { resolveSend = r })
  const world: World = {
    delivered: [mail('in-q', 'solo', '2026-12-06T09:59:00Z', { body: 'question from solo' })],
    sent: [],
    sendHandler: () => sendPromise,
  }
  const s = await setup(t, world, { platform: 'win32' })
  await s.openChat('solo')
  // Reply to in-q, type text, send
  await s.click(s.bubble('in-q')!.querySelector('.dm-actions button[aria-label="Reply"]'), 'Reply hover button')
  await s.type('instant send text')
  await s.click(document.querySelector('.dm-compose .mail-reply-send'), 'Send button')
  assert.equal(s.draft(), '', 'POSITIVE CONTROL: box emptied after send')
  assert.ok(document.querySelector('.dm-msg.local'), 'POSITIVE CONTROL: local sending bubble visible')

  // Immediately press Ctrl+Z in empty box while POST is still in flight
  const ta = document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!
  await inAct(async () => {
    ta.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(4)
  })
  // Complete POST -> engine returns id m-live-9 -> DELETE /nodes/solo/mail/m-live-9 fires automatically
  await inAct(async () => {
    resolveSend(new Response(JSON.stringify({ accepted: true, id: 'm-live-9' }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
    await flush(12)
  })
  assert.deepEqual(
    s.server.calls.filter(c => c.method === 'DELETE').map(c => c.path.replace(/^.*\/api/, '')),
    ['/orgs/mine/nodes/solo/mail/m-live-9'],
  )
  assert.equal(document.querySelector('.dm-msg.local'), null, 'local bubble removed')
  assert.equal(s.draft(), 'instant send text', 'exact sent text restored')
  assert.deepEqual(s.all('.dm-replybar-text').map(el => el.textContent), ['question from solo'], 'reply target restored')
})

test('Unsending a pure-question ask answer reopens the question card pre-filled with the exact previous choices', async (t) => {
  const openAsk = {
    id: 'q-1',
    node: 'solo',
    kind: 'batch' as const,
    status: 'open' as const,
    at: '2026-12-06T10:00:00Z',
    rev: 1,
    revs: { ask: 1, credits: 1, scope: 1 },
    tabs: [
      { kind: 'question' as const, header: 'Mode', question: 'Which mode?', options: [{ label: 'Fast' }, { label: 'Safe' }], multi: false },
      { kind: 'question' as const, header: 'Notes', question: 'Any extra note?', options: [], multi: false },
    ],
    questions: [
      { header: 'Mode', question: 'Which mode?', options: [{ label: 'Fast' }, { label: 'Safe' }], multi: false },
      { header: 'Notes', question: 'Any extra note?', options: [], multi: false },
    ],
  }
  const resolvedAsk = {
    ...openAsk,
    kind: 'question' as const,
    status: 'answered' as const,
    resolved_at: '2026-12-06T10:01:00Z',
    answer_mail: 'm-ans-1',
    answer: { revs: { ask: 1 }, answers: ['Fast', 'ship after tests'] },
  }
  const answerMail = sent('m-ans-1', 'solo', '2026-12-06T10:01:00Z', {
    delivered: false,
    body: 'The user resolved your request:\n\nQ: Which mode?\nA: Fast\n\nQ: Any extra note?\nA: ship after tests',
    ev: {
      v: 1, variant: 'answer.batch', actor: { kind: 'user', id: USER }, engine_authored: false,
      object: { kind: 'batch', org: 'mine', id: 'q-1', node: 'solo' },
      sections: [{
        kind: 'ask', ask_id: 'q-1',
        questions: [
          { label: 'Mode', question: 'Which mode?', answer: 'Fast', selected: ['Fast'], options: [{ label: 'Fast' }, { label: 'Safe' }], multi: false },
          { label: 'Notes', question: 'Any extra note?', answer: 'ship after tests', selected: ['ship after tests'] },
        ],
      }],
    },
  })
  const world: World = {
    sent: [answerMail],
    retractHandler: () => ({
      body: {
        body: answerMail.body,
        reopened_ask: { id: 'q-1', answer: resolvedAsk.answer },
      },
    }),
  }
  // Start in the post-reload state (no in-memory SubmittedAsk; resolvedAsk came from tree.asks)
  const s = await setup(t, world, { tree: tree({ asks: [resolvedAsk] }) })
  await s.openChat('solo')

  // Unsend from the outgoing answer.batch bubble (or its corner button)
  const menu = await s.openMenuOn(s.bubble('m-ans-1')!.querySelector('.dm-bubble'))
  const unsendEl = [...menu!.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(i => i.textContent?.trim() === 'Unsend')
  assert.ok(unsendEl, 'pure-question answer bubble offers Unsend')
  await s.click(unsendEl, 'Unsend pure-question answer')

  // Simulate engine Change::Asks pushing the reopened open ask (rev 2)
  await s.updateTree(tree({ asks: [{ ...openAsk, rev: 2, revs: { ask: 2, credits: 2, scope: 2 } }] }))

  assert.equal(s.bubble('m-ans-1'), null, 'answer bubble removed')
  assert.equal(s.draft(), '', 'composer text box NOT polluted with engine-generated answer text')
  const openCard = document.querySelector<HTMLElement>('.dm-ask.open')
  assert.ok(openCard, 'question card reopened live')
  assert.equal(openCard!.querySelector('.ask-submit-failed'), null, 'no failed-submit error banner on reopened ask')
  const fastBtn = [...openCard!.querySelectorAll<HTMLButtonElement>('.ask-row-pick')].find(b => b.textContent?.trim() === 'Fast')
  assert.equal(fastBtn?.getAttribute('aria-pressed'), 'true', 'previous option pick restored')
  const freeInput = openCard!.querySelector<HTMLTextAreaElement>('.ask-free-response-input')
  assert.equal(freeInput?.value, 'ship after tests', 'previous free-response answer restored')
})

test('Ctrl+Z with an open context menu or dialog closes the menu without unsending or triggering org undo', async (t) => {
  const world: World = {
    sent: [sent('u-menu', 'solo', '2026-12-06T10:00:00Z', { body: 'keep me while menu is open', delivered: false })],
  }
  const s = await setup(t, world, { platform: 'win32' })
  await s.openChat('solo')

  Object.defineProperty(document, 'hidden', { configurable: true, value: false })
  const orgUndos: number[] = []
  const hCtrl = new HistoryController({
    read: async () => ({
      bound: 100,
      undo: { id: 11, kind: 'move', label: 'Move 11', at: '2026-12-07T10:00:00Z' },
      redo: null,
      entries: [],
    }),
    report: () => {},
    changed: () => {},
    apply: async (_dir, id) => {
      orgUndos.push(id)
      return { status: 'undone', id, label: 'Move 11', history: { bound: 100, undo: null, redo: null, entries: [] } }
    },
  })
  await hCtrl.refresh()
  const hView = await mountView(<HistorySurface controller={hCtrl} />, el => el)
  t.after(async () => { await hView.unmount(); hCtrl.dispose() })

  // 1) Bubble context menu open with Unsend visible: Ctrl+Z closes menu and neither unsends nor runs org undo
  const menu1 = await s.openMenuOn(s.bubble('u-menu')!.querySelector('.dm-bubble'))
  assert.ok(menu1, 'bubble menu opens')
  const labels1 = [...menu1!.querySelectorAll('[role="menuitem"]')].map(i => i.textContent?.trim())
  assert.ok(labels1.includes('Unsend'), 'POSITIVE CONTROL: Unsend visible in open menu')
  await inAct(async () => {
    menu1!.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.equal(document.querySelector('[role="menu"]'), null, 'Ctrl+Z closes the open context menu')
  assert.equal(s.server.calls.filter(c => c.method === 'DELETE').length, 0, 'Ctrl+Z with menu open must NOT unsend')
  assert.deepEqual(orgUndos, [], 'Ctrl+Z with menu open must NOT trigger durable org undo')
  assert.ok(s.bubble('u-menu'), 'message bubble remains intact')
  assert.equal(s.draft(), '', 'composer stays empty')

  // 2) Composer-owned route with context menu open: Ctrl+Z on empty textarea closes menu without unsending
  const ta = document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!
  const menu2 = await s.openMenuOn(s.bubble('u-menu')!.querySelector('.dm-bubble'))
  assert.ok(menu2, 'second bubble menu opens')
  await inAct(async () => {
    ta.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.equal(document.querySelector('[role="menu"]'), null, 'Ctrl+Z via composer route closes open context menu')
  assert.equal(s.server.calls.filter(c => c.method === 'DELETE').length, 0, 'composer Ctrl+Z with menu open must NOT unsend')
  assert.deepEqual(orgUndos, [], 'composer Ctrl+Z with menu open must NOT trigger org undo')
  assert.ok(s.bubble('u-menu'), 'message bubble remains intact after composer Ctrl+Z with menu')

  // 3) Composer-owned route with a dialog open: Ctrl+Z on empty textarea must NOT unsend
  const dlg = document.createElement('div')
  dlg.setAttribute('role', 'dialog')
  dlg.setAttribute('aria-modal', 'true')
  dlg.textContent = 'Modal dialog'
  document.body.appendChild(dlg)
  await inAct(async () => {
    ta.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  dlg.remove()
  assert.equal(s.server.calls.filter(c => c.method === 'DELETE').length, 0, 'composer Ctrl+Z with dialog open must NOT unsend')
  assert.ok(s.bubble('u-menu'), 'message bubble remains intact after composer Ctrl+Z with dialog')

  // 4) Positive control: once menu and dialog are gone, Ctrl+Z unsends u-menu normally
  await inAct(async () => {
    ta.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(10)
  })
  assert.deepEqual(
    s.server.calls.filter(c => c.method === 'DELETE').map(c => c.path.replace(/^.*\/api/, '')),
    ['/orgs/mine/nodes/solo/mail/u-menu'],
  )
  assert.equal(s.bubble('u-menu'), null, 'once menu/dialog are closed, Ctrl+Z unsends normally')
  assert.equal(s.draft(), 'keep me while menu is open', 'unsent text restored after positive control')
})

test('already-read unsend refusal is silent when read >60s ago, shows notice when <=60s or unknown, and preserves other refusals', async (t) => {
  const now = Date.now()
  const isoAgo = (sec: number) => new Date(now - sec * 1000).toISOString()

  // 1. Local read_at 90s ago: Ctrl+Z from composer, timeline, and body (with HistorySurface mounted)
  //    stays completely silent, keeps the bubble, and consumes Ctrl+Z so org undo does NOT fire.
  const world90: World = {
    sent: [sent('u-read-90', 'solo', isoAgo(120), { body: 'read 90s ago', delivered: true, read_at: isoAgo(90) })],
  }
  const s90 = await setup(t, world90, { platform: 'win32' })
  await s90.openChat('solo')
  Object.defineProperty(document, 'hidden', { configurable: true, value: false })
  const orgUndos: number[] = []
  const hCtrl = new HistoryController({
    read: async () => ({
      bound: 100,
      undo: { id: 19, kind: 'move', label: 'Move 19', at: '2026-12-07T10:00:00Z' },
      redo: null,
      entries: [],
    }),
    report: () => {},
    changed: () => {},
    apply: async (_dir, id) => {
      orgUndos.push(id)
      return { status: 'undone', id, label: 'Move 19', history: { bound: 100, undo: null, redo: null, entries: [] } }
    },
  })
  await hCtrl.refresh()
  const hView = await mountView(<HistorySurface controller={hCtrl} />, el => el)
  let hCleaned = false
  const cleanupHistory = async () => {
    if (hCleaned) return
    hCleaned = true
    await hView.unmount()
    hCtrl.dispose()
  }
  t.after(cleanupHistory)

  const ta90 = document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!
  await inAct(async () => {
    ta90.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.deepEqual(s90.state.toasts, [], 'composer Ctrl+Z on message read 90s ago must be silent')
  assert.ok(s90.bubble('u-read-90'), 'bubble stays after silent refusal')

  const tl90 = document.querySelector<HTMLElement>('.dm-timeline')!
  await inAct(async () => {
    tl90.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.deepEqual(s90.state.toasts, [], 'timeline Ctrl+Z on message read 90s ago must be silent')
  assert.deepEqual(orgUndos, [], 'silent timeline Ctrl+Z must still consume key so org undo does not run')

  await inAct(async () => {
    document.body.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.deepEqual(s90.state.toasts, [], 'body Ctrl+Z on message read 90s ago must be silent')
  assert.deepEqual(orgUndos, [], 'silent body Ctrl+Z must still consume key so org undo does not run')
  await cleanupHistory()
  await s90.unmount()

  // 2. Local read_at 10s ago -> shows "Already read, so it can't be unsent" notice
  const s10 = await setup(t, {
    sent: [sent('u-read-10', 'solo', isoAgo(30), { body: 'read 10s ago', delivered: true, read_at: isoAgo(10) })],
  }, { platform: 'win32' })
  await s10.openChat('solo')
  await inAct(async () => {
    document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!
      .dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.ok(s10.state.toasts.includes("Already read, so it can't be unsent"), `read 10s ago must show notice (${s10.state.toasts.join(' | ')})`)
  await s10.unmount()

  // 3. Unknown read_at (delivered: true without read_at) -> shows notice
  const sUnk = await setup(t, {
    sent: [sent('u-read-unk', 'solo', isoAgo(180), { body: 'read time unknown', delivered: true })],
  }, { platform: 'win32' })
  await sUnk.openChat('solo')
  await inAct(async () => {
    document.querySelector<HTMLTextAreaElement>('.dm-compose textarea')!
      .dispatchEvent(new W.KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))
    await flush(8)
  })
  assert.ok(sUnk.state.toasts.includes("Already read, so it can't be unsent"), `unknown read_at must show notice (${sUnk.state.toasts.join(' | ')})`)
  await sUnk.unmount()

  // 4. Bubble menu Unsend racing engine 409:
  //    - already_read 90s / 61s before engine `now` -> silent, bubble stays
  //    - already_read 60s / 10s / unknown read_at -> shows notice, bubble stays
  //    - already_delivered (old) -> ALWAYS shows notice, bubble stays
  const serverNow = Date.now()
  const sIso = (sec: number) => new Date(serverNow - sec * 1000).toISOString()
  const worldRace: World = {
    sent: [
      sent('u-r90', 'solo', isoAgo(200), { body: 'race 90s', delivered: false }),
      sent('u-r61', 'solo', isoAgo(199), { body: 'race 61s', delivered: false }),
      sent('u-r60', 'solo', isoAgo(198), { body: 'race 60s', delivered: false }),
      sent('u-r10', 'solo', isoAgo(197), { body: 'race 10s', delivered: false }),
      sent('u-runk', 'solo', isoAgo(196), { body: 'race unk', delivered: false }),
      sent('u-rdeliv', 'solo', isoAgo(195), { body: 'race deliv', delivered: false }),
    ],
    retractHandler: (_nid, mid) => {
      if (mid === 'u-r90') return { status: 409, body: { detail: "Already read, so it can't be unsent", reason: 'already_read', read_at: sIso(90), now: serverNow } }
      if (mid === 'u-r61') return { status: 409, body: { detail: "Already read, so it can't be unsent", reason: 'already_read', read_at: sIso(61), now: serverNow } }
      if (mid === 'u-r60') return { status: 409, body: { detail: "Already read, so it can't be unsent", reason: 'already_read', read_at: sIso(60), now: serverNow } }
      if (mid === 'u-r10') return { status: 409, body: { detail: "Already read, so it can't be unsent", reason: 'already_read', read_at: sIso(10), now: serverNow } }
      if (mid === 'u-runk') return { status: 409, body: { detail: "Already read, so it can't be unsent", reason: 'already_read', now: serverNow } }
      return { status: 409, body: { detail: "Already delivered, so it can't be unsent", reason: 'already_delivered' } }
    },
  }
  const sRace = await setup(t, worldRace, { platform: 'win32' })
  await sRace.openChat('solo')
  const clickUnsend = async (mid: string) => {
    sRace.state.toasts.length = 0
    const menu = await sRace.openMenuOn(sRace.bubble(mid)!.querySelector('.dm-bubble'))
    const item = [...menu!.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(el => el.textContent?.trim() === 'Unsend')
    assert.ok(item, `Unsend visible for ${mid}`)
    await sRace.click(item, `Unsend ${mid}`)
    await inAct(async () => { await flush(8) })
  }

  await clickUnsend('u-r90')
  assert.deepEqual(sRace.state.toasts, [], 'engine 409 already_read 90s ago must be silent')
  assert.ok(sRace.bubble('u-r90'), 'u-r90 bubble stays after silent refusal')

  await clickUnsend('u-r61')
  assert.deepEqual(sRace.state.toasts, [], 'engine 409 already_read 61s ago (server now) must be silent')
  assert.ok(sRace.bubble('u-r61'), 'u-r61 bubble stays')

  await clickUnsend('u-r60')
  assert.ok(sRace.state.toasts.includes("Already read, so it can't be unsent"), 'engine 409 already_read exactly 60s ago must show notice')

  await clickUnsend('u-r10')
  assert.ok(sRace.state.toasts.includes("Already read, so it can't be unsent"), 'engine 409 already_read 10s ago must show notice')

  await clickUnsend('u-runk')
  assert.ok(sRace.state.toasts.includes("Already read, so it can't be unsent"), 'engine 409 already_read without read_at must show notice')

  await clickUnsend('u-rdeliv')
  assert.ok(sRace.state.toasts.includes("Already delivered, so it can't be unsent"), 'engine 409 already_delivered must always show notice')

  // 5. Pure threshold & clock-skew boundary checks (including fallback read_at and non-already_read)
  const baseMs = Date.parse('2026-12-07T19:28:00.000Z')
  const isoAt = (deltaMs: number) => new Date(baseMs + deltaMs).toISOString()
  assert.equal(isAlreadyReadSilent(isoAt(-90_000), baseMs, baseMs), true)
  assert.equal(isAlreadyReadSilent(isoAt(-61_000), baseMs, baseMs), true)
  assert.equal(isAlreadyReadSilent(isoAt(-60_000), baseMs, baseMs), false)
  assert.equal(isAlreadyReadSilent(isoAt(-10_000), baseMs, baseMs), false)
  assert.equal(isAlreadyReadSilent(isoAt(5_000), baseMs, baseMs), false)
  assert.equal(isAlreadyReadSilent(null, baseMs, baseMs), false)
  assert.equal(isAlreadyReadSilent(undefined, baseMs, baseMs), false)
  assert.equal(isAlreadyReadSilent('', baseMs, baseMs), false)
  // Client clock fallback adds 5s skew tolerance (> 65_000 ms silent)
  assert.equal(isAlreadyReadSilent(isoAt(-90_000), undefined, baseMs), true)
  assert.equal(isAlreadyReadSilent(isoAt(-66_000), undefined, baseMs), true)
  assert.equal(isAlreadyReadSilent(isoAt(-62_000), undefined, baseMs), false)
  assert.equal(isAlreadyReadSilent(isoAt(-60_000), undefined, baseMs), false)
  assert.equal(isAlreadyReadSilent(isoAt(5_000), undefined, baseMs), false)
  // Fallback to local read_at when server error omits read_at; non-already_read never silenced
  assert.equal(
    isSilentAlreadyReadRefusal(Object.assign(new Error("Already read, so it can't be unsent"), { reason: 'already_read' }), isoAt(-90_000), baseMs),
    true,
  )
  assert.equal(
    isSilentAlreadyReadRefusal(Object.assign(new Error("Already read, so it can't be unsent"), { reason: 'already_read' }), undefined, baseMs),
    false,
  )
  assert.equal(
    isSilentAlreadyReadRefusal(Object.assign(new Error("Already delivered, so it can't be unsent"), { reason: 'already_delivered' }), isoAt(-90_000), baseMs),
    false,
  )
})
