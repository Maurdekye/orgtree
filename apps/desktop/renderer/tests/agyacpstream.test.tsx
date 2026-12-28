import './harness'
import { FakeServer, advance, flush, inAct, installFetch, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { ingestPulse, ingestStream, refreshConvo, resetConvos, useConvo } from '../src/convo'
import type { Convo } from '../src/convo'
import type { ChatMessage } from '../src/types'
import { mergeAssistantRows } from '../src/assistantMessages'
import { eventDedup } from '../src/events/dedup'
import { livePartials } from '../src/livePartials'
import { Msg, StreamedMd } from '../src/canvas/desk'
import { md } from '../src/canvas/shared'

const eventKey = (id: unknown): string | undefined =>
  typeof id === 'string' && id ? `evt:${id}` : undefined
const toolKey = (id: unknown): string | undefined =>
  typeof id === 'string' && id ? `tool:${id}` : undefined

function countOccurrences(haystack: string, needle: string): number {
  let n = 0
  for (let at = haystack.indexOf(needle); at !== -1; at = haystack.indexOf(needle, at + needle.length)) n++
  return n
}

/** Minimal desk transcript projection matching `desk.tsx` (`viewMessages` + `viewTransient`). */
function TranscriptView({ slug, nid, onSnap }: { slug: string; nid: string; onSnap?: (c: Convo) => void }) {
  const convo = useConvo(slug, nid)
  onSnap?.(convo)
  const dedup = eventDedup()
  const viewMessages = eventDedup().list(
    mergeAssistantRows(convo.chat?.messages ?? []),
    m => eventKey(m.assistant_id ?? m.native_event_id ?? m.event_id),
  )
  for (const m of viewMessages) {
    dedup.claim(eventKey(m.assistant_id ?? m.native_event_id ?? m.event_id))
    dedup.claim(eventKey(m.event_id))
    dedup.claim(eventKey(m.native_event_id))
    for (const id of m.native_event_ids ?? []) dedup.claim(eventKey(id))
    for (const t of m.tools ?? []) dedup.claim(toolKey(t?.id))
  }
  const viewTransient = dedup.list(
    livePartials(convo.chat?.transient ?? [], convo),
    r => r.kind === 'tool_writing' ? toolKey(r.tool_id) ?? eventKey(r.event_id) : eventKey(r.event_id),
  )
  return (
    <div className="transcript">
      {viewMessages.map((m, i) => (
        <div key={m.row_id ?? m.event_id ?? `m-${i}`} className="saved-row">
          <Msg m={m} slug={slug} nid={nid} />
        </div>
      ))}
      {viewTransient.map(row => (
        <div key={row.event_id || row.kind} className={`transient-row ${row.kind}`}>
          <StreamedMd
            className={row.kind === 'draft' || row.kind === 'delta' ? 'md draft' : 'md'}
            streaming={row.kind === 'draft' || row.kind === 'delta'}
            text={row.text}
            html={(text: string) => md(text, '', row.role === 'assistant', ['draft', 'delta'].includes(row.kind))}
          />
        </div>
      ))}
    </div>
  )
}

test('same-millisecond HTTP snapshot started before a WS draft_clear commit cannot resurrect the retired draft beside the saved row', async t => {
  useFakeClock()
  const server = new FakeServer()
  server.busy = true
  const transport = installFetch(server)
  let snap: Convo | null = null
  const view = await mountView(<TranscriptView slug="org" nid="race" onSnap={c => { snap = c }} />, el => el.textContent ?? '')
  t.after(async () => { await view.unmount(); resetConvos(); realClock() })
  await advance(100)

  // Live draft arrives via WS while turn is active.
  await inAct(() => ingestStream('org', { node: 'race', kind: 'delta', text: 'UNIQUE_SAME_MS_REPLY', stream_order: 1 }))
  await advance(20)
  assert.equal(countOccurrences(view.el.textContent ?? '', 'UNIQUE_SAME_MS_REPLY'), 1)

  // Start a GET /chat while the server still has the draft in transient and NOT yet in messages.
  const chat = server.chat.bind(server)
  server.chat = last => ({
    ...chat(last),
    busy: true,
    transient: [{ event_id: 'draft-1', role: 'assistant', kind: 'draft', text: 'UNIQUE_SAME_MS_REPLY', stream_order: 1 }],
  })
  transport.holdAll = true
  await inAct(() => { void refreshConvo('org', 'race', { force: true }) })
  await flush()

  // WITHOUT advancing the clock (exact same millisecond as refreshConvo's startedAt),
  // the WS commit frame arrives with the saved row and draft_clear: true.
  const saved: ChatMessage = {
    role: 'assistant',
    text: 'UNIQUE_SAME_MS_REPLY',
    seq: 10,
    row_id: 'r10',
    event_id: 'e10',
    convo_revision: 1,
    ts: '2026-12-28T17:30:00Z',
    assistant_id: 'agy-acp-1-text-1',
  }
  await inAct(() => ingestStream('org', {
    node: 'race',
    kind: 'text',
    text: '',
    convo_rows: [saved],
    draft_clear: true,
    thinking_clear: true,
  }))
  await flush()
  assert.equal(snap!.draft, '')
  assert.equal(countOccurrences(view.el.textContent ?? '', 'UNIQUE_SAME_MS_REPLY'), 1)

  // Now the in-flight pre-commit HTTP response lands in that SAME millisecond.
  // It must NOT resurrect the retired draft beside the saved row.
  await inAct(() => transport.release())
  await flush(10)
  assert.equal(snap!.draft, '', 'stale same-ms HTTP snapshot must not resurrect a cleared draft')
  assert.equal(
    (snap!.chat?.transient ?? []).filter(r => ['draft', 'delta'].includes(r.kind)).length,
    0,
    'stale same-ms HTTP transient draft must be stripped after WS commit',
  )
  assert.equal(
    countOccurrences(view.el.textContent ?? '', 'UNIQUE_SAME_MS_REPLY'),
    1,
    'answer must render once, never doubled beside its retired draft',
  )
})

test('same-millisecond stale idle HTTP snapshot cannot wipe a newly arrived WS delta', async t => {
  useFakeClock()
  const server = new FakeServer()
  server.busy = false
  const transport = installFetch(server)
  let snap: Convo | null = null
  const view = await mountView(<TranscriptView slug="org" nid="idle-race" onSnap={c => { snap = c }} />, el => el.textContent ?? '')
  t.after(async () => { await view.unmount(); resetConvos(); realClock() })
  await advance(100)

  transport.holdAll = true
  await inAct(() => { void refreshConvo('org', 'idle-race', { force: true }) })
  await flush()

  // Same millisecond: a new turn starts streaming before the stale idle HTTP response lands.
  await inAct(() => ingestStream('org', { node: 'idle-race', kind: 'delta', text: 'FRESH_TURN_TEXT', stream_order: 1 }))
  await flush(5)
  // Release stale busy:false HTTP response in the exact same millisecond.
  await inAct(() => transport.release())
  await advance(20)
  assert.equal(snap!.draft, 'FRESH_TURN_TEXT', 'stale same-ms busy:false response must not clear a newer WS delta')
})

test('Antigravity ACP stream lifecycle renders each text once across tools, mid-turn mail, leading blank lines, desk reopen, and preserves identical answers', async t => {
  useFakeClock()
  const server = new FakeServer()
  server.busy = true
  installFetch(server)
  let snap: Convo | null = null
  let view = await mountView(<TranscriptView slug="org" nid="acp" onSnap={c => { snap = c }} />, el => el.textContent ?? '')
  t.after(async () => { await view.unmount(); resetConvos(); realClock() })
  await advance(100)

  const emit = async (ev: Record<string, unknown>) => {
    await inAct(() => ingestStream('org', { node: 'acp', text: '', ...ev } as never))
    await advance(20)
  }

  // 1. Text before a tool call with leading blank lines.
  await emit({ kind: 'delta', text: '\n\nBefore tool ', stream_order: 1 })
  await emit({ kind: 'delta', text: 'part one.', stream_order: 1 })
  assert.equal(countOccurrences(view.el.textContent ?? '', 'Before tool part one.'), 1)
  assert.equal(view.el.querySelectorAll('.saved-row').length, 0)
  assert.equal(view.el.querySelectorAll('.transient-row.draft').length, 1)

  // Closing and reopening the desk mid-stream still shows one copy.
  await view.unmount()
  view = await mountView(<TranscriptView slug="org" nid="acp" onSnap={c => { snap = c }} />, el => el.textContent ?? '')
  await advance(20)
  assert.equal(countOccurrences(view.el.textContent ?? '', 'Before tool part one.'), 1)

  // Tool call boundary commits text before tool atomically with draft_clear: true.
  const preTool: ChatMessage = {
    role: 'assistant', text: '\n\nBefore tool part one.', seq: 1, row_id: 'r1', event_id: 'e1',
    convo_revision: 1, ts: '2026-12-28T17:30:01Z', assistant_id: 'agy-acp-10-text-1',
  }
  const toolRow: ChatMessage = {
    role: 'assistant', text: '', seq: 2, row_id: 'r2', event_id: 'e2',
    convo_revision: 1, ts: '2026-12-28T17:30:02Z', assistant_id: 'row-call_1',
    tools: [{ id: 'call_1', name: 'run_command', arg: 'dir', result: 'ok' }],
  }
  server.messages = [preTool, toolRow]
  await emit({ kind: 'text', convo_rows: [preTool], draft_clear: true, thinking_clear: true })
  assert.equal(snap!.draft, '')
  assert.equal(countOccurrences(view.el.textContent ?? '', 'Before tool part one.'), 1)
  await emit({ kind: 'tool', convo_rows: [toolRow], draft_clear: true, thinking_clear: true })

  // 2. Text after tool call, followed by mid-turn steered mail.
  await emit({ kind: 'delta', text: 'After tool before steer.', stream_order: 2 })
  assert.equal(countOccurrences(view.el.textContent ?? '', 'After tool before steer.'), 1)
  const postTool: ChatMessage = {
    role: 'assistant', text: 'After tool before steer.', seq: 3, row_id: 'r3', event_id: 'e3',
    convo_revision: 1, ts: '2026-12-28T17:30:03Z', assistant_id: 'agy-acp-10-text-2',
  }
  const steerMail: ChatMessage = {
    role: 'user', text: 'Mid-turn steering note.', steered: true, seq: 4, row_id: 'r4', event_id: 'e4',
    convo_revision: 1, ts: '2026-12-28T17:30:04Z',
  }
  server.messages = [preTool, toolRow, postTool, steerMail]
  await emit({ kind: 'text', convo_rows: [postTool], draft_clear: true, thinking_clear: true })
  await emit({ kind: 'steered', convo_rows: [steerMail], committed_row: steerMail, draft_clear: true, thinking_clear: true })
  assert.equal(countOccurrences(view.el.textContent ?? '', 'After tool before steer.'), 1)
  assert.equal(countOccurrences(view.el.textContent ?? '', 'Mid-turn steering note.'), 1)

  // 3. Final answer with leading/trailing whitespace differences.
  await emit({ kind: 'delta', text: '\n\nIdentical final answer.  \n', stream_order: 3 })
  assert.equal(countOccurrences(view.el.textContent ?? '', 'Identical final answer.'), 1)
  const final1: ChatMessage = {
    role: 'assistant', text: '\n\nIdentical final answer.  \n', seq: 5, row_id: 'r5', event_id: 'e5',
    convo_revision: 1, ts: '2026-12-28T17:30:05Z', assistant_id: 'agy-acp-10-text-3',
  }
  server.messages = [preTool, toolRow, postTool, steerMail, final1]
  await emit({ kind: 'text', convo_rows: [final1], draft_clear: true, thinking_clear: true })
  server.busy = false
  await inAct(() => ingestPulse('org', { node: 'acp', event: 'turn_done' }))
  await advance(100)
  assert.equal(snap!.draft, '')
  assert.equal(countOccurrences(view.el.textContent ?? '', 'Identical final answer.'), 1)

  // 4. Resumed / fresh second turn giving the EXACT SAME text must keep BOTH copies visible.
  server.busy = true
  await emit({ kind: 'delta', text: '\n\nIdentical final answer.  \n', stream_order: 1 })
  assert.equal(countOccurrences(view.el.textContent ?? '', 'Identical final answer.'), 2, 'saved turn-1 answer + live turn-2 draft both show')
  const final2: ChatMessage = {
    role: 'assistant', text: '\n\nIdentical final answer.  \n', seq: 6, row_id: 'r6', event_id: 'e6',
    convo_revision: 1, ts: '2026-12-28T17:31:00Z', assistant_id: 'agy-acp-11-text-1',
  }
  server.messages = [preTool, toolRow, postTool, steerMail, final1, final2]
  await emit({ kind: 'text', convo_rows: [final2], draft_clear: true, thinking_clear: true })
  server.busy = false
  await inAct(() => ingestPulse('org', { node: 'acp', event: 'turn_done' }))
  await advance(100)
  assert.equal(snap!.draft, '')
  assert.equal(
    countOccurrences(view.el.textContent ?? '', 'Identical final answer.'),
    2,
    'two genuine identical answers across turns must both stay visible (no text-matching dedup)',
  )
})

test('negative control: reproducing unfixed ab71081 wire order (text + delta) shows doubled text until turn_done', async t => {
  useFakeClock()
  const server = new FakeServer()
  server.busy = true
  installFetch(server)
  let view = await mountView(<TranscriptView slug="org" nid="repro" />, el => el.textContent ?? '')
  t.after(async () => { await view.unmount(); resetConvos(); realClock() })
  await advance(100)

  const row: ChatMessage = {
    role: 'assistant', text: 'DOUBLED_LIVE_REPRO', seq: 1, row_id: 'r1', event_id: 'e1',
    convo_revision: 1, ts: '2026-12-28T17:30:00Z', assistant_id: 'step-1',
  }
  server.messages = [row]
  // Exact unfixed ab71081 engine emission per agent_message_chunk: text_landed() then stream("delta").
  await inAct(() => {
    ingestStream('org', { node: 'repro', kind: 'text', text: '', convo_rows: [row], draft_clear: true, thinking_clear: true })
    ingestStream('org', { node: 'repro', kind: 'delta', text: 'DOUBLED_LIVE_REPRO', stream_order: 1 })
  })
  await advance(300)
  assert.equal(
    countOccurrences(view.el.textContent ?? '', 'DOUBLED_LIVE_REPRO'),
    2,
    'unfixed wire sequence doubles the text (saved row + live draft) even after mid-turn GET /chat poll',
  )
  // Closing and reopening the desk mid-turn in the same window retains the doubled draft.
  await view.unmount()
  view = await mountView(<TranscriptView slug="org" nid="repro" />, el => el.textContent ?? '')
  await advance(50)
  assert.equal(countOccurrences(view.el.textContent ?? '', 'DOUBLED_LIVE_REPRO'), 2)

  // Turning idle clears the stray draft leaving the one saved row.
  server.busy = false
  await inAct(() => ingestPulse('org', { node: 'repro', event: 'turn_done' }))
  await advance(100)
  assert.equal(countOccurrences(view.el.textContent ?? '', 'DOUBLED_LIVE_REPRO'), 1)
})
