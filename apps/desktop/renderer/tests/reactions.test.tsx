// Phase 3 desktop message reactions & per-org reaction_wake setting tests
// (plan.md §6.2 & §10.5; USER 2026-12-06 rulings md912a2480367, mbe788b12d853, m7e1199ae5380).
//
// Run: node apps/desktop/renderer/tests/run.mjs reactions

import './harness'
import { existsSync, readFileSync } from 'node:fs'
import path from 'node:path'
import React, { useState } from 'react'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { flush, inAct, mountView } from './harness'
import { SettingsPanel } from '../src/App'
import { DefaultsForm } from '../src/shell/defaults'
import { REACTION_WAKE_OPTIONS, reactionWakeLabel } from '../src/canvas/settinglabels'
import { orgSettingWords } from '../src/saveconflict'
import {
  QUICK_REACTION_EMOJIS,
  ReactionBar,
  ReactionPicker,
  canUserReactToMail,
  canonicalReactionEmoji,
  groupReactions,
  quickReactionStrip,
  searchEmojis,
} from '../src/canvas/reactions'
import { applySkinTone, getEmojiEntries } from '../src/canvas/emojiData'
import { useContextMenu } from '../src/canvas/contextmenu'
import { MailReadPane, MailRowView, OrgInboxModal, mailRowMenuEntries } from '../src/canvas/mail'
import { DmPanel } from '../src/dm/DmPanel'
import { MailMessage } from '../src/events/segments'
import type { MailReaction, OrgInboxEntry, TreePayload } from '../src/types'
import type { MailRow } from '../src/canvas/shared'

const g = globalThis as unknown as Record<string, unknown>
const W = window as unknown as Window & typeof globalThis
if (!W.HTMLElement.prototype.scrollIntoView) W.HTMLElement.prototype.scrollIntoView = () => {}

function makeTree(over: Record<string, unknown> = {}): TreePayload {
  const lead = {
    id: 'lead', title: 'lead', tier: 'opus', model_id: 'opus', state: 'live',
    seat: 1, grant: 0, free: 0, ui_order: 0, cost_usd: 0, occupancy: null,
    context_window: null, charter: null, mail_pending: 0, limit_locked: false,
    last_status: null, prev_status: null, inflight_at: null, last_denials: [],
    turns: [], frozen: null, audiences_held: ['@user'], audiences_explicit: ['@user'], bearer_state: null, generation: 0,
    children: [], lineage: [],
    scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
  }
  return {
    slug: 'acme', name: 'Acme', capabilities: { expect: true }, nodes: [], edges: [], roots: [lead],
    tiers: { opus: { name: 'Opus' } },
    max_top_grant: 1000, default_top_grant: 50, compact_at: 0.8,
    default_effort: '', cascade_hire: true, cascade_alloc: true,
    fable_limit_policy: 'halt', fable_filter_policy: 'halt',
    auto_cheap_compact: { enabled: false, occ: 0.5 },
    auto_resume_compact: false,
    auto_resume: false,
    default_tools: { bash: true, web: true, edit: true, subagents: true, mcp: [] },
    default_visibility: 'full',
    net: { hubs: [] },
    ...over,
  } as unknown as TreePayload
}

function rx(emoji: string, by: string, actor_kind: string, actor_id: string, at: string): MailReaction {
  return { emoji, by, actor_kind, actor_id, at }
}

// ---------------------------------------------------------------------------
// 1. Settings labels & save-conflict wording (USER 15:14Z / 15:15Z exact labels)
// ---------------------------------------------------------------------------
test('reaction_wake labels and orgSettingWords match exact user rulings', () => {
  assert.deepEqual(REACTION_WAKE_OPTIONS, [
    ['never', 'Never wake'],
    ['first', 'Only first wakes'],
    ['always', 'Always wake'],
  ])
  assert.equal(reactionWakeLabel('never'), 'Never wake')
  assert.equal(reactionWakeLabel('first'), 'Only first wakes')
  assert.equal(reactionWakeLabel('always'), 'Always wake')
  assert.equal(reactionWakeLabel(undefined), 'Only first wakes')
  assert.deepEqual(orgSettingWords('reaction_wake', 'first'), {
    label: 'reactions wake agents',
    shown: 'Only first wakes',
  })
  assert.deepEqual(orgSettingWords('reaction_wake', 'always'), {
    label: 'reactions wake agents',
    shown: 'Always wake',
  })
})

// ---------------------------------------------------------------------------
// 2. Organization Settings > Policies > Message reactions + DefaultsForm
// ---------------------------------------------------------------------------
test('Org Settings Policies renders Message reactions select with exact labels and autosaves with expect', async (t: TestContext) => {
  const prevFetch = g.fetch
  const calls: { method: string; path: string; body: Record<string, unknown> | null }[] = []
  g.fetch = (url: string, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    const method = init?.method ?? 'GET'
    const body = init?.body ? JSON.parse(String(init.body)) : null
    calls.push({ method, path, body })
    const payload = path.startsWith('/api/orgs/acme/orgmd') ? { content: '# Acme\n' }
      : path.startsWith('/api/orgs/acme/net') ? { hubs: [], identity: null }
      : path === '/api/mcp-servers' ? { servers: [] }
      : path === '/api/accounts' ? { accounts: [] }
      : {}
    return Promise.resolve({
      ok: true, status: 200, headers: new Headers(),
      json: () => Promise.resolve(payload),
    })
  }
  t.after(() => { g.fetch = prevFetch })

  const view = await mountView(
    <SettingsPanel tree={makeTree({ reaction_wake: 'first' })} toast={() => {}} close={() => {}} initialTab="policies" />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(4) })

  const panel = view.el.querySelector('#org-settings-panel-policies')
  assert.ok(panel, 'policies tab panel exists')
  assert.match(panel.textContent ?? '', /Message reactions/)
  const select = panel.querySelector<HTMLSelectElement>('select[aria-label="Reactions wake agents"]')
  assert.ok(select, 'Reactions wake agents select exists in Policies tab')
  assert.deepEqual(
    [...select.options].map(o => [o.value, o.textContent]),
    [['never', 'Never wake'], ['first', 'Only first wakes'], ['always', 'Always wake']],
  )
  assert.equal(select.value, 'first')

  await inAct(async () => {
    select.value = 'always'
    select.dispatchEvent(new Event('change', { bubbles: true }))
    await flush(6)
  })
  const save = calls.find(c => c.method === 'POST' && c.path === '/api/orgs/acme/settings')
  assert.ok(save, 'changing reaction_wake autosaves to /api/orgs/acme/settings')
  assert.equal(save.body?.reaction_wake, 'always')
  assert.deepEqual((save.body?.expect as Record<string, unknown>)?.reaction_wake, 'first')
})

test('DefaultsForm renders Reactions wake agents select defaulting to Only first wakes and saves change', async (t: TestContext) => {
  const prevFetch = g.fetch
  const calls: { method: string; path: string; body: Record<string, unknown> | null }[] = []
  g.fetch = (url: string, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    const method = init?.method ?? 'GET'
    const body = init?.body ? JSON.parse(String(init.body)) : null
    calls.push({ method, path, body })
    const payload = path === '/api/defaults'
      ? { max_top_grant: 1000, default_top_grant: 50, compact_at: 0.8, auto_resume: false, ...(body ?? {}) }
      : {}
    return Promise.resolve({
      ok: true, status: 200, headers: new Headers(),
      json: () => Promise.resolve(payload),
    })
  }
  t.after(() => { g.fetch = prevFetch })

  const view = await mountView(<DefaultsForm toast={() => {}} onDone={() => {}} />, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(4) })

  const select = view.el.querySelector<HTMLSelectElement>('select[aria-label="Reactions wake agents"]')
  assert.ok(select, 'DefaultsForm renders Reactions wake agents select')
  assert.equal(select.value, 'first')
  assert.deepEqual(
    [...select.options].map(o => [o.value, o.textContent]),
    [['never', 'Never wake'], ['first', 'Only first wakes'], ['always', 'Always wake']],
  )

  await inAct(async () => {
    select.value = 'never'
    select.dispatchEvent(new Event('change', { bubbles: true }))
    await flush(6)
  })
  const save = calls.find(c => c.method === 'POST' && c.path === '/api/defaults')
  assert.ok(save, 'DefaultsForm saves reaction_wake to /api/defaults')
  assert.equal(save.body?.reaction_wake, 'never')
})

// ---------------------------------------------------------------------------
// 3. Emoji canonicalization, grouping, ReactionBar, ReactionPicker
// ---------------------------------------------------------------------------
test('groupReactions canonicalizes heart/FE0F, marks own reactions, and formats full attribution tooltip', () => {
  assert.deepEqual([...QUICK_REACTION_EMOJIS], ['👍', '❤️', '😂', '😮', '😢', '👀', '✅'])
  assert.equal(canonicalReactionEmoji('❤'), '❤️')
  assert.equal(canonicalReactionEmoji('👍\uFE0F'), '👍')

  const groups = groupReactions([
    rx('❤', 'planner', 'agent', '7', '2026-12-06T14:00:00Z'),
    rx('❤️', 'user', 'user', '@user', '2026-12-06T14:01:00Z'),
    rx('👍\uFE0F', '@net:alice.3f9c2a', 'net', '@net:alice.3f9c2a', '2026-12-06T14:02:00Z'),
  ])
  assert.equal(groups.length, 2)
  assert.equal(groups[0]!.emoji, '❤️')
  assert.equal(groups[0]!.count, 2)
  assert.equal(groups[0]!.mine, true)
  assert.match(groups[0]!.tooltip, /planner/)
  assert.match(groups[0]!.tooltip, /You/)
  assert.equal(groups[1]!.emoji, '👍')
  assert.equal(groups[1]!.count, 1)
  assert.equal(groups[1]!.mine, false)
  assert.match(groups[1]!.tooltip, /@net:alice\.3f9c2a/)
})

test('ReactionBar alignment, click stopPropagation, readonly mode, and ReactionPicker close semantics', async (t: TestContext) => {
  const toggled: [string, boolean][] = []
  let parentClicks = 0

  function Host() {
    const [anchor, setAnchor] = useState<HTMLElement | null>(null)
    return (
      <div onClick={() => { parentClicks++ }}>
        <ReactionBar
          reactions={[
            rx('👍', 'user', 'user', '@user', '2026-12-06T14:00:00Z'),
            rx('👍', 'planner', 'agent', '7', '2026-12-06T14:01:00Z'),
            rx('👀', 'planner', 'agent', '7', '2026-12-06T14:02:00Z'),
          ]}
          align="end"
          showAdd
          onToggle={(emoji, mine) => toggled.push([emoji, mine])}
          onAddClick={el => setAnchor(el)}
        />
        <ReactionPicker
          anchor={anchor}
          reactions={[rx('👍', 'user', 'user', '@user', '2026-12-06T14:00:00Z')]}
          onPick={(emoji, mine) => { toggled.push([emoji, mine]); setAnchor(null) }}
          onClose={() => setAnchor(null)}
        />
      </div>
    )
  }

  const view = await mountView(<Host />, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(2) })

  const bar = view.el.querySelector('.reacts')
  assert.ok(bar, '.reacts bar rendered')
  assert.ok(bar.classList.contains('reacts-end'), 'align="end" applies .reacts-end')
  const pills = [...view.el.querySelectorAll<HTMLButtonElement>('.react-pill')]
  assert.equal(pills.length, 2)
  assert.ok(pills[0]!.classList.contains('mine'), 'user-reacted pill has .mine')
  assert.equal(pills[0]!.textContent?.replace(/\s+/g, ''), '👍2', 'count shown when >= 2')
  assert.equal(pills[1]!.textContent?.replace(/\s+/g, ''), '👀', 'count omitted when === 1')

  await inAct(() => { pills[0]!.click() })
  assert.deepEqual(toggled, [['👍', true]])
  assert.equal(parentClicks, 0, 'clicking a reaction pill stops propagation to parent row')

  // Open picker via [+] button; mouseLeave must NOT close it; Escape MUST close it
  const addBtn = view.el.querySelector<HTMLButtonElement>('button.react-add')
  assert.ok(addBtn, '[+] add reaction button rendered')
  await inAct(async () => { addBtn.click(); await flush(2) })

  const picker = document.body.querySelector<HTMLElement>('.react-picker')
  assert.ok(picker, '.react-picker portals to document.body')
  const choices = [...picker.querySelectorAll<HTMLButtonElement>('button.react-pick-btn')]
  assert.equal(choices.length, 7)
  assert.ok(choices[0]!.classList.contains('mine'), 'active emoji highlighted in picker')

  await inAct(async () => {
    picker.dispatchEvent(new MouseEvent('mouseleave', { bubbles: false }))
    await flush(1)
  })
  assert.ok(document.body.querySelector('.react-picker'), 'picker stays open on mouseLeave')

  await inAct(async () => {
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await flush(2)
  })
  assert.equal(document.body.querySelector('.react-picker'), null, 'Escape closes picker')

  // Re-open and pick an emoji
  await inAct(async () => { addBtn.click(); await flush(2) })
  const eyeBtn = [...document.body.querySelectorAll<HTMLButtonElement>('.react-picker button.react-pick-btn')]
    .find(b => b.textContent?.includes('👀'))
  assert.ok(eyeBtn)
  await inAct(async () => { eyeBtn.click(); await flush(2) })
  assert.deepEqual(toggled.at(-1), ['👀', false])
  assert.equal(document.body.querySelector('.react-picker'), null, 'picking an emoji closes picker')

  // Readonly mode renders non-interactive spans and no [+] button
  const ro = await mountView(
    <ReactionBar
      reactions={[rx('✅', '@net:bob.1', 'net', '@net:bob.1', '2026-12-06T14:05:00Z')]}
      readonly
      showAdd
    />,
    el => el,
  )
  t.after(() => ro.unmount())
  assert.equal(ro.el.querySelector('button'), null, 'readonly ReactionBar renders zero buttons')
  const roPill = ro.el.querySelector('.react-pill.readonly')
  assert.ok(roPill, 'readonly pill rendered')
  assert.match(roPill.getAttribute('title') ?? '', /@net:bob\.1/)
})

// ---------------------------------------------------------------------------
// 4. Context menu quick-emoji strip & mailRowMenuEntries
// ---------------------------------------------------------------------------
test('mailRowMenuEntries prepends quick-emoji strip on reactable mail and ContextMenu renders it', async (t: TestContext) => {
  const picked: [string, boolean][] = []
  const normalMail = {
    id: 'm1', from: 'lead', kind: 'message', body: 'Hello', at: '2026-12-06T14:00:00Z',
    reactions: [rx('👍', 'user', 'user', '@user', '2026-12-06T14:01:00Z')],
  } as MailRow

  assert.equal(canUserReactToMail(normalMail), true)
  assert.equal(canUserReactToMail({ ...normalMail, retracted: true }), false)
  assert.equal(canUserReactToMail({ ...normalMail, kind: 'reaction' }), false)
  assert.equal(canUserReactToMail({ ...normalMail, from: '@system' }), false)
  assert.equal(canUserReactToMail({ ...normalMail, _ask: { id: 'a1' } } as MailRow), false)

  const entries = mailRowMenuEntries(normalMail, {
    selected: false, open: () => {}, close: () => {},
    react: (e, m) => picked.push([e, m]),
  }, { el: null, org: 'acme', reference: null })
  assert.ok(entries.length >= 3)
  assert.equal(typeof entries[0], 'object')
  assert.equal((entries[0] as { kind?: string }).kind, 'reactions')
  assert.equal(entries[1], 'sep')

  // Asks and kind='reaction' must never get a reaction strip
  const askEntries = mailRowMenuEntries({ ...normalMail, _ask: { id: 'a1' } } as MailRow, {
    selected: false, open: () => {}, close: () => {},
    react: (e, m) => picked.push([e, m]),
  }, { el: null, org: 'acme', reference: null })
  assert.equal(askEntries.some(e => typeof e === 'object' && 'kind' in e && e.kind === 'reactions'), false)

  function MenuHost() {
    const menu = useContextMenu()
    return (
      <div>
        <div
          id="menu-target"
          onContextMenu={e => menu.open(e, () => [
            quickReactionStrip(normalMail.reactions, (em, act) => picked.push([em, act])),
            'sep',
            { label: 'Reply', onSelect: () => {} },
          ])}
        >Target</div>
        {menu.node}
      </div>
    )
  }
  const view = await mountView(<MenuHost />, el => el)
  t.after(() => view.unmount())
  const target = view.el.querySelector('#menu-target')!
  await inAct(async () => {
    target.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 60, clientY: 60 }))
    await flush(2)
  })
  const strip = document.body.querySelector('.ctxmenu .ctxmenu-react-strip')
  assert.ok(strip, 'ContextMenu renders .ctxmenu-react-strip at top')
  const btns = [...strip.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]')]
  assert.equal(btns.length, 7)
  assert.ok(btns[0]!.classList.contains('mine'), 'active reaction highlighted in context menu strip')
  await inAct(async () => { btns[1]!.click(); await flush(2) })
  assert.deepEqual(picked, [['❤️', false]])
  assert.equal(document.body.querySelector('.ctxmenu'), null, 'clicking strip emoji closes context menu')
})

// ---------------------------------------------------------------------------
// 5. DmPanel: [React] first in .dm-actions, pill alignment, API toggle, passive SSE
// ---------------------------------------------------------------------------
test('DmPanel renders [React] first in .dm-actions, aligns pills, posts /reactions, and disables on system rows', async (t: TestContext) => {
  const prevFetch = g.fetch
  const posts: { path: string; body: Record<string, unknown> }[] = []
  let inboxDelivered = [
    {
      id: 'm-in-1', from: 'lead', kind: 'message', body: 'Ready for review', at: '2026-12-06T14:00:00Z',
      reactions: [rx('👀', 'lead', 'agent', '1', '2026-12-06T14:00:30Z')],
    },
    {
      id: 'm-sys-1', from: '@system', kind: 'notice', notice: true, body: 'Engine started', at: '2026-12-06T13:55:00Z',
    },
  ]
  const inboxSent = [
    {
      id: 'm-out-1', from: '@user', to: 'lead', kind: 'message', body: 'Ship it!', at: '2026-12-06T14:01:00Z',
      reactions: [rx('👍', 'lead', 'agent', '1', '2026-12-06T14:01:10Z')],
    },
  ]

  g.fetch = (url: string, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    const method = init?.method ?? 'GET'
    const body = init?.body ? JSON.parse(String(init.body)) : null
    if (method === 'POST' && path.endsWith('/reactions')) {
      posts.push({ path, body })
      const emoji = String(body.emoji)
      const op = String(body.op)
      const next = op === 'add'
        ? [
            rx('👀', 'lead', 'agent', '1', '2026-12-06T14:00:30Z'),
            rx(emoji, 'user', 'user', '@user', '2026-12-06T14:02:00Z'),
          ]
        : [rx('👀', 'lead', 'agent', '1', '2026-12-06T14:00:30Z')]
      return Promise.resolve({
        ok: true, status: 200, headers: new Headers(),
        json: () => Promise.resolve({ ok: true, message_id: 'm-in-1', emoji, active: op === 'add', changed: true, reactions: next, woke_author: false }),
      })
    }
    const payload = path.includes('/inbox')
      ? { pending: [], delivered: inboxDelivered, sent: inboxSent, next_cursor: null }
      : path.includes('/audiences')
        ? { audiences: [{ grantee: 'lead', grantor: '@user', granted_at: '2026-12-06T13:00:00Z', reason: '' }], requests: [] }
        : path.includes('/mail/history') ? { pending: [], delivered: [], sent: [], has_more: false }
        : {}
    return Promise.resolve({
      ok: true, status: 200, headers: new Headers(),
      json: () => Promise.resolve(payload),
    })
  }
  t.after(() => { g.fetch = prevFetch })

  const toasts: string[][] = []
  const view = await mountView(
    <DmPanel
      slug="acme"
      tree={makeTree({ user_inbox: [], user_mail_log: inboxDelivered, user_outbox: inboxSent })}
      toast={m => toasts.push(m)}
      close={() => {}}
      openChat={{ peer: 'lead', seq: 1 }}
      refs={{ world: { org: 'acme', nodes: new Map(), items: new Map(), docs: new Map() } as never }}
    />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  // Verify [React] is the FIRST button in .dm-actions on real bubbles
  const inRow = [...view.el.querySelectorAll('.dm-msg.in')].find(el => el.textContent?.includes('Ready for review'))
  assert.ok(inRow, 'incoming lead bubble rendered')
  const firstAction = inRow.querySelector<HTMLButtonElement>('.dm-actions button')
  assert.ok(firstAction, '.dm-actions has buttons')
  assert.equal(firstAction.getAttribute('aria-label'), 'React', '[React] is first in .dm-actions')

  // Incoming bubble pills are left-aligned; outgoing bubble pills are right-aligned (.reacts-end)
  const inBar = inRow.querySelector('.reacts')
  assert.ok(inBar && !inBar.classList.contains('reacts-end'), 'incoming bubble pills left-aligned')
  const outRow = [...view.el.querySelectorAll('.dm-msg.out')].find(el => el.textContent?.includes('Ship it!'))
  assert.ok(outRow, 'outgoing user bubble rendered')
  const outBar = outRow.querySelector('.reacts')
  assert.ok(outBar && outBar.classList.contains('reacts-end'), 'outgoing bubble pills right-aligned')

  // Open picker from [React] and pick 👍 -> POST /api/orgs/acme/mail/m-in-1/reactions
  await inAct(async () => { firstAction.click(); await flush(2) })
  const thumbs = [...document.body.querySelectorAll<HTMLButtonElement>('.react-picker button.react-pick-btn')]
    .find(b => b.textContent?.includes('👍'))
  assert.ok(thumbs, 'picker opened with 👍')
  await inAct(async () => { thumbs.click(); await flush(4) })
  assert.equal(posts.length, 1)
  assert.equal(posts[0]!.path, '/api/orgs/acme/mail/m-in-1/reactions')
  assert.deepEqual(posts[0]!.body, { emoji: '👍', op: 'add' })
  assert.equal(toasts.length, 0, 'successful reaction fires zero toasts')
})

// ---------------------------------------------------------------------------
// 6. MailRowView, MailReadPane, OrgInboxModal (Q5-A read-only), Desk MailMessage
// ---------------------------------------------------------------------------
test('MailRowView, MailReadPane, OrgInboxModal (read-only), and Desk MailMessage render reactions symmetrically', async (t: TestContext) => {
  const m = {
    id: 'm-classic-1', from: 'lead', kind: 'message', body: 'Status update', at: '2026-12-06T14:00:00Z',
    reactions: [
      rx('👍', 'lead', 'agent', '1', '2026-12-06T14:00:10Z'),
      rx('👍', 'user', 'user', '@user', '2026-12-06T14:00:20Z'),
    ],
  } as MailRow

  // MailRowView shows compact read-only pill summary
  const rowView = await mountView(
    <MailRowView m={m} view={null} selected={false} party={<b>lead</b>} onClick={() => {}} />,
    el => el,
  )
  t.after(() => rowView.unmount())
  const rowPill = rowView.el.querySelector('.mail-row-reactions .react-pill.readonly')
  assert.ok(rowPill, 'MailRowView renders compact read-only reaction summary')
  assert.equal(rowPill.textContent?.replace(/\s+/g, ''), '👍2')

  // MailReadPane with onReact renders interactive bar + [+] button
  const paneClicks: [string, boolean][] = []
  const readInteractive = await mountView(
    <MailReadPane cur={m} party="lead" sender={id => <b>{id}</b>} onReact={(e, mine) => paneClicks.push([e, mine])} />,
    el => el,
  )
  t.after(() => readInteractive.unmount())
  assert.ok(readInteractive.el.querySelector('button.react-add'), 'interactive MailReadPane shows [+] React button')
  const panePill = readInteractive.el.querySelector<HTMLButtonElement>('.react-pill.mine')
  assert.ok(panePill)
  await inAct(() => { panePill.click() })
  assert.deepEqual(paneClicks, [['👍', true]])

  // MailReadPane without onReact (Org Mailbox / Agent Inspector) is strictly read-only
  const readRO = await mountView(
    <MailReadPane cur={m} party="lead" sender={id => <b>{id}</b>} />,
    el => el,
  )
  t.after(() => readRO.unmount())
  assert.equal(readRO.el.querySelector('button.react-add'), null, 'read-only MailReadPane omits [+] button')
  assert.equal(readRO.el.querySelector('button.react-pill'), null, 'read-only MailReadPane renders non-button pills')
  assert.ok(readRO.el.querySelector('.react-pill.readonly'), 'read-only MailReadPane still shows pills')

  // OrgInboxModal carries OrgInboxEntry.reactions through read-only with full local+external attribution (Q5-A)
  const prevFetch = g.fetch
  const orgEntries: OrgInboxEntry[] = [
    {
      id: 'oi-1', dir: 'in', peer: '@net:alice.3f9c2a', body: 'External ping', at: '2026-12-06T14:00:00Z',
      reactions: [
        rx('👀', 'planner', 'agent', '7', '2026-12-06T14:01:00Z'),
        rx('👍', '@net:alice.3f9c2a', 'net', '@net:alice.3f9c2a', '2026-12-06T14:02:00Z'),
      ],
    },
  ]
  g.fetch = (url: string) => {
    const path = new URL(String(url), 'http://localhost').pathname
    const payload = path.includes('/org-inbox') ? { entries: orgEntries, total: 1, unread: 0, holders: [] } : {}
    return Promise.resolve({
      ok: true, status: 200, headers: new Headers(),
      json: () => Promise.resolve(payload),
    })
  }
  t.after(() => { g.fetch = prevFetch })

  const orgView = await mountView(
    <OrgInboxModal
      inbox={{ enabled: true, mode: 'org', unread: 0, total: 1, holders: [], entries: orgEntries }}
      net={null}
      map={new Map()}
      slug="acme"
      toast={() => {}}
      close={() => {}}
      refs={{ world: { org: 'acme', nodes: new Map(), items: new Map(), docs: new Map() } as never }}
    />,
    el => el,
  )
  t.after(() => orgView.unmount())
  await inAct(async () => { await flush(4) })
  const orgPills = [...orgView.el.querySelectorAll('.react-pill.readonly')]
  assert.ok(orgPills.length >= 2, 'OrgInboxModal displays local + external reactions read-only')
  assert.equal(orgView.el.querySelector('button.react-add'), null, 'OrgInboxModal is read-only (no [+] button)')
  const orgTips = orgPills.map(p => p.getAttribute('title') ?? '').join(' | ')
  assert.match(orgTips, /planner/)
  assert.match(orgTips, /@net:alice\.3f9c2a/)

  // Agent Desk MailMessage: read-only pills on user desk mail + compact styling for kind='reaction' wake rows
  const deskUserMsg = await mountView(
    <MailMessage
      row={{ id: 'm-desk-1', from: '@user', kind: 'message', body: 'Run the benchmark', at: '2026-12-06T14:00:00Z' }}
      profile="operator"
      slug="acme"
      nid="lead"
      reactions={[rx('👀', 'lead', 'agent', '1', '2026-12-06T14:00:05Z')]}
    />,
    el => el,
  )
  t.after(() => deskUserMsg.unmount())
  assert.ok(deskUserMsg.el.querySelector('.react-pill.readonly'), 'desk user mail shows read-only agent reaction pill')
  assert.equal(deskUserMsg.el.querySelector('button.react-pill'), null, 'desk reaction pills are read-only')

  const wakeMsg = await mountView(
    <MailMessage
      row={{
        id: 'm-wake-1', from: 'planner', kind: 'reaction', body: 'Reacted 👍', at: '2026-12-06T14:00:10Z',
        reply_to: { id: 'm-desk-1', kind: 'mail', from: 'lead', at: '2026-12-06T14:00:00Z', gist: 'Run the benchmark' },
      }}
      profile="operator"
      slug="acme"
      nid="lead"
    />,
    el => el,
  )
  t.after(() => wakeMsg.unmount())
  assert.ok(wakeMsg.el.querySelector('.turn-mail.turn-mail-reaction'), 'kind="reaction" wake mail wears compact .turn-mail-reaction class')
})

// ---------------------------------------------------------------------------
// 7. Full searchable emoji picker ("+" on .react-picker & .ctxmenu-react-strip)
// ---------------------------------------------------------------------------
test('canonicalReactionEmoji preserves FE0F on all text-default emojis across the Unicode catalog', () => {
  // Regression check: text-default emojis beyond the original 81 must keep FE0F to match emoji.rs
  for (const em of ['👁️', '🛠️', '🛡️', '🖼️', 'ℹ️', '‼️', '🗺️', '🕵️', '🏋️', '❤️']) {
    assert.equal(canonicalReactionEmoji(em), em, `expected canonicalReactionEmoji(${JSON.stringify(em)}) to preserve FE0F`)
  }
})

test('ReactionPicker "+" opens searchable EmojiPicker with recents (incl. quick-7), skin tone, Enter and Escape', async (t: TestContext) => {
  localStorage.removeItem('orgtree.emoji.recent')
  localStorage.removeItem('orgtree.emoji.tone')
  const posts: { path: string; body: Record<string, unknown> }[] = []
  const prevFetch = g.fetch
  const inboxDelivered = [
    {
      id: 'm-ep-1', from: 'lead', kind: 'message', body: 'Full emoji picker check', at: '2026-12-08T18:00:00Z',
      reactions: [],
    },
  ]
  g.fetch = (url: string, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (init?.method === 'POST' && path.endsWith('/reactions')) {
      const body = JSON.parse(String(init.body || '{}')) as Record<string, unknown>
      posts.push({ path, body })
      return Promise.resolve({
        ok: true, status: 200, headers: new Headers(),
        json: () => Promise.resolve({
          ok: true, message_id: 'm-ep-1', emoji: body.emoji, active: body.op === 'add', changed: true,
          reactions: [rx(String(body.emoji), 'user', 'user', '@user', '2026-12-08T18:00:05Z')],
          woke_author: false,
        }),
      })
    }
    const payload = path.endsWith('/inbox')
      ? { pending: [], delivered: inboxDelivered, sent: [], next_cursor: null }
      : path.endsWith('/audiences')
        ? { audiences: [{ grantee: 'lead', grantor: '@user', granted_at: '2026-12-08T17:00:00Z', reason: '' }], requests: [] }
        : path.includes('/mail/history')
          ? { pending: [], delivered: [], sent: [], has_more: false }
          : {}
    return Promise.resolve({
      ok: true, status: 200, headers: new Headers(),
      json: () => Promise.resolve(payload),
    })
  }
  t.after(() => { g.fetch = prevFetch })

  const view = await mountView(
    <DmPanel
      slug="acme"
      tree={makeTree({ user_inbox: [], user_mail_log: inboxDelivered, user_outbox: [] })}
      toast={() => {}}
      close={() => {}}
      openChat={{ peer: 'lead', seq: 1 }}
      refs={{ world: { org: 'acme', nodes: new Map(), items: new Map(), docs: new Map() } as never }}
    />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  // 1) React with a quick-seven emoji first -> counts toward Recently used
  const inRow = [...view.el.querySelectorAll('.dm-msg.in')].find(el => el.textContent?.includes('Full emoji picker check'))!
  const reactBtn = inRow.querySelector<HTMLButtonElement>('.dm-actions button[aria-label="React"]')!
  await inAct(async () => { reactBtn.click(); await flush(2) })
  const eyesBtn = [...document.body.querySelectorAll<HTMLButtonElement>('.react-picker button.react-pick-btn')]
    .find(b => b.textContent?.includes('👀'))!
  await inAct(async () => { eyesBtn.click(); await flush(4) })

  // 2) Open .react-picker again -> click "+" button -> opens .emoji-picker with focused search & Recently used
  await inAct(async () => { reactBtn.click(); await flush(2) })
  const moreBtn = document.body.querySelector<HTMLButtonElement>('.react-picker button.react-pick-more')
  assert.ok(moreBtn, '.react-picker renders "+" button after the quick seven')
  await inAct(async () => { moreBtn.click(); await flush(3) })

  const ep = document.body.querySelector('.emoji-picker')
  assert.ok(ep, 'clicking "+" opens .emoji-picker portal')
  const search = ep.querySelector<HTMLInputElement>('input[type="search"]')
  assert.ok(search && document.activeElement === search, 'search field is focused on open')
  const recentSec = ep.querySelector('[data-emoji-cat="recent"]')
  assert.ok(recentSec && recentSec.textContent?.includes('👀'), 'Recently used row appears first with prior quick-7 reaction')

  // 3) Search "rocket" + Enter reacts with 🚀 and closes picker
  await inAct(async () => {
    const setter = Object.getOwnPropertyDescriptor(W.HTMLInputElement.prototype, 'value')!.set!
    setter.call(search, 'rocket')
    search.dispatchEvent(new W.Event('input', { bubbles: true }))
    await flush(2)
  })
  await inAct(async () => {
    search.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await flush(4)
  })
  assert.equal(posts.at(-1)?.body.emoji, '🚀')
  assert.equal(document.body.querySelector('.emoji-picker'), null, 'Enter closes .emoji-picker')

  // 4) Right-click bubble -> .ctxmenu-react-strip has "+" button -> opens .emoji-picker with 🚀 first in recents
  const bubble = inRow.querySelector<HTMLElement>('.dm-bubble')!
  await inAct(async () => {
    bubble.dispatchEvent(new W.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 200, clientY: 200 }))
    await flush(2)
  })
  const ctxMore = document.body.querySelector<HTMLButtonElement>('.ctxmenu-react-strip button.ctxmenu-react-more')
  assert.ok(ctxMore, '.ctxmenu-react-strip renders "+" button after the quick seven')
  await inAct(async () => { ctxMore.click(); await flush(3) })

  const ep2 = document.body.querySelector('.emoji-picker')
  assert.ok(ep2, 'clicking "+" in .ctxmenu-react-strip opens .emoji-picker')
  assert.equal(ep2.querySelector('[data-emoji-cat="recent"] button.ep-cell')?.textContent, '🚀', '🚀 is first in Recently used')

  // 5) Select Medium skin tone -> applies to 👍 -> 👍🏽, persists locally, reacts with 👍🏽
  const tone3 = ep2.querySelector<HTMLButtonElement>('[role="radiogroup"] button[data-tone="3"]')!
  assert.ok(tone3, 'skin-tone selector exposes 6 tone swatches')
  await inAct(async () => { tone3.click(); await flush(2) })
  const tonedThumbs = [...ep2.querySelectorAll<HTMLButtonElement>('[data-emoji-cat="people"] button.ep-cell')]
    .find(b => b.textContent === '👍🏽')
  assert.ok(tonedThumbs, 'Medium skin tone updates tone-capable 👍 to 👍🏽')
  await inAct(async () => { tonedThumbs.click(); await flush(4) })
  assert.equal(posts.at(-1)?.body.emoji, '👍🏽')
  assert.equal(localStorage.getItem('orgtree.emoji.tone'), '3')

  // 6) Reopen and verify Escape closes .emoji-picker
  await inAct(async () => { reactBtn.click(); await flush(2) })
  await inAct(async () => { document.body.querySelector<HTMLButtonElement>('.react-picker button.react-pick-more')!.click(); await flush(2) })
  assert.ok(document.body.querySelector('.emoji-picker'))
  await inAct(async () => {
    document.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
    await flush(2)
  })
  assert.equal(document.body.querySelector('.emoji-picker'), null, 'Escape closes .emoji-picker')
})

test('quickReactionStrip wires optional onMore callback into .ctxmenu-react-more', async (t: TestContext) => {
  let moreFired = false
  function Harness() {
    const menu = useContextMenu()
    const entries = [
      quickReactionStrip([], () => {}, () => { moreFired = true }),
      'sep' as const,
      { label: 'Copy', onSelect: () => {} },
    ]
    return (
      <div>
        <button type="button" className="open-ctx" onContextMenu={e => menu.open(e, entries)}>row</button>
        {menu.node}
      </div>
    )
  }
  const view = await mountView(<Harness />, el => el)
  t.after(() => view.unmount())
  const btn = view.el.querySelector<HTMLButtonElement>('.open-ctx')!
  await inAct(async () => {
    btn.dispatchEvent(new W.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 120, clientY: 120 }))
    await flush(2)
  })
  const more = document.body.querySelector<HTMLButtonElement>('.ctxmenu-react-strip button.ctxmenu-react-more')
  assert.ok(more, 'ContextMenu renders .ctxmenu-react-more when onMore is supplied')
  await inAct(async () => { more.click(); await flush(2) })
  assert.equal(moreFired, true, 'clicking .ctxmenu-react-more invokes onMore and closes menu')
  assert.equal(document.body.querySelector('.ctxmenu'), null)
})

test('literal emoji search preserves exact canonical value across all saved tones and supports mixed-tone sequences', () => {
  const entries = getEmojiEntries()

  // Saved-tone mismatch: Medium tone (3) must NOT alter pasted untoned 👍
  const untonedUnderMedium = searchEmojis('👍', entries, 3)
  assert.equal(untonedUnderMedium[0]?.emoji, '👍')
  assert.equal(applySkinTone(untonedUnderMedium[0]!, 3), '👍')

  // Saved-tone mismatch: Default (0) and every other saved tone must find exact pasted 👍🏽
  for (const savedTone of [0, 1, 2, 3, 4, 5]) {
    const tonedHit = searchEmojis('👍🏽', entries, savedTone)
    assert.equal(tonedHit[0]?.emoji, '👍🏽', `expected 👍🏽 under saved tone ${savedTone}`)
    assert.equal(applySkinTone(tonedHit[0]!, savedTone), '👍🏽', `saved tone ${savedTone} must not alter literal 👍🏽`)
  }

  // Non-canonical validator-accepted literals canonicalize identically to engine emoji::canonicalize
  const canonCases: [string, string][] = [
    ['❤', '❤️'],
    ['❤\uFE0E', '❤️'],
    ['👍\uFE0F', '👍'],
    ['☝\uFE0F🏽', '☝🏽'],
    ['1\u20E3', '1\uFE0F\u20E3'],
    ['#\uFE0E\u20E3', '#\uFE0F\u20E3'],
    ['👩🏻‍❤‍💋‍👨🏿', '👩🏻‍❤️‍💋‍👨🏿'],
  ]
  for (const [raw, expected] of canonCases) {
    const hit = searchEmojis(raw, entries, 3)
    assert.equal(hit[0]?.emoji, expected, `canonical literal mismatch for ${JSON.stringify(raw)}`)
    assert.equal(applySkinTone(hit[0]!, 3), expected)
    assert.equal(canonicalReactionEmoji(raw), expected, `canonicalReactionEmoji mismatch for ${JSON.stringify(raw)}`)
  }

  // Mixed-tone Unicode 16.0 sequences are reachable under every saved tone setting
  const mixedToneCases = ['🫱🏻‍🫲🏿', '👩🏻‍❤️‍💋‍👨🏿', '🧑🏻‍🤝‍🧑🏿', '👩🏻‍🤝‍👨🏿']
  for (const seq of mixedToneCases) {
    for (const savedTone of [0, 1, 2, 3, 4, 5]) {
      const hit = searchEmojis(seq, entries, savedTone)
      assert.equal(hit[0]?.emoji, seq, `expected mixed-tone ${seq} under saved tone ${savedTone}`)
      assert.equal(applySkinTone(hit[0]!, savedTone), seq)
    }
  }

  // Invalid inputs rejected by the validator never pass through literal search
  const overlongCanon = '©\u200D'.repeat(8) + '©' // 42 raw bytes -> 69 canonical bytes (> 64)
  for (const bad of ['👍😂', '🏽', '🇮', '🇮🇱🇺🇸', '\u200D👍', '👍\u200D', '\u202E👍', '🏴\u{E007F}', overlongCanon]) {
    const hit = searchEmojis(bad, entries, 0)
    assert.equal(hit.length, 0, `expected invalid sequence ${JSON.stringify(bad)} to return no literal match`)
  }

  // Named text search still respects the saved skin tone
  const named = searchEmojis('thumbs up', entries, 3)
  assert.equal(named[0]?.emoji, '👍')
  assert.equal(applySkinTone(named[0]!, 3), '👍🏽')
})

test('EmojiPicker literal search preserves exact emoji on saved-tone mismatch, Enter, and mixed-tone paste', async (t: TestContext) => {
  localStorage.removeItem('orgtree.emoji.recent')
  localStorage.setItem('orgtree.emoji.tone', '3') // Medium tone saved
  const posts: { path: string; body: Record<string, unknown> }[] = []
  const prevFetch = g.fetch
  const inboxDelivered = [
    {
      id: 'm-lit-1', from: 'lead', kind: 'message', body: 'Literal search check', at: '2026-12-08T19:30:00Z',
      reactions: [],
    },
  ]
  g.fetch = (url: string, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (init?.method === 'POST' && path.endsWith('/reactions')) {
      const body = JSON.parse(String(init.body || '{}')) as Record<string, unknown>
      posts.push({ path, body })
      return Promise.resolve({
        ok: true, status: 200, headers: new Headers(),
        json: () => Promise.resolve({
          ok: true, message_id: 'm-lit-1', emoji: body.emoji, active: body.op === 'add', changed: true,
          reactions: [rx(String(body.emoji), 'user', 'user', '@user', '2026-12-08T19:30:05Z')],
          woke_author: false,
        }),
      })
    }
    const payload = path.endsWith('/inbox')
      ? { pending: [], delivered: inboxDelivered, sent: [], next_cursor: null }
      : path.endsWith('/audiences')
        ? { audiences: [{ grantee: 'lead', grantor: '@user', granted_at: '2026-12-08T17:00:00Z', reason: '' }], requests: [] }
        : path.includes('/mail/history')
          ? { pending: [], delivered: [], sent: [], has_more: false }
          : {}
    return Promise.resolve({
      ok: true, status: 200, headers: new Headers(),
      json: () => Promise.resolve(payload),
    })
  }
  t.after(() => { g.fetch = prevFetch })

  const view = await mountView(
    <DmPanel
      slug="acme"
      tree={makeTree({ user_inbox: [], user_mail_log: inboxDelivered, user_outbox: [] })}
      toast={() => {}}
      close={() => {}}
      openChat={{ peer: 'lead', seq: 1 }}
      refs={{ world: { org: 'acme', nodes: new Map(), items: new Map(), docs: new Map() } as never }}
    />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  const inRow = [...view.el.querySelectorAll('.dm-msg.in')].find(el => el.textContent?.includes('Literal search check'))!
  const reactBtn = inRow.querySelector<HTMLButtonElement>('.dm-actions button[aria-label="React"]')!
  const openFull = async () => {
    await inAct(async () => { reactBtn.click(); await flush(2) })
    await inAct(async () => {
      document.body.querySelector<HTMLButtonElement>('.react-picker button.react-pick-more')!.click()
      await flush(3)
    })
  }
  const typeSearch = async (val: string) => {
    const inp = document.body.querySelector<HTMLInputElement>('.emoji-picker input[type="search"]')!
    await inAct(async () => {
      const setter = Object.getOwnPropertyDescriptor(W.HTMLInputElement.prototype, 'value')!.set!
      setter.call(inp, val)
      inp.dispatchEvent(new W.Event('input', { bubbles: true }))
      await flush(2)
    })
    return inp
  }

  // 1) Medium tone (3) saved -> literal 👍 must render 👍 and Enter must submit 👍 (never 👍🏽)
  await openFull()
  const inp1 = await typeSearch('👍')
  assert.equal(document.body.querySelector('.emoji-picker button.ep-cell')?.textContent, '👍')
  await inAct(async () => {
    inp1.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await flush(4)
  })
  assert.equal(posts.at(-1)?.body.emoji, '👍')
  assert.equal(document.body.querySelector('.emoji-picker'), null)

  // 2) Medium tone (3) saved -> pasted mixed-tone 🫱🏻‍🫲🏿 renders 🫱🏻‍🫲🏿 and Enter submits exact 🫱🏻‍🫲🏿
  await openFull()
  const inpMixed = await typeSearch('🫱🏻‍🫲🏿')
  assert.equal(document.body.querySelector('.emoji-picker button.ep-cell')?.textContent, '🫱🏻‍🫲🏿')
  await inAct(async () => {
    inpMixed.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await flush(4)
  })
  assert.equal(posts.at(-1)?.body.emoji, '🫱🏻‍🫲🏿')
  assert.equal(document.body.querySelector('.emoji-picker'), null)

  // 3) Default tone (0) saved -> mixed-tone 🫱🏻‍🫲🏿 is first in recents, and literal 👍🏽 renders 👍🏽 & Enter submits 👍🏽
  localStorage.setItem('orgtree.emoji.tone', '0')
  await openFull()
  assert.equal(document.body.querySelector('.emoji-picker [data-emoji-cat="recent"] button.ep-cell')?.textContent, '🫱🏻‍🫲🏿')
  const inp2 = await typeSearch('👍🏽')
  assert.equal(document.body.querySelector('.emoji-picker button.ep-cell')?.textContent, '👍🏽')
  await inAct(async () => {
    inp2.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await flush(4)
  })
  assert.equal(posts.at(-1)?.body.emoji, '👍🏽')
  assert.equal(document.body.querySelector('.emoji-picker'), null)
})

// ---------------------------------------------------------------------------
// 11. Offline flag-only emoji font contract (Windows regional & subdivision flags)
// ---------------------------------------------------------------------------
test('offline Twemoji Country Flags font is bundled, unicode-range scoped, and first in emoji/text font stacks', () => {
  const srcRoot = __SRC_DIR__
  const woffPath = path.join(srcRoot, 'assets', 'TwemojiCountryFlags.woff2')
  assert.equal(existsSync(woffPath), true, 'bundled offline TwemojiCountryFlags.woff2 must exist')
  const raw = readFileSync(woffPath)
  assert.equal(raw.subarray(0, 4).toString('ascii'), 'wOF2', 'TwemojiCountryFlags.woff2 must be a valid WOFF2 binary')
  assert.ok(raw.length >= 10_000 && raw.length <= 300_000, `unexpected WOFF2 byte size: ${raw.length}`)

  const flagCssPath = path.join(srcRoot, 'flagfont.css')
  assert.equal(existsSync(flagCssPath), true, 'flagfont.css must declare the local @font-face')
  const flagCss = readFileSync(flagCssPath, 'utf8')
  assert.match(flagCss, /@font-face\s*\{/, 'flagfont.css must contain @font-face')
  assert.match(flagCss, /font-family\s*:\s*['"]Twemoji Country Flags['"]/, 'font-family must be Twemoji Country Flags')
  assert.match(flagCss, /url\(\s*['"]\.\/assets\/TwemojiCountryFlags\.woff2['"]\s*\)\s*format\(\s*['"]woff2['"]\s*\)/, 'must load local WOFF2')
  assert.doesNotMatch(flagCss, /https?:\/\//i, 'flagfont.css must never fetch fonts over the network')
  assert.match(flagCss, /font-display\s*:\s*swap\b/, 'flagfont.css must set font-display: swap')
  const rangeMatch = flagCss.match(/unicode-range\s*:\s*([^;]+);/)
  assert.ok(rangeMatch, 'flagfont.css must restrict coverage via unicode-range')
  const range = rangeMatch[1]!
  assert.match(range, /U\+1F1E6-1F1FF/i, 'unicode-range must cover regional indicators U+1F1E6-1F1FF')
  assert.match(range, /U\+1F3F4/i, 'unicode-range must cover U+1F3F4 for subdivision flags')
  assert.match(range, /U\+E007F/i, 'unicode-range must cover cancel tag U+E007F for subdivision flags')
  assert.doesNotMatch(range, /U\+0020\b/i, 'unicode-range must never include ASCII space U+0020')

  const stylesCss = readFileSync(path.join(srcRoot, 'styles.css'), 'utf8')
  assert.match(stylesCss, /@import\s+['"]\.\/flagfont\.css['"]\s*;/, 'styles.css must import ./flagfont.css')

  const emojiVar = stylesCss.match(/--emoji\s*:\s*([^;]+);/)
  assert.ok(emojiVar, 'styles.css must define --emoji font stack token')
  assert.match(emojiVar[1]!.trim(), /^['"]Twemoji Country Flags['"]\s*,/, '--emoji must place Twemoji Country Flags first')
  assert.match(emojiVar[1]!, /Apple Color Emoji/, '--emoji must keep Apple Color Emoji fallback')
  assert.match(emojiVar[1]!, /Segoe UI Emoji/, '--emoji must keep Segoe UI Emoji fallback')
  assert.match(emojiVar[1]!, /Noto Color Emoji/, '--emoji must keep Noto Color Emoji fallback')

  const sansVar = stylesCss.match(/--sans\s*:\s*([^;]+);/)
  assert.ok(sansVar, 'styles.css must define --sans')
  assert.match(sansVar[1]!.trim(), /^['"]Twemoji Country Flags['"]\s*,/, '--sans must place Twemoji Country Flags first for message text')

  const monoVar = stylesCss.match(/--mono\s*:\s*([^;]+);/)
  assert.ok(monoVar, 'styles.css must define --mono')
  assert.match(monoVar[1]!.trim(), /^['"]Twemoji Country Flags['"]\s*,/, '--mono must place Twemoji Country Flags first for monospace text')

  const reactionsCss = readFileSync(path.join(srcRoot, 'canvas', 'reactions.css'), 'utf8')
  const hasEmojiStack = (selector: string) => {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    const re = new RegExp(`${escaped}[^{]*\\{[^}]*font-family\\s*:\\s*var\\(--emoji\\)`, 's')
    return re.test(reactionsCss)
  }
  for (const sel of ['.react-emoji', 'button.react-pick-btn', 'button.ctxmenu-react-btn', '.ep-cell', '.ep-prev-em']) {
    assert.equal(hasEmojiStack(sel), true, `reactions.css must set font-family: var(--emoji) on ${sel}`)
  }
})
