// askcardlinks.test.tsx — question-card mention links and controls on a focused canvas desk.
//
// USER 2026-12-13 16:54:46Z meaf550492b80 ("these inline links to the ticket and
// presentation do nothing", docket question-cards-inline-ticket-and-doc-links-do-no):
// on a focused agent desk on the canvas, `.desk-over` sits inside `.viewport`,
// whose `onPointerDown` calls `setPointerCapture(e.pointerId)` (OrgCanvas.tsx).
// Once the viewport captures the pointer, Chromium retargets `pointerup` and
// `click` to `.viewport` instead of the pressed element. With "Wrap object
// mentions" enabled (mentionwrap.tsx), every object mention chip with a ref mark
// (`@ticket`/`@item`, `@doc`, `@app`, `@panel`, `@mail` including `@user` in
// Markdown, `@thread`) renders as `<span role="button" tabIndex={0}>`. Because
// `<AskCard>` (`.askcard`) lives outside `.msgs` and `.desk-over`'s `onPointerDown`
// guard lacked `[role="button"], [contenteditable="true"], .askcard`, pressing
// either the work-item header chip or any inline object mention chip (or clicking
// `.ask-foldrow` / `.ask-option-description`) bubbled to `.viewport` and lost its
// click — the exact sibling of commit 4c940ea7 on ProjectDesk.
//
// Also locks two missing-`refs` ask-card call sites found in the same audit:
//   - `desk.tsx`: `node.elicitations` rendered `<AskCard>` without `refs={deskRefs}`.
//   - `asks.tsx`: `CreditAsk` rendered `<FoldLine>` without `refs={refs}`.
// Plus recenter-guard parity on `.desk-over`, `NodeSquare`, and `EyeDesk`, `@user`
// context-menu parity under wrapping mentions, and the CSS two-list invariant
// (`.viewport .askcard` in styles.css).
//
// Run: node apps/desktop/renderer/tests/run.mjs askcardlinks

import {
  FakeServer, flush, inAct, installFetch, mountView, realClock, useFakeClock,
} from './harness'
import { readFileSync } from 'node:fs'
import { join as joinPath } from 'node:path'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { watchAppFeed } from '../src/appfeed'
import { resetConvos } from '../src/convo'
import { DeskChat } from '../src/canvas/desk'
import { EyeDesk, NodeSquare } from '../src/canvas/cards'
import { registerOrgInboxOpener } from '../src/canvas/agentmentions'
import { resetHubThreads, setHubThreads } from '../src/canvas/hubthreads'
import { unfoldAsk } from '../src/canvas/askfold'
import { resetSubmittedAsks } from '../src/asksubmitted'
import type { CanvasNode, MailLinkFn, WorkLinkFn } from '../src/canvas/shared'
import type { AskInfo, OpResult } from '../src/types'
import { installWrapBackend } from './mentionwrap.fixture'

type MailLinkArg = NonNullable<Parameters<MailLinkFn>[0]>
type WorkLinkArg = NonNullable<Parameters<WorkLinkFn>[0]>

declare const __SRC_DIR__: string

;(globalThis as unknown as
  { window: { Element: { prototype: Record<string, unknown> } } })
  .window.Element.prototype.scrollIntoView ??= () => {}

const noop = () => {}
const op = () => Promise.resolve({} as OpResult)

const ITEMS: Record<string, { slug: string; title: string; status: string }> = {
  'secure-hubs': {
    slug: 'secure-hubs',
    title: 'Mail hub "secure hubs": optional access tokens for orgs, Hubchat and web',
    status: 'in_progress',
  },
  'follow-up': { slug: 'follow-up', title: 'Follow-up ticket', status: 'todo' },
  'legacy-item': { slug: 'legacy-item', title: 'Legacy @item ticket', status: 'in_progress' },
  'opt-ticket': { slug: 'opt-ticket', title: 'Option description ticket', status: 'todo' },
  'options-ticket': { slug: 'options-ticket', title: 'Options tab ticket', status: 'todo' },
  'credit-ticket': { slug: 'credit-ticket', title: 'Credit request ticket', status: 'in_progress' },
  'elicit-ticket': { slug: 'elicit-ticket', title: 'Elicitation ticket', status: 'in_progress' },
}

const DOCS: Record<string, { ref: string; id: string; title: string; format: string; node: string; at: string }> = {
  'secure-hubs-decisions': {
    ref: 'secure-hubs-decisions', id: 'secure-hubs-decisions',
    title: 'Secure hubs: 7 decisions', format: 'md', node: 'coordinator-opus', at: '2026-12-13T16:50:00Z',
  },
  'opt-doc': {
    ref: 'opt-doc', id: 'opt-doc',
    title: 'Option notes doc', format: 'md', node: 'coordinator-opus', at: '2026-12-13T16:50:00Z',
  },
  'options-doc': {
    ref: 'options-doc', id: 'options-doc',
    title: 'Options details doc', format: 'md', node: 'coordinator-opus', at: '2026-12-13T16:50:00Z',
  },
  'elicit-doc': {
    ref: 'elicit-doc', id: 'elicit-doc',
    title: 'Elicitation guide', format: 'md', node: 'coordinator-opus', at: '2026-12-13T16:50:00Z',
  },
}

const APPS = [{ asked: 'monitor', id: 'monitor', name: 'Monitor App', panels: 1, running: 1 }]
const PANELS = [{ asked: 'monitor-1', id: 'monitor-1', app: 'monitor', app_name: 'Monitor App', label: 'Panel 1', open: true, running: true }]

interface OpenedCalls {
  work: WorkLinkArg[]
  doc: string[]
  jump: string[]
  mail: MailLinkArg[]
  apps: Array<Record<string, unknown>>
  threads: Array<{ peer: string; name: string }>
}

function makeNode(id: string, over: Partial<CanvasNode> = {}): CanvasNode {
  return {
    id, state: 'live', tier: 'opus', model_id: 'opus', children: [], seat: 5, grant: 20, free: 15,
    audiences_held: ['__user__'],
    scope: { permission_mode: 'default', tools: {}, add_dirs: [] },
    ...over,
  } as CanvasNode
}

function makeBatchAsk(id: string): AskInfo {
  const tab0 = {
    kind: 'question' as const,
    header: 'Secure hubs',
    work_item: 'secure-hubs',
    question: [
      'Before moving to implementation, please review @doc:orgtree/secure-hubs-decisions.',
      'Also see @ticket:orgtree/follow-up, @item:orgtree/legacy-item, @alice,',
      '@app:orgtree/monitor, @panel:orgtree/monitor-1, @mail:orgtree/node/alice/m-42,',
      '@thread:orgtree/alex.3f9c2a/auth-fix, and @user.',
    ].join(' '),
    options: [
      {
        label: 'A — Approve defaults (Recommended)',
        description: 'Matches @doc:orgtree/opt-doc and @ticket:orgtree/opt-ticket in detail.',
      },
      { label: 'B — Discuss in chat' },
    ],
  }
  const tab1 = {
    kind: 'question' as const,
    header: 'Options',
    work_item: 'options-ticket',
    question: 'Confirm the follow-up plan in @doc:orgtree/options-doc.',
    options: [{ label: 'Proceed' }, { label: 'Wait' }],
  }
  return {
    id, node: 'coordinator-opus', at: '2026-12-13T16:54:00Z', status: 'open', kind: 'batch', rev: 1,
    revs: { ask: 1 },
    tabs: [tab0, tab1],
    questions: [tab0, tab1],
    work_items: ['secure-hubs', 'options-ticket'],
  }
}

let epochSeq = 0

async function setupEnv(t: TestContext, org: string) {
  useFakeClock()
  const backend = installWrapBackend(`qcard-${++epochSeq}`)
  const hadWs = globalThis.WebSocket
  const hadFetch = globalThis.fetch
  globalThis.WebSocket = backend.Socket as unknown as typeof WebSocket

  const srv = new FakeServer()
  installFetch(srv)
  const fakeFetch = globalThis.fetch

  const opened: OpenedCalls = { work: [], doc: [], jump: [], mail: [], apps: [], threads: [] }

  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), 'http://qcard.invalid')
    const p = url.pathname
    if (p === '/api/app/records' || p === '/api/app-settings/runtime' || p === '/api/defaults') {
      return backend.fetcher(input, init)
    }
    if (p === `/api/orgs/${org}/work-item-references`) {
      const names = (url.searchParams.get('names') ?? '').split(',').filter(Boolean)
      const references = names.map(n => ITEMS[n]).filter(Boolean)
      return new Response(JSON.stringify({ references }), { status: 200, headers: { 'Content-Type': 'application/json' } })
    }
    if (p === `/api/orgs/${org}/documents`) {
      const refs = (url.searchParams.get('refs') ?? '').split(',').filter(Boolean)
      const list = refs.map(r => DOCS[r]).filter(Boolean)
      return new Response(JSON.stringify({ refs: list }), { status: 200, headers: { 'Content-Type': 'application/json' } })
    }
    if (p === `/api/orgs/${org}/apps`) {
      if (init?.method === 'POST') {
        const body = JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>
        opened.apps.push(body)
        return new Response(JSON.stringify({ ok: true }), { status: 200, headers: { 'Content-Type': 'application/json' } })
      }
      const raw = url.searchParams.get('request') ?? '{}'
      const parsed = JSON.parse(raw) as { action?: string }
      if (parsed.action === 'refs') {
        return new Response(JSON.stringify({ apps: APPS, panels: PANELS }), { status: 200, headers: { 'Content-Type': 'application/json' } })
      }
      return new Response(JSON.stringify({ apps: [], panels: [] }), { status: 200, headers: { 'Content-Type': 'application/json' } })
    }
    const mailMatch = new RegExp(`^/api/orgs/${org}/mail/(user|org|node)/([^/]+)$`).exec(p)
    if (mailMatch) {
      const id = decodeURIComponent(mailMatch[2]!)
      return new Response(JSON.stringify({
        found: true,
        mail: { id, from: 'alice', to: 'coordinator-opus', kind: 'message', body: 'Mail body preview', at: '2026-12-13T16:40:00Z' },
      }), { status: 200, headers: { 'Content-Type': 'application/json' } })
    }
    if (p === `/api/orgs/${org}/org_inbox/threads`) {
      return new Response(JSON.stringify({
        threads: [{ peer: 'alex.3f9c2a', name: 'auth-fix', open: true, known: true }],
      }), { status: 200, headers: { 'Content-Type': 'application/json' } })
    }
    return fakeFetch(input, init)
  }) as typeof fetch

  setHubThreads(org, {
    threads: [{
      peer: 'alex.3f9c2a', name: 'auth-fix', open: true, hubs: [], known: true,
      binder: null, weak: [], listening: false, active_now: false, peer_active_now: false,
    }],
  })
  const unregisterInbox = registerOrgInboxOpener({
    closed: false,
    open: noop,
    openThread: (peer, name) => { opened.threads.push({ peer, name }) },
  })
  const stopFeed = watchAppFeed(() => {})

  t.after(() => {
    stopFeed()
    unregisterInbox()
    resetHubThreads()
    resetConvos()
    resetSubmittedAsks()
    globalThis.WebSocket = hadWs
    globalThis.fetch = hadFetch
    document.documentElement.classList.remove('wrap-object-mentions')
    realClock()
  })

  return { backend, opened }
}

/** Chromium pointer-capture stand-in matching OrgCanvas.tsx `onPointerDown` +
 *  `projectlisteners.test.tsx` §7: if `pointerdown` bubbles up to `.viewport`,
 *  the viewport captures the pointer and `click` lands on the viewport instead
 *  of the pressed descendant. */
async function pressAndClick(
  target: HTMLElement,
  standIn: HTMLElement,
  isCaptured: () => boolean,
  resetCaptured: () => void,
): Promise<boolean> {
  resetCaptured()
  await inAct(async () => {
    target.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, cancelable: true, button: 0 }))
    const dest = isCaptured() ? standIn : target
    dest.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }))
    await flush(6)
  })
  return isCaptured()
}

test('§1 focused canvas desk: work-item header chip and every inline mention kind in an open question card open their target under wrap-object-mentions (USER 2026-12-13 meaf550492b80)', async (t) => {
  const org = 'orgtree'
  const askId = 'ask-secure-hubs-1'
  const { backend, opened } = await setupEnv(t, org)
  t.after(() => unfoldAsk(org, askId))

  const coord = makeNode('coordinator-opus', { ask: makeBatchAsk(askId) })
  const alice = makeNode('alice', { parent: 'coordinator-opus' })
  const map = new Map<string, CanvasNode>([[coord.id, coord], [alice.id, alice]])

  let captured = false
  let recenterCalls = 0
  const view = await mountView(
    <div className="viewport-stand-in" onPointerDown={() => { captured = true }}>
      <DeskChat node={coord} map={map} op={op} slug={org} toast={noop}
        onRecenter={() => { recenterCalls++ }}
        onWorkLink={(target) => { if (target) opened.work.push(target) }}
        onOpenDoc={(id) => { opened.doc.push(id) }}
        onJump={(id) => { opened.jump.push(id) }}
        onMailLink={(target) => { if (target) opened.mail.push(target) }} />
    </div>,
    el => el,
  )
  t.after(() => view.unmount())

  await inAct(async () => { await flush(10); backend.emit(true); await flush(10) })
  assert.equal(document.documentElement.classList.contains('wrap-object-mentions'), true,
    'POSITIVE CONTROL: wrap-object-mentions is active')

  const standIn = view.el.querySelector<HTMLElement>('.viewport-stand-in')!
  const card = view.el.querySelector<HTMLElement>('.askcard')!
  assert.ok(card, 'POSITIVE CONTROL: open AskCard mounted on focused canvas desk')

  const clickTarget = (el: HTMLElement) =>
    pressAndClick(el, standIn, () => captured, () => { captured = false })

  // 1. Work-item header chip (the exact first broken chip in the screenshot)
  const headerChip = card.querySelector<HTMLElement>('.ask-q-head .ref-chip.ref-item.ref-ready')
  assert.ok(headerChip, 'POSITIVE CONTROL: work-item header chip resolved to ready')
  assert.equal(headerChip!.tagName, 'SPAN', 'POSITIVE CONTROL: wrapping work-item header chip is a <span>')
  assert.equal(headerChip!.getAttribute('role'), 'button', 'POSITIVE CONTROL: with role="button"')
  assert.match(headerChip!.textContent ?? '', /Mail hub "secure hubs"/)
  assert.equal(await clickTarget(headerChip!), false, 'work-item header chip press must not be captured by viewport')
  assert.deepEqual(opened.work, [{ slug: 'secure-hubs' }], 'work-item header chip opens its docket item')

  // 2. Inline @doc presentation chip (the exact second broken chip in the screenshot)
  const docChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@doc:orgtree/secure-hubs-decisions"]')
  assert.ok(docChip, 'POSITIVE CONTROL: inline @doc chip rendered')
  assert.equal(docChip!.getAttribute('data-ref-outcome'), 'ready')
  assert.equal(docChip!.tagName, 'SPAN', 'POSITIVE CONTROL: wrapping @doc chip is a <span role="button">')
  assert.equal(docChip!.getAttribute('role'), 'button')
  assert.equal(await clickTarget(docChip!), false, 'inline @doc chip press must not be captured by viewport')
  assert.deepEqual(opened.doc, ['secure-hubs-decisions'], 'inline @doc chip opens its presentation')

  // 3. Inline @ticket, @item, @agent, @app, @panel, @mail, @thread, @user chips
  const ticketChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@ticket:orgtree/follow-up"]')!
  assert.ok(ticketChip && ticketChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: inline @ticket wrapping chip')
  assert.equal(await clickTarget(ticketChip), false, 'inline @ticket must not be captured')
  assert.deepEqual(opened.work.map(w => w.slug), ['secure-hubs', 'follow-up'])

  const itemChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@item:orgtree/legacy-item"]')!
  assert.ok(itemChip && itemChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: inline @item wrapping chip')
  assert.equal(await clickTarget(itemChip), false, 'inline @item must not be captured')
  assert.deepEqual(opened.work.map(w => w.slug), ['secure-hubs', 'follow-up', 'legacy-item'])

  const agentChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@alice"]')!
  assert.ok(agentChip, 'POSITIVE CONTROL: inline @alice chip rendered')
  assert.equal(await clickTarget(agentChip), false, 'inline @agent must not be captured')
  assert.deepEqual(opened.jump, ['alice'], 'inline @agent jumps to alice')

  const appChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@app:orgtree/monitor"]')!
  assert.ok(appChip && appChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: inline @app wrapping chip')
  assert.equal(await clickTarget(appChip), false, 'inline @app must not be captured')
  assert.equal(opened.apps.some(a => a.action === 'panel_open' && a.app === 'monitor'), true, 'inline @app opens app panel')

  const panelChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@panel:orgtree/monitor-1"]')!
  assert.ok(panelChip && panelChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: inline @panel wrapping chip')
  assert.equal(await clickTarget(panelChip), false, 'inline @panel must not be captured')
  assert.equal(opened.apps.some(a => a.action === 'panel_open' && a.panel === 'monitor-1'), true, 'inline @panel opens panel')

  const mailChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@mail:orgtree/node/alice/m-42"]')!
  assert.ok(mailChip && mailChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: inline @mail wrapping chip')
  assert.equal(await clickTarget(mailChip), false, 'inline @mail must not be captured')
  assert.equal(opened.mail.some(m => m.to === 'alice' && m.id === 'm-42'), true, 'inline @mail opens mail')

  const threadChip = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@thread:orgtree/alex.3f9c2a/auth-fix"]')!
  assert.ok(threadChip && threadChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: inline @thread wrapping chip')
  assert.equal(await clickTarget(threadChip), false, 'inline @thread must not be captured')
  assert.deepEqual(opened.threads, [{ peer: '@net:alex.3f9c2a', name: 'auth-fix' }], 'inline @thread opens thread')

  const userChip = card.querySelector<HTMLElement>('.ask-q [data-user-identity]')!
  assert.ok(userChip && userChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: inline @user wrapping chip')
  assert.equal(await clickTarget(userChip), false, 'inline @user must not be captured')
  assert.equal(opened.mail.some(m => m.to === 'user_inbox' && m.id === '@user'), true, 'inline @user opens user inbox')

  // @user right-click context menu still offers "Open inbox" when rendered as <span role="button">
  await inAct(async () => {
    userChip.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }))
    await flush(4)
  })
  const menuItems = [...document.querySelectorAll<HTMLElement>('.ctxmenu button, .ctxmenu [role="menuitem"]')].map(b => b.textContent?.trim() ?? '')
  assert.equal(menuItems.some(label => /Open inbox/i.test(label)), true,
    `@user right-click menu keeps "Open inbox" under wrap-object-mentions (got: ${JSON.stringify(menuItems)})`)
  await inAct(async () => {
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await flush(2)
  })

  // 4. Option description chips open target WITHOUT picking the option; plain description click picks the option without viewport capture
  const tabBtns = [...card.querySelectorAll<HTMLButtonElement>('.ask-tabbtn')]
  assert.equal(tabBtns.length, 2, 'POSITIVE CONTROL: two batch tabs')
  const optRow = card.querySelector<HTMLElement>('.ask-row')!
  const optDesc = optRow.querySelector<HTMLElement>('.ask-option-description')!
  const optDocChip = optDesc.querySelector<HTMLElement>('[data-ref-token="@doc:orgtree/opt-doc"]')!
  const optTicketChip = optDesc.querySelector<HTMLElement>('[data-ref-token="@ticket:orgtree/opt-ticket"]')!
  assert.ok(optDocChip && optDocChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: option description @doc chip')
  assert.ok(optTicketChip && optTicketChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: option description @ticket chip')
  assert.equal(await clickTarget(optDocChip), false, 'option @doc chip press not captured')
  assert.equal(await clickTarget(optTicketChip), false, 'option @ticket chip press not captured')
  assert.equal(opened.doc.includes('opt-doc'), true, 'option @doc opened')
  assert.equal(opened.work.some(w => w.slug === 'opt-ticket'), true, 'option @ticket opened')
  assert.equal(optRow.classList.contains('on'), false, 'clicking chips inside option description did not pick the option')
  assert.equal(tabBtns[0]!.classList.contains('done'), false, 'clicking chips inside option description did not complete tab 0')
  assert.equal(await clickTarget(optDesc), false, 'clicking plain option description text does not bubble to viewport capture')
  // Single-select batch question marks tab 0 done and auto-advances to tab 1
  assert.equal(tabBtns[0]!.classList.contains('done'), true, 'clicking plain option description text picks the option on tab 0')
  assert.equal(await clickTarget(tabBtns[0]!), false, 'switching back to tab 0 not captured')
  assert.equal(card.querySelector<HTMLElement>('.ask-row')?.classList.contains('on'), true, 'picked option remains selected on tab 0')

  // 5. Switch to Tab 1 ("Options"): both its work-item chip and inline @doc chip open cleanly
  assert.equal(await clickTarget(tabBtns[1]!), false, 'switching to tab 1 not captured')
  const tab1Work = card.querySelector<HTMLElement>('.ask-q-head .ref-chip.ref-item.ref-ready')!
  const tab1Doc = card.querySelector<HTMLElement>('.ask-q [data-ref-token="@doc:orgtree/options-doc"]')!
  assert.ok(tab1Work && tab1Work.getAttribute('role') === 'button', 'POSITIVE CONTROL: tab 1 header work-item chip')
  assert.ok(tab1Doc && tab1Doc.getAttribute('role') === 'button', 'POSITIVE CONTROL: tab 1 inline @doc chip')
  assert.equal(await clickTarget(tab1Work), false, 'tab 1 work-item chip not captured')
  assert.equal(await clickTarget(tab1Doc), false, 'tab 1 inline @doc chip not captured')
  assert.equal(opened.work.some(w => w.slug === 'options-ticket'), true, 'tab 1 work-item opened')
  assert.equal(opened.doc.includes('options-doc'), true, 'tab 1 inline @doc opened')

  assert.equal(recenterCalls, 0, 'none of the question-card clicks triggered desk recenter')
})

test('§2 focused canvas desk: folding by header text and clicking ticket chips on folded batch & credit cards work under wrap-object-mentions', async (t) => {
  const org = 'orgtree'
  const batchId = 'ask-fold-batch-1'
  const creditId = 'ask-fold-credit-1'
  const { backend, opened } = await setupEnv(t, org)
  t.after(() => { unfoldAsk(org, batchId); unfoldAsk(org, creditId) })

  const coord = makeNode('coordinator-opus', { ask: makeBatchAsk(batchId) })
  const map = new Map<string, CanvasNode>([[coord.id, coord]])
  let captured = false
  let recenterCalls = 0
  const view = await mountView(
    <div className="viewport-stand-in" onPointerDown={() => { captured = true }}>
      <DeskChat node={coord} map={map} op={op} slug={org} toast={noop}
        onRecenter={() => { recenterCalls++ }}
        onWorkLink={(target) => { if (target) opened.work.push(target) }}
        onOpenDoc={(id) => { opened.doc.push(id) }}
        onJump={(id) => { opened.jump.push(id) }}
        onMailLink={(target) => { if (target) opened.mail.push(target) }} />
    </div>,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(10); backend.emit(true); await flush(10) })

  const standIn = view.el.querySelector<HTMLElement>('.viewport-stand-in')!
  const clickTarget = (el: HTMLElement) =>
    pressAndClick(el, standIn, () => captured, () => { captured = false })

  // Click header label text (not the chevron button) to fold the batch card
  const label = view.el.querySelector<HTMLElement>('.askcard .ask-tab-label')!
  assert.ok(label, 'POSITIVE CONTROL: ask header label present')
  assert.equal(await clickTarget(label), false, 'clicking .ask-foldrow label must not be captured by viewport')
  const body = view.el.querySelector<HTMLElement>('.askcard .ask-fold-body')!
  assert.equal(body.hidden, true, 'clicking .ask-foldrow label folds the card')

  const foldedChip = view.el.querySelector<HTMLElement>('.askcard .ask-fold-line .ref-chip.ref-item.ref-ready')!
  assert.ok(foldedChip && foldedChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: folded batch ticket chip')
  assert.equal(await clickTarget(foldedChip), false, 'folded batch ticket chip not captured')
  assert.equal(opened.work.some(w => w.slug === 'secure-hubs'), true, 'folded batch ticket chip opens ticket')
  assert.equal(body.hidden, true, 'clicking folded ticket chip keeps the card folded')

  // CreditAsk folded ticket chip (asks.tsx CreditAsk FoldLine must pass refs={refs})
  const creditAsk: AskInfo = {
    id: creditId, node: 'coordinator-opus', at: '2026-12-13T16:54:00Z', status: 'open', kind: 'credit',
    old: 5, new: 12, reason: 'Need seats for @ticket:orgtree/credit-ticket',
    work_items: ['credit-ticket'],
  }
  const creditNode = makeNode('coordinator-opus', { ask: creditAsk })
  const creditMap = new Map<string, CanvasNode>([[creditNode.id, creditNode]])
  const creditView = await mountView(
    <div className="viewport-stand-in" onPointerDown={() => { captured = true }}>
      <DeskChat node={creditNode} map={creditMap} op={op} slug={org} toast={noop}
        onRecenter={() => { recenterCalls++ }}
        onWorkLink={(target) => { if (target) opened.work.push(target) }} />
    </div>,
    el => el,
  )
  t.after(() => creditView.unmount())
  await inAct(async () => { await flush(10) })

  const creditStandIn = creditView.el.querySelector<HTMLElement>('.viewport-stand-in')!
  const clickCredit = (el: HTMLElement) =>
    pressAndClick(el, creditStandIn, () => captured, () => { captured = false })

  const creditLabel = creditView.el.querySelector<HTMLElement>('.askcard.credit .ask-tab-label')!
  assert.equal(await clickCredit(creditLabel), false, 'folding CreditAsk by label not captured')
  const creditFoldChip = creditView.el.querySelector<HTMLElement>('.askcard.credit .ask-fold-line .ref-chip.ref-item.ref-ready')
  assert.ok(creditFoldChip, 'CreditAsk FoldLine resolves its work-item chip with refs')
  assert.match(creditFoldChip!.textContent ?? '', /Credit request ticket/, 'CreditAsk FoldLine shows ticket title, not raw slug')
  assert.equal(creditFoldChip!.getAttribute('role'), 'button', 'CreditAsk folded ticket chip is interactive')
  assert.equal(await clickCredit(creditFoldChip!), false, 'CreditAsk folded ticket chip not captured')
  assert.equal(opened.work.some(w => w.slug === 'credit-ticket'), true, 'CreditAsk folded ticket chip opens its ticket')
  assert.equal(recenterCalls, 0, 'folding or clicking folded ask chips never triggers desk recenter')
})

test('§3 focused canvas desk: ElicitationAsk receives deskRefs and its inline @ticket/@doc chips open under wrap-object-mentions', async (t) => {
  const org = 'orgtree'
  const { backend, opened } = await setupEnv(t, org)
  const elicitation: AskInfo = {
    id: 'elicit-1', node: 'coordinator-opus', at: '2026-12-13T16:54:00Z', status: 'open', kind: 'elicitation',
    elicitation: {
      server: 'demo-mcp',
      mode: 'form',
      message: 'Confirm action for @ticket:orgtree/elicit-ticket per @doc:orgtree/elicit-doc.',
      expires_at: '2026-12-13T17:00:00Z',
    },
  }
  const coord = makeNode('coordinator-opus', { elicitations: [elicitation] })
  const map = new Map<string, CanvasNode>([[coord.id, coord]])

  let captured = false
  let recenterCalls = 0
  const view = await mountView(
    <div className="viewport-stand-in" onPointerDown={() => { captured = true }}>
      <DeskChat node={coord} map={map} op={op} slug={org} toast={noop}
        onRecenter={() => { recenterCalls++ }}
        onWorkLink={(target) => { if (target) opened.work.push(target) }}
        onOpenDoc={(id) => { opened.doc.push(id) }} />
    </div>,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(10); backend.emit(true); await flush(10) })

  const standIn = view.el.querySelector<HTMLElement>('.viewport-stand-in')!
  const clickTarget = (el: HTMLElement) =>
    pressAndClick(el, standIn, () => captured, () => { captured = false })

  const ticketChip = view.el.querySelector<HTMLElement>('.elicitation-card [data-ref-token="@ticket:orgtree/elicit-ticket"]')
  const docChip = view.el.querySelector<HTMLElement>('.elicitation-card [data-ref-token="@doc:orgtree/elicit-doc"]')
  assert.ok(ticketChip, 'ElicitationAsk on DeskChat renders @ticket as a mention chip (refs={deskRefs})')
  assert.ok(docChip, 'ElicitationAsk on DeskChat renders @doc as a mention chip (refs={deskRefs})')
  assert.equal(ticketChip!.getAttribute('role'), 'button')
  assert.equal(docChip!.getAttribute('role'), 'button')
  assert.equal(await clickTarget(ticketChip!), false, 'ElicitationAsk @ticket chip not captured')
  assert.equal(await clickTarget(docChip!), false, 'ElicitationAsk @doc chip not captured')
  assert.equal(opened.work.some(w => w.slug === 'elicit-ticket'), true, 'ElicitationAsk @ticket opened')
  assert.equal(opened.doc.includes('elicit-doc'), true, 'ElicitationAsk @doc opened')
  assert.equal(recenterCalls, 0, 'ElicitationAsk chip clicks never trigger desk recenter')
})

test('§4 NodeSquare and EyeDesk recenter guards ignore wrapping mention chips and .askcard controls', async (t) => {
  const org = 'orgtree'
  const askId = 'ask-recenter-guard-1'
  const { backend, opened } = await setupEnv(t, org)
  t.after(() => unfoldAsk(org, askId))

  const coord = makeNode('coordinator-opus', { ask: makeBatchAsk(askId) })
  const map = new Map<string, CanvasNode>([[coord.id, coord]])

  // Part A: Focused NodeSquare (outer canvas card that wraps DeskChat)
  let sqRecenter = 0
  let captured = false
  const sqView = await mountView(
    <div className="viewport-stand-in" onPointerDown={() => { captured = true }}>
      <NodeSquare node={coord} pos={{ x: 0, y: 0 }} lod="norm" focused dragging={false} isDrop={false}
        seats={{}} map={map} op={op} slug={org} toast={noop}
        pxc={4} zoom={1} cascadeAlloc maxTop={1000}
        onConfig={noop} onInbox={noop} onLineage={noop}
        onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop}
        onSpawn={noop} onRecenter={() => { sqRecenter++ }}
        onWorkLink={(target) => { if (target) opened.work.push(target) }}
        onOpenDoc={(id) => { opened.doc.push(id) }}
        onMailLink={(target) => { if (target) opened.mail.push(target) }}
        onJump={(id) => { opened.jump.push(id) }} />
    </div>,
    el => el,
  )
  t.after(() => sqView.unmount())
  await inAct(async () => { await flush(10); backend.emit(true); await flush(10) })

  const sqStandIn = sqView.el.querySelector<HTMLElement>('.viewport-stand-in')!
  const clickSq = (el: HTMLElement) =>
    pressAndClick(el, sqStandIn, () => captured, () => { captured = false })

  const sqDoc = sqView.el.querySelector<HTMLElement>('.askcard [data-ref-token="@doc:orgtree/secure-hubs-decisions"]')!
  const sqOptDesc = sqView.el.querySelector<HTMLElement>('.askcard .ask-option-description')!
  assert.ok(sqDoc && sqDoc.getAttribute('role') === 'button', 'POSITIVE CONTROL: NodeSquare ask @doc chip')
  assert.equal(await clickSq(sqDoc), false, 'NodeSquare ask @doc chip not captured')
  assert.equal(await clickSq(sqOptDesc), false, 'NodeSquare ask option description not captured')
  assert.equal(opened.doc.includes('secure-hubs-decisions'), true, 'NodeSquare ask @doc opened')
  assert.equal(sqRecenter, 0, 'clicking inside AskCard on focused NodeSquare never triggers NodeSquare onRecenter')

  // Part B: EyeDesk switchboard recenter guard
  localStorage.removeItem('orgtree-eyemin-' + org)
  localStorage.removeItem('orgtree-eyeseen-' + org)
  t.after(() => {
    localStorage.removeItem('orgtree-eyemin-' + org)
    localStorage.removeItem('orgtree-eyeseen-' + org)
  })
  let eyeRecenter = 0
  const eyeView = await mountView(
    <EyeDesk map={map} op={op} slug={org} toast={noop} eyeW={900} posX={() => 0}
      onRecenter={() => { eyeRecenter++ }}
      onWorkLink={(target) => { if (target) opened.work.push(target) }}
      onOpenDoc={(id) => { opened.doc.push(id) }}
      onMailLink={(target) => { if (target) opened.mail.push(target) }}
      onJump={(id) => { opened.jump.push(id) }} />,
    el => el,
  )
  t.after(() => eyeView.unmount())
  await inAct(async () => { await flush(10) })

  const eyeHeaderChip = eyeView.el.querySelector<HTMLElement>('.eye-desk .askcard .ask-q-head .ref-chip.ref-item.ref-ready')!
  const eyeOptDesc = eyeView.el.querySelector<HTMLElement>('.eye-desk .askcard .ask-option-description')!
  assert.ok(eyeHeaderChip && eyeHeaderChip.getAttribute('role') === 'button', 'POSITIVE CONTROL: EyeDesk wrapping ticket chip')
  await inAct(async () => {
    eyeHeaderChip.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }))
    eyeOptDesc.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }))
    await flush(6)
  })
  assert.equal(opened.work.some(w => w.slug === 'secure-hubs'), true, 'EyeDesk ask work-item chip opened')
  assert.equal(eyeRecenter, 0, 'clicking wrapping chip or .askcard inside EyeDesk never triggers EyeDesk onRecenter')
})

test('§5 CONTROLS: bare desk chrome still pans and recenters, and styles.css keeps the .viewport selection two-list invariant', async (t) => {
  const org = 'orgtree'
  const { backend } = await setupEnv(t, org)
  const coord = makeNode('coordinator-opus')
  const map = new Map<string, CanvasNode>([[coord.id, coord]])

  let captured = false
  let recenterCalls = 0
  const view = await mountView(
    <div className="viewport-stand-in" onPointerDown={() => { captured = true }}>
      <DeskChat node={coord} map={map} op={op} slug={org} toast={noop}
        onRecenter={() => { recenterCalls++ }} />
    </div>,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(8); backend.emit(true); await flush(6) })

  const deskHead = view.el.querySelector<HTMLElement>('.desk-over .cc-head')!
  assert.ok(deskHead, 'POSITIVE CONTROL: bare desk header chrome rendered')

  // Bare press on desk chrome MUST still reach viewport so canvas panning works
  captured = false
  await inAct(async () => {
    deskHead.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, cancelable: true, button: 0 }))
    await flush(2)
  })
  assert.equal(captured, true, 'CONTROL: bare press on desk chrome still bubbles to viewport pan')

  // Plain click on bare desk chrome MUST still recenter
  await inAct(async () => {
    deskHead.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }))
    await flush(2)
  })
  assert.equal(recenterCalls, 1, 'CONTROL: clicking bare desk chrome still recenters')

  // CSS two-list invariant (styles.css: .viewport re-enables user-select: text on every stopPropagation surface)
  const css = readFileSync(joinPath(__SRC_DIR__, 'styles.css'), 'utf8')
  assert.match(css, /\.viewport\s+\.askcard[\s\S]{0,200}user-select:\s*text/,
    'styles.css re-enables user-select: text on .viewport .askcard in step with desk.tsx onPointerDown')
})
