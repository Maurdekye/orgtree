// convoviewers.test.tsx — THE TRANSCRIPT IS TRIMMED ONLY WHILE EVERY DESK ON THE AGENT FOLLOWS.
// (USER 2026-12-08 mf364dac5fa5f, the approved feed-scroll design: "convo.ts keeps following per mounted viewer
// and trims only when every viewer follows".)
//
// One agent can be on screen several times: its card, a pin, a pop-out, the Attention desk. They share one
// transcript (convo.ts). The store held ONE "the reader follows" flag per agent, which the last desk to scroll
// overwrote, so a desk that followed could take the rows a second desk's reader was on: by the stream's trim, and
// by collapsing the window when it sent or came back to the bottom. And a reader who had not reached the paging
// band yet kept nothing at all: the live window slid on under them.
//
// The store's functions directly, with a subscriber standing in for the desks (each desk reports itself through
// setFollowing with a value of its own; tests/deskfollow.test.tsx has the desk's side).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs convoviewers
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { FakeServer, flush, inAct, installFetch, mountView, realClock, useFakeClock } from './harness'
import * as store from '../src/convo'
import { CHAT_WINDOW, collapseWindow, ingestStream, loadOlder, refreshConvo, resetConvos, useConvo } from '../src/convo'
import type { Convo } from '../src/convo'
import type { ChatMessage } from '../src/types'

const STREAM_SLACK = 32
/** what a desk says of its own reader (a fourth argument the store at the base ignores) */
const say = (following: boolean, viewer: unknown) => inAct(() => {
  (store.setFollowing as unknown as (s: string, n: string, f: boolean, v: unknown) => void)('org', 'writer', following, viewer)
})

const row = (i: number): ChatMessage => ({ role: 'assistant', text: `event ${i}`, seq: 100 + i,
  row_id: `r${i}`, convo_revision: i + 1, ts: '2026-12-09T10:00:00Z', assistant_id: `a${i}` })

async function fixture(t: TestContext) {
  useFakeClock()
  localStorage.clear(); resetConvos()
  const server = new FakeServer(); server.cursorPages = true
  const base = server.chat.bind(server); server.chat = last => ({ ...base(last), conversation_id: 'a1' })
  for (let i = 0; i < 30; i++) server.messages.push({ role: 'assistant', text: `old ${i}`, seq: i, event_id: `old-${i}` })
  installFetch(server)
  let snapshot: Convo | null = null
  const Probe = () => { snapshot = useConvo('org', 'writer'); return null }
  const view = await mountView(<Probe />, el => el)
  t.after(async () => { await view.unmount(); resetConvos(); realClock() })
  await inAct(async () => { await refreshConvo('org', 'writer'); await flush(5) })
  const rows = () => snapshot!.chat!.messages
  assert.equal(rows().length, CHAT_WINDOW, 'fixture: the newest window is loaded')
  return {
    rows, now: () => snapshot!,
    first: () => rows()[0]?.seq, last: () => rows().at(-1)?.seq,
    /** new rows from the live stream, the way a busy agent sends them */
    stream: async (from: number, to: number) => {
      for (let i = from; i < to; i++) {
        server.messages.push({ role: 'assistant', text: `event ${i}`, seq: 100 + i, event_id: `e${i}` })
        await inAct(() => ingestStream('org', { node: 'writer', kind: 'text', text: '', t: Date.now(),
          convo_rows: [row(i)], draft_clear: true, thinking_clear: true }))
      }
    },
  }
}

const A = { desk: 'card' }, B = { desk: 'pin' }

test('one desk\'s reader keeps the rows above them though another desk on the same agent follows', { timeout: 120000 }, async t => {
  const f = await fixture(t)
  const oldest = f.first()
  await say(false, B)          // the pinned desk's reader scrolls up
  await say(true, A)           // the card's reader is at the bottom and says so (a scroll event of its own)
  await f.stream(0, 60)
  assert.equal(f.first(), oldest, 'the row at the top of what the reader had loaded is still there')
  assert.equal(f.rows().length, CHAT_WINDOW + 60, 'nothing was cut from either end')
})

test('a reader who never reached the paging band keeps the rows above them too', { timeout: 120000 }, async t => {
  const f = await fixture(t)
  const oldest = f.first()
  await say(false, B)
  assert.equal(f.now().paged, true, 'the transcript is retained from the moment a reader leaves the live end')
  await f.stream(0, 60)
  assert.equal(f.first(), oldest, 'the live window did not slide on under the reader')
})

test('the window does not collapse while a desk reads; it does when the last reader follows again', { timeout: 120000 }, async t => {
  const f = await fixture(t)
  await inAct(async () => { loadOlder('org', 'writer', 16); await flush(8) })
  await say(false, B)
  const held = f.rows().length, oldest = f.first()
  assert.ok(held > CHAT_WINDOW, `fixture: the reader paged older rows in (${held})`)
  // the other desk sends, or comes back to the bottom: it asks for the collapse
  await say(true, A)
  await inAct(async () => { collapseWindow('org', 'writer', CHAT_WINDOW); await flush(10) })
  assert.equal(f.rows().length, held, 'the rows the second desk reads were not taken')
  assert.equal(f.first(), oldest)
  // the reader comes back down: the desk says so, then asks
  await say(true, B)
  await inAct(async () => { collapseWindow('org', 'writer', CHAT_WINDOW); await flush(10) })
  assert.ok(f.rows().length < held, `now the window collapses (${held} -> ${f.rows().length})`)
  assert.equal(f.now().paged, false)
})

test('a desk that goes away while its reader reads no longer holds the transcript', { timeout: 120000 }, async t => {
  const f = await fixture(t)
  await say(false, B)
  await say(true, B)           // what a desk says as it unmounts
  await f.stream(0, 120)
  assert.ok(f.rows().length <= CHAT_WINDOW + STREAM_SLACK + 8, `bounded again (${f.rows().length})`)
  assert.equal(f.last(), 100 + 119, 'and the newest row is the last one shown')
})
