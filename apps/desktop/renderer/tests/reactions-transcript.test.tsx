// reactions-transcript.test.tsx — transcript reaction-card deduplication,
// reaction-change rows, and message-card styling parity.
//
// Run: node apps/desktop/renderer/tests/run.mjs reactions-transcript

import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { useEffect } from 'react'
import { ingestStream, refreshConvo, resetConvos, useConvo } from '../src/convo'
import type { Convo } from '../src/convo'
import { isSegments } from '../src/events/wire'
import { SegmentList } from '../src/events/segments'
import { PendingMailRow } from '../src/canvas/desk'
import type { ChatMessage, ChatPayload, PendingMail } from '../src/types'

const g = globalThis as unknown as { fetch: typeof fetch }

const replyQuote = (id: string, gist: string) => ({
  kind: 'mail',
  box: 'user',
  id,
  from: 'coordinator-opus',
  at: '2026-12-07T11:25:00.000Z',
  gist,
})

function reactionMailRow(id: string, from: string, body: string, at: string, targetId = 'mb75b2b4f6ee0') {
  const rt = replyQuote(targetId, 'Orgtree 4.10.0-alpha.1 built')
  return { id, from, kind: 'reaction', body, at, notice: false, reply_to: rt, replies: [rt] }
}

function reactionPending(id: string, from: string, body: string, at: string, stage: PendingMail['stage'], delivering: boolean): PendingMail {
  const rt = replyQuote('mb75b2b4f6ee0', 'Orgtree 4.10.0-alpha.1 built')
  return { id, from, kind: 'reaction', body, at, delivering, stage, reply_to: rt, replies: [rt] } as unknown as PendingMail
}

function committedUserRow(seq: number, rowId: string, rows: unknown[], extra: Partial<ChatMessage> = {}): ChatMessage {
  return {
    role: 'user',
    row_id: rowId,
    event_id: rowId,
    seq,
    ts: '2026-12-07T11:32:00.000Z',
    text: (rows as { body?: string }[]).map(r => r.body ?? '').join('\n\n'),
    segments: [{ kind: 'mail', rows }] as unknown as ChatMessage['segments'],
    tokens: { total: 420, own: [{ id: (rows[0] as { id?: string })?.id ?? '', total: 420 }], extra: 0 },
    ...extra,
  } as unknown as ChatMessage
}

function makeChatPayload(overrides: Partial<ChatPayload>): ChatPayload {
  return {
    busy: true,
    queued: 0,
    responding: true,
    last_error: null,
    occupancy: 1200,
    messages: [],
    live: [],
    mail_pending: 0,
    pending_mail: [],
    has_older: false,
    before: null,
    after: '1:1',
    conversation_id: 'a-coord',
    ...overrides,
  } as ChatPayload
}

function TranscriptHarness({ slug, nid, onConvo }: { slug: string; nid: string; onConvo: (c: Convo) => void }) {
  const c = useConvo(slug, nid)
  useEffect(() => { onConvo(c) }, [c, onConvo])
  const chat = c.chat
  return (
    <div className="transcript-harness">
      {(chat?.messages ?? []).map((m, i) => (
        <div key={m.row_id ?? i} className="delivered-slot">
          {isSegments(m.segments, 'operator') && (
            <SegmentList segments={m.segments} profile="operator" slug={slug} nid={nid} tokens={m.tokens} />
          )}
        </div>
      ))}
      {(chat?.pending_mail ?? []).map((p, i) => (
        <PendingMailRow key={p.id ?? i} m={p} slug={slug} nid={nid} />
      ))}
    </div>
  )
}

test('incoming reaction mail shows exactly one card across pending -> delivering -> delivered (idle & both wake modes)', async (t: TestContext) => {
  const prevFetch = g.fetch
  let currentPayload = makeChatPayload({ busy: false, responding: false })
  g.fetch = (async () => new Response(JSON.stringify(currentPayload), {
    status: 200, headers: { 'Content-Type': 'application/json' },
  })) as typeof fetch
  t.after(() => {
    resetConvos()
    g.fetch = prevFetch
  })

  const SL = 'orgtree', ND = 'coordinator-opus'
  let latest: Convo | null = null
  const view = await mountView(<TranscriptHarness slug={SL} nid={ND} onConvo={c => { latest = c }} />, el => el)
  t.after(() => view.unmount())

  // Phase 1 ("first" wake mode, agent idle): reaction arrives while pending (not yet in messages) -> 1 pending card
  const firstPending = reactionPending('m-rx-first', '@user', 'Reacted 👍', '2026-12-07T11:27:22.000Z', 'queued', false)
  currentPayload = makeChatPayload({
    busy: false, responding: false, mail_pending: 1,
    pending_mail: [firstPending],
  })
  await inAct(async () => { await refreshConvo(SL, ND, { force: true }); await flush(4) })
  assert.equal(view.el.querySelectorAll('.turn-mail-reaction').length, 1, 'pending reaction renders one card')
  assert.equal(view.el.querySelectorAll('.pendrow').length, 1, 'single card is in pending state before turn starts')

  // Phase 2: turn starts — server returns m-rx-first in BOTH messages (with token count) AND pending_mail (delivering/turn)
  const firstDelivered = committedUserRow(1, 'r-1', [reactionMailRow('m-rx-first', '@user', 'Reacted 👍', '2026-12-07T11:27:22.000Z')])
  currentPayload = makeChatPayload({
    busy: true, responding: true, mail_pending: 1,
    messages: [firstDelivered],
    pending_mail: [reactionPending('m-rx-first', '@user', 'Reacted 👍', '2026-12-07T11:27:22.000Z', 'turn', true)],
  })
  await inAct(async () => { await refreshConvo(SL, ND, { force: true }); await flush(4) })
  assert.equal(latest?.chat?.pending_mail.length, 0, 'already-committed reaction mail must be stripped from pending_mail')
  assert.equal(view.el.querySelectorAll('.turn-mail-reaction').length, 1, 'delivered reaction must NOT duplicate beside a queued-for-this-turn card')
  assert.equal(view.el.querySelectorAll('.pend-tag').length, 0, 'no duplicate "queued for this turn" caption once committed')

  // Phase 3 ("always" wake mode): second reaction from Hubchat (@net:) overlaps in messages + pending_mail,
  // while a third reaction (m-rx-still-queued) is genuinely still waiting in pending_mail.
  const secondDelivered = committedUserRow(2, 'r-2', [reactionMailRow('m8a9c4a6d10ec', '@net:maurdekye.77ded7', 'Reacted 👀', '2026-12-07T11:32:00.000Z')])
  const thirdStillQueued = reactionPending('m-rx-still-queued', '@user', 'Reacted ✅', '2026-12-07T11:32:05.000Z', 'steer', true)
  currentPayload = makeChatPayload({
    busy: true, responding: true, mail_pending: 2,
    messages: [firstDelivered, secondDelivered],
    pending_mail: [
      reactionPending('m8a9c4a6d10ec', '@net:maurdekye.77ded7', 'Reacted 👀', '2026-12-07T11:32:00.000Z', 'turn', true),
      thirdStillQueued,
    ],
  })
  await inAct(async () => { await refreshConvo(SL, ND, { force: true }); await flush(4) })
  assert.deepEqual(latest?.chat?.pending_mail.map(p => p.id), ['m-rx-still-queued'], 'only genuinely undelivered reaction stays in pending_mail')
  assert.equal(view.el.querySelectorAll('.turn-mail-reaction').length, 3, 'two delivered cards + one genuinely queued card = 3 total (no duplicate)')
})

test('mid-turn steered reaction mail and untyped legacy ordinary mail share the same single-card dedup path', async (t: TestContext) => {
  const prevFetch = g.fetch
  let currentPayload = makeChatPayload({ busy: true, responding: true })
  g.fetch = (async () => new Response(JSON.stringify(currentPayload), {
    status: 200, headers: { 'Content-Type': 'application/json' },
  })) as typeof fetch
  t.after(() => {
    resetConvos()
    g.fetch = prevFetch
  })

  const SL = 'orgtree', ND = 'worker-mid'
  let latest: Convo | null = null
  const view = await mountView(<TranscriptHarness slug={SL} nid={ND} onConvo={c => { latest = c }} />, el => el)
  t.after(() => view.unmount())

  // Mid-turn: a reaction mail AND a legacy untyped agent-to-agent ordinary mail wait in pending_mail
  const midRx = reactionPending('m-rx-mid', '@user', 'Reacted 👀', '2026-12-07T11:32:10.000Z', 'steer', true)
  const midLegacyMail = {
    id: 'm-peer-legacy', from: 'beta', kind: 'message', body: 'Status check from peer',
    at: '2026-12-07T11:32:11.000Z', delivering: true, stage: 'turn',
  } as unknown as PendingMail
  currentPayload = makeChatPayload({
    busy: true, responding: true, mail_pending: 2,
    pending_mail: [midRx, midLegacyMail],
  })
  await inAct(async () => { await refreshConvo(SL, ND, { force: true }); await flush(4) })
  assert.equal(view.el.querySelectorAll('.pendrow').length, 2, 'POSITIVE CONTROL: both mid-turn mails show once while pending')

  // Streamed steered commit delivers both into the running turn while pending_mail still holds them
  const steeredRow = committedUserRow(5, 'r-steer-5', [
    reactionMailRow('m-rx-mid', '@user', 'Reacted 👀', '2026-12-07T11:32:10.000Z'),
    { id: 'm-peer-legacy', from: 'beta', kind: 'message', body: 'Status check from peer', at: '2026-12-07T11:32:11.000Z', notice: false },
  ], { steered: true, receipt: 'Delivered into the running turn.' })
  await inAct(async () => {
    ingestStream(SL, { node: ND, kind: 'steered', committed_row: steeredRow } as never)
    await flush(4)
  })
  assert.equal(latest?.chat?.pending_mail.length, 0, 'steered commit strips both reaction and legacy ordinary mail from pending_mail')
  assert.equal(view.el.querySelectorAll('.pendrow').length, 0, 'no pending duplicate remains after mid-turn steer commit')
  assert.equal(view.el.querySelectorAll('.turn-mail').length, 2, 'exactly 2 delivered cards rendered (1 reaction + 1 peer message)')
})

test('reaction-change transcript rows (id omitted) pass isSegments and render alongside first-reaction cards', async (t: TestContext) => {
  const rt = replyQuote('mb75b2b4f6ee0', 'Orgtree 4.10.0-alpha.1 built')
  const segments = [{
    kind: 'mail' as const,
    rows: [
      { from: '@user', kind: 'reaction', body: 'Changed reaction: 😂 😮, removed 👍', at: '2026-12-07T11:27:52.000Z', notice: false, reply_to: rt, replies: [rt] },
      { from: '@user', kind: 'reaction', body: 'Removed reaction 👍', at: '2026-12-07T11:29:35.000Z', notice: false, reply_to: rt, replies: [rt] },
      { id: 'm-wake-1', from: '@user', kind: 'message', body: 'Next build note', at: '2026-12-07T11:29:40.000Z', notice: false },
    ],
  }]
  assert.equal(isSegments(segments, 'operator'), true, 'id-less reaction-change rows validate as mail segments')
  const view = await mountView(
    <SegmentList segments={segments as never} profile="operator" slug="orgtree" nid="coordinator-opus" />,
    el => el,
  )
  t.after(() => view.unmount())
  const cards = [...view.el.querySelectorAll('.turn-mail-reaction')]
  assert.equal(cards.length, 2, 'both change cards render through MailMessage')
  assert.match(cards[0]!.textContent ?? '', /Changed reaction: 😂 😮, removed 👍/)
  assert.match(cards[0]!.textContent ?? '', /In reply to/)
  assert.match(cards[1]!.textContent ?? '', /Removed reaction 👍/)
})
