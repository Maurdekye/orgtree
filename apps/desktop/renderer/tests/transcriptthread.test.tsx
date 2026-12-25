// transcriptthread.test.tsx — a message of a hub thread, shown in a transcript, links its thread (USER 2026-12-24
// m51fca1668a3f: "in orgtree, make it so threaded messages appearing in transcripts have a link to the thread
// itself"; docket threads-a-link-to-the-thread-on-threaded-message).
//
// WHAT THIS FILE HOLDS THE CODE TO:
//   §1 a received mail row that names its thread carries the one thread link (kind `thread`, its contact and name),
//      and a click opens this window's org mailbox at that thread;
//   §2 mail of the main conversation, and mail from inside the org, carries none;
//   §3 a pending row (mail waiting for, or given in the middle of, a turn) carries the same link;
//   §4 the outgoing mail tool card of a message sent into a thread carries it too, and not for other mail;
//   §5 a thread the org no longer has reads like any other dead reference, and opens nothing.
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs transcriptthread

import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { flush, inAct, mountView } from './harness'
import { MailMessage } from '../src/events/segments'
import { PendingMailRow, ToolChip } from '../src/canvas/desk'
import { registerOrgInboxOpener } from '../src/canvas/agentmentions'
import { mailRowThread, resetHubThreads, setHubThreads, threadKey } from '../src/canvas/hubthreads'
import { refNames } from '../src/canvas/refnames'
import type { HubThread, PendingMail } from '../src/types'

const ORG = 'acme'
const PEER = '@net:alex.3f9c2a'
const g = globalThis as unknown as { fetch: typeof fetch }

const thread = (name: string): HubThread => ({
  peer: PEER, name, open: true, hubs: ['h1'], known: true,
  binder: { name: 'scout', kind: 'agent', pending: false }, weak: [],
  listening: true, active_now: false, peer_active_now: false, state_by: null,
} as unknown as HubThread)

const row = (extra: Record<string, unknown> = {}) => ({
  id: 'm1', from: PEER, kind: 'message', body: 'The token check fails on refresh.', at: '2026-12-24T10:00:00.000Z', ...extra,
})

/** The org has the thread `auth-fix` with the contact; its whole list (the name reader's read) holds the same. */
function world(t: TestContext, listed: HubThread[] = [thread('auth-fix')]) {
  const opened: [string, string][] = []
  const realFetch = g.fetch
  g.fetch = (async (input: RequestInfo | URL) => {
    const path = new URL(String(input instanceof Request ? input.url : input), 'http://engine').pathname
    if (path === `/api/orgs/${ORG}/org_inbox/threads`) return new Response(JSON.stringify({ threads: listed }), { status: 200, headers: { 'Content-Type': 'application/json' } })
    return new Response(JSON.stringify({}), { status: 200, headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch
  setHubThreads(ORG, { threads: listed })
  refNames.invalidate(ORG, ['thread'])
  const unregister = registerOrgInboxOpener({ closed: false, open: () => {}, openThread: (address, name) => { opened.push([address, name]) } })
  t.after(() => { unregister(); resetHubThreads(); refNames.invalidate(ORG, ['thread']); g.fetch = realFetch })
  return opened
}

const links = (el: Element) => [...el.querySelectorAll<HTMLElement>('[data-object-nav="thread"]')]

test('§1 a threaded mail row in a transcript links its thread, and the link opens the org mailbox there', async (t) => {
  const opened = world(t)
  assert.deepEqual(mailRowThread(row({ thread: 'auth-fix' })), { peer: PEER, name: 'auth-fix' },
    'the row names its thread as the engine sends it (`thread`), with the sender as its contact')
  const v = await mountView(<MailMessage row={row({ thread: 'auth-fix' })} profile="operator" slug={ORG} nid="scout" />, (el) => el)
  t.after(() => v.unmount())
  await flush()
  const [link, ...rest] = links(v.el)
  assert.ok(link, 'the row carries a link to its thread')
  assert.equal(rest.length, 0, 'exactly one')
  assert.ok(link!.closest('.turn-mail-head'), 'in the head of the mail card, with its other chips')
  assert.equal(link!.getAttribute('data-object-id'), threadKey(PEER, 'auth-fix'), 'the shared thread link: the menu host reads its contact and name')
  assert.equal(link!.getAttribute('data-object-org'), ORG)
  assert.ok(link!.classList.contains('ref-thread') && link!.classList.contains('ref-ready'))
  assert.equal(link!.textContent, 'auth-fix')
  assert.match(link!.getAttribute('title') ?? '', /Thread auth-fix with @net:alex\.3f9c2a/, 'the hover every thread link shows')
  await inAct(() => { link!.click() })
  assert.deepEqual(opened, [[PEER, 'auth-fix']], 'a click opens the org mailbox at that thread')
})

test('§2 mail of the main conversation and mail from inside the org carry no thread link', async (t) => {
  world(t)
  const v = await mountView(<div>
    <MailMessage row={row()} profile="operator" slug={ORG} nid="scout" />
    <MailMessage row={row({ id: 'm2', from: 'boss', thread: 'auth-fix' })} profile="operator" slug={ORG} nid="scout" />
    <MailMessage row={row({ id: 'm3', thread: 'Not A Name' })} profile="operator" slug={ORG} nid="scout" />
  </div>, (el) => el)
  t.after(() => v.unmount())
  await flush()
  assert.equal(v.el.querySelectorAll('.turn-mail').length, 3, 'positive control: the three cards render')
  assert.equal(links(v.el).length, 0)
})

test('§3 a pending mail row carries the same link', async (t) => {
  world(t)
  const m = { ...row({ thread: 'auth-fix' }), delivering: true, stage: 'queued' } as unknown as PendingMail
  const v = await mountView(<PendingMailRow m={m} slug={ORG} nid="scout" />, (el) => el)
  t.after(() => v.unmount())
  await flush()
  const [link] = links(v.el)
  assert.ok(link, 'the pending card links the thread')
  assert.equal(link!.getAttribute('data-object-id'), threadKey(PEER, 'auth-fix'))
})

test('§4 the outgoing mail tool card of a message sent into a thread links the thread', async (t) => {
  const opened = world(t)
  const noop = () => {}
  const v = await mountView(<div>
    <div id="threaded"><ToolChip t={{ id: 't1', name: 'orgtree_message', arg: PEER, mail: { id: 'x1', to: PEER, thread: 'auth-fix' } } as never}
      slug={ORG} nid="scout" onMailLink={noop} /></div>
    <div id="main"><ToolChip t={{ id: 't2', name: 'orgtree_message', arg: PEER, mail: { id: 'x2', to: PEER } } as never}
      slug={ORG} nid="scout" onMailLink={noop} /></div>
    <div id="inside"><ToolChip t={{ id: 't3', name: 'orgtree_message', arg: 'boss', mail: { id: 'x3', to: 'boss', thread: 'auth-fix' } } as never}
      slug={ORG} nid="scout" onMailLink={noop} /></div>
  </div>, (el) => el)
  t.after(() => v.unmount())
  await flush()
  const [link] = links(v.el.querySelector('#threaded')!)
  assert.ok(link, 'the sent card links the thread the message went out in')
  assert.equal(link!.getAttribute('data-object-id'), threadKey(PEER, 'auth-fix'))
  await inAct(() => { link!.click() })
  assert.deepEqual(opened, [[PEER, 'auth-fix']])
  assert.equal(links(v.el.querySelector('#main')!).length, 0, 'a message of the main conversation has none')
  assert.equal(links(v.el.querySelector('#inside')!).length, 0, 'a thread is hub mail only: mail inside the org has none')
})

test('§5 a thread the org no longer has reads as a dead reference and opens nothing', async (t) => {
  const opened = world(t, [])
  const v = await mountView(<MailMessage row={row({ thread: 'auth-fix' })} profile="operator" slug={ORG} nid="scout" />, (el) => el)
  t.after(() => v.unmount())
  await flush()
  await flush()
  const chip = v.el.querySelector<HTMLElement>('.turn-mail-head .ref-chip.ref-thread')
  assert.ok(chip, 'the thread is still named')
  assert.ok(chip!.classList.contains('ref-absent'), `as every other reference to nothing: ${chip!.className}`)
  assert.equal(links(v.el).length, 0, 'it is no link')
  chip!.click()
  assert.deepEqual(opened, [])
})

// review 2026-12-24 (@agy-stall-neon m67b4b3843aa6), point 4
test('§6 a binder\'s passive copy of thread mail, which is from the system, links the thread by the contact the row names', async (t) => {
  world(t)
  const passive = row({ id: 'm-copy', from: '@system', thread: 'auth-fix', thread_peer: PEER })
  assert.deepEqual(mailRowThread(passive), { peer: PEER, name: 'auth-fix' })
  assert.equal(mailRowThread(row({ id: 'm-sys', from: '@system', thread: 'auth-fix' })), null, 'a system mail that names no contact is in nobody\'s thread')
  const v = await mountView(<MailMessage row={passive} profile="operator" slug={ORG} nid="scout" />, (el) => el)
  t.after(() => v.unmount())
  await flush()
  const [link] = links(v.el)
  assert.ok(link, 'the passive copy links its thread')
  assert.equal(link!.getAttribute('data-object-id'), threadKey(PEER, 'auth-fix'))
})
