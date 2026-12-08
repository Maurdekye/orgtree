// Hub threads (Orgtree 4.9.0): the desktop's decisions, which are small pure functions in
// src/canvas/hubthreads.ts. Run only through this folder's runner:
//   node apps/desktop/renderer/tests/run.mjs hubthreads --test-name-pattern "T5"
// WRITTEN WITHOUT BEING RUN (2026-12-03: no test runs were possible); read a first failure as a possible
// mistake in the test before one in the code.
import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import type { HubThread } from '../src/types'
import { orgInboxLines } from '../src/canvas/shared'
import {
  NO_THREADS_HUB, THREAD_CHIP_LIMIT, THREAD_FOLD, THREAD_NOT_ON_HUB, hubThreadsSupport, mailRowThread, mergeThreads,
  THREAD_NAME_RULE, parseThreadKey, sparkBoxNode, threadChipClass, threadNameNote, threadChipDropAction, threadChipId, threadChips, threadDropHint, threadKey,
  presetBinderArg, presetLinksWords, threadLines, threadNeedsSeenTick, threadNodeChoices, threadPresetPreview, threadQueueLinks, threadRef, threadRowActions, threadRows,
  threadLastSeen, threadSlug, threadStatus, threadTitle, threadViewState, threadsKnown, threadsSig, tileThreadChoice,
  validThreadName,
} from '../src/canvas/hubthreads'

const PEER = '@net:alex.3f9c2a'
const th = (over: Partial<HubThread> = {}): HubThread => ({
  peer: PEER, name: 'auth-fix', open: true, hubs: ['h1'], known: true,
  binder: { name: 'scout', kind: 'agent', pending: false }, weak: [],
  listening: true, active_now: false, peer_active_now: false, peer_active_at: null, state_by: null, ...over,
} as unknown as HubThread)
const TILE = '__orginbox__'

test('T1 one chip per open thread with a binder or a weak link; none without the threads array', () => {
  const threads = [
    th({ name: 'zeta' }),
    th({ name: 'alpha', binder: null, weak: [{ name: 'kid' }] }),
    th({ name: 'unlinked', binder: null, weak: [] }),
    th({ name: 'shut', open: false }),
  ]
  const chips = threadChips({ threads })
  assert.deepEqual(chips.threads.map((t) => t.name), ['alpha', 'zeta'])
  assert.equal(chips.folded, false)
  assert.equal(threadChipId(chips.threads[0]!), 'thread:alex.3f9c2a/alpha')
  // an engine that knows no threads sends no array: no chips, no thread UI at all
  assert.equal(threadsKnown({}), false)
  assert.equal(threadsKnown({ threads: [] }), true)
  assert.deepEqual(threadChips({}), { threads: [], folded: false })
  assert.deepEqual(threadChips(null), { threads: [], folded: false })
})

test('T2 more than eight chips fold into one', () => {
  const many = (n: number) => Array.from({ length: n }, (_, i) => th({ name: 'thread-' + String(i).padStart(2, '0') }))
  assert.equal(THREAD_CHIP_LIMIT, 8)
  assert.equal(threadChips({ threads: many(8) }).folded, false)
  const nine = threadChips({ threads: many(9) })
  assert.equal(nine.folded, true)
  assert.equal(nine.threads.length, 9)
  // folded: every line starts at the fold chip, one per node and kind
  const lines = threadLines({ threads: many(9) }, false, TILE)
  assert.deepEqual(lines.map((l) => [l.from, l.to, l.cls]), [[THREAD_FOLD, 'scout', 'edge thread-line']])
})

test('T3 the chip is dimmed while nobody here listens; a project binder, a weak-only and a pending thread say so', () => {
  assert.equal(threadChipClass(th()), 'wd-chip thread-chip')
  assert.equal(threadChipClass(th({ listening: false })), 'wd-chip thread-chip off')
  assert.equal(threadChipClass(th({ binder: { name: 'intake', kind: 'project', pending: false } })), 'wd-chip thread-chip project')
  assert.equal(threadChipClass(th({ binder: null, weak: [{ name: 'kid' }] })), 'wd-chip thread-chip weak-only')
  assert.equal(threadChipClass(th({ binder: { name: 'scout', kind: 'agent', pending: true } })), 'wd-chip thread-chip pending')
})

test('T4 line kinds: chip to binder solid and thin, chip to weak link dashed; from the tile when the chips are hidden', () => {
  const inbox = { threads: [th({ weak: [{ name: 'kid' }] }), th({ name: 'docs', binder: { name: 'intake', kind: 'project', pending: true }, weak: [] })] }
  const near = threadLines(inbox, false, TILE)
  assert.deepEqual(near.map((l) => [l.from, l.to, l.cls]), [
    ['thread:alex.3f9c2a/auth-fix', 'scout', 'edge thread-line'],
    ['thread:alex.3f9c2a/docs', 'intake', 'edge thread-line pending'],
    ['thread:alex.3f9c2a/auth-fix', 'kid', 'edge thread-line weak'],
  ])
  assert.equal(new Set(near.map((l) => l.key)).size, near.length)
  // far zoom: the chips are hidden and the lines run from the tile; one line per path, solid over dashed
  const far = threadLines({ threads: [th({ weak: [{ name: 'kid' }] }), th({ name: 'docs', binder: { name: 'kid', kind: 'agent', pending: false }, weak: [{ name: 'scout' }] })] }, true, TILE)
  assert.deepEqual(far.map((l) => [l.from, l.to, l.cls]).sort(), [
    [TILE, 'kid', 'edge thread-line'],
    [TILE, 'scout', 'edge thread-line'],
  ])
  // closed and unlinked threads draw nothing, and so does an engine without threads
  assert.deepEqual(threadLines({ threads: [th({ open: false }), th({ binder: null })] }, false, TILE), [])
  assert.deepEqual(threadLines({}, false, TILE), [])
  // the mailbox's own lines do not change with threads
  const base = { enabled: true, visible: true, holders: ['scout'], weak: ['kid'] }
  assert.deepEqual(orgInboxLines({ ...base, threads: inbox.threads } as never), orgInboxLines(base as never))
})

test('T4b through projects nothing new is drawn: the queue and relay lines below the bound project are picked', () => {
  const links = [
    { key: 'fq:1', owner: 'worker-a', project: 'intake' },
    { key: 'fq:2', owner: 'relay', project: 'intake' },
    { key: 'fq:3', owner: 'worker-b', project: 'relay' },
    { key: 'fq:4', owner: 'worker-c', project: 'relay', paused: true },
    { key: 'fq:5', owner: 'worker-d', project: 'other' },
  ]
  const hot = threadQueueLinks('intake', links, (name) => name === 'intake' || name === 'relay' || name === 'other')
  assert.deepEqual([...hot].sort(), ['fq:1', 'fq:2', 'fq:3'])
})

// user 2026-12-04 (alpha.1): "the spark for threads start from the position of the org mailbox instead of the
// position of the thread node"
test('T4c a thread mail spark sits at the thread chip, at the fold when folded, at the tile when the thread has no node', () => {
  const chip = threadChipId(th())
  assert.equal(chip, 'thread:alex.3f9c2a/auth-fix', 'POSITIVE CONTROL: the id the engine names (hub_threads::spark_end)')
  const placed = (...ids: string[]) => (id: string) => ids.includes(id)
  assert.equal(sparkBoxNode(chip, TILE, placed(chip, TILE)), chip, 'the thread has a chip: the spark is there')
  assert.equal(sparkBoxNode(chip, TILE, placed(THREAD_FOLD, TILE)), THREAD_FOLD, 'folded into one chip')
  assert.equal(sparkBoxNode(chip, TILE, placed(TILE)), TILE, 'no node (not linked, closed, far zoom): the mailbox')
  // mail of the main conversation is the mailbox's, as before
  assert.equal(sparkBoxNode('org_inbox', TILE, placed(chip, TILE)), TILE)
  assert.equal(sparkBoxNode(TILE, TILE, placed()), TILE)
  // not a mailbox end at all
  for (const end of ['scout', 'user', '@user', 'dog:scout/w1', THREAD_FOLD, '']) assert.equal(sparkBoxNode(end, TILE, placed(chip)), null, end)
})

test('T5 dropping on a chip follows the drag setting; a project is never a weak link and never binds silently under "weak"', () => {
  const free = th({ binder: null, weak: [{ name: 'kid' }] }), bound = th()
  // setting x agent/project
  assert.deepEqual(threadChipDropAction(free, 'lee', 'agent', 'holder'), { kind: 'bind', replaces: null })
  assert.deepEqual(threadChipDropAction(bound, 'lee', 'agent', 'holder'), { kind: 'bind', replaces: 'scout' })
  assert.deepEqual(threadChipDropAction(bound, 'intake', 'project', 'holder'), { kind: 'bind', replaces: 'scout' })
  assert.deepEqual(threadChipDropAction(bound, 'lee', 'agent', 'ask'), { kind: 'ask', weakOk: true, replaces: 'scout' })
  assert.deepEqual(threadChipDropAction(bound, 'intake', 'project', 'ask'), { kind: 'ask', weakOk: false, replaces: 'scout' })
  assert.deepEqual(threadChipDropAction(bound, 'lee', 'agent', 'weak'), { kind: 'weak' })
  assert.deepEqual(threadChipDropAction(bound, 'intake', 'project', 'weak'), { kind: 'ask', weakOk: false, replaces: 'scout' })
  // a node is never both: the binder dropped again does nothing, a weak link is not offered a second one
  assert.equal(threadChipDropAction(bound, 'scout', 'agent', 'holder').kind, 'noop')
  assert.equal(threadChipDropAction(bound, 'scout', 'agent', 'weak').kind, 'noop')
  assert.equal(threadChipDropAction(free, 'kid', 'agent', 'weak').kind, 'noop')
  assert.deepEqual(threadChipDropAction(free, 'kid', 'agent', 'ask'), { kind: 'ask', weakOk: false, replaces: null })
  assert.deepEqual(threadChipDropAction(free, 'kid', 'agent', 'holder'), { kind: 'bind', replaces: null })
  // the hint says what the drop will do
  assert.equal(threadDropHint(bound, 'lee', 'agent', 'holder'), 'Drop: lee becomes the binder of auth-fix, replacing scout')
  assert.equal(threadDropHint(bound, 'lee', 'agent', 'weak'), 'Drop: lee gets a weak link to auth-fix')
  assert.equal(threadDropHint(bound, 'lee', 'agent', 'ask'), 'Drop to choose: lee becomes the binder of auth-fix, replacing scout, or gets a weak link')
  assert.equal(threadDropHint(bound, 'intake', 'project', 'weak'), 'Drop to choose: intake becomes the binder of auth-fix, replacing scout')
})

test('T5b the tile offers "Open a thread" to an agent only, and only where threads exist; a hub without them gives the reason', () => {
  const ok = { threads: [] }
  assert.deepEqual(tileThreadChoice(ok, [{ enabled: true, features: ['threads'] }], 'agent'), { offer: true })
  assert.deepEqual(tileThreadChoice(ok, [{ enabled: true, features: ['threads'] }], 'project'), { offer: false })
  assert.deepEqual(tileThreadChoice({}, [{ enabled: true, features: ['threads'] }], 'agent'), { offer: false })
  assert.deepEqual(tileThreadChoice(ok, [{ enabled: true, features: [] }], 'agent'), { offer: true, disabled: NO_THREADS_HUB })
  assert.equal(NO_THREADS_HUB, 'This mail hub has no threads yet (it needs Mail hub 2.7.0 or later)')
  // what the hubs can do: a disabled hub does not count, one that reports nothing is not counted against threads
  assert.equal(hubThreadsSupport(ok, [{ enabled: false, features: ['threads'] }, { enabled: true, features: ['blocks'] }]), 'hub')
  assert.equal(hubThreadsSupport(ok, [{ enabled: true }]), 'ok')
  assert.equal(hubThreadsSupport(ok, null), 'ok')
  assert.equal(hubThreadsSupport({}, [{ enabled: true, features: ['threads'] }]), 'none')
})

test('T6 thread hover shows lifecycle and per-thread contact last-seen, never Active/Inactive labels', () => {
  const now = Date.parse('2026-12-05T15:00:00.000Z')
  assert.equal(threadLastSeen(true, null, now), 'Contact active now')
  assert.equal(threadLastSeen(false, '2026-12-05T14:55:00.000Z', now), 'Contact last seen 5m ago')
  assert.equal(threadLastSeen(false, '2026-12-05T14:59:45.000Z', now), 'Contact last seen just now')
  assert.equal(threadLastSeen(false, null, now), null)
  assert.deepEqual(threadStatus(th({ peer_active_now: true }), now), { state: 'open', peer: 'Contact active now' })
  assert.deepEqual(threadStatus(th({ peer_active_at: '2026-12-05T14:50:00.000Z' }), now), { state: 'open', peer: 'Contact last seen 10m ago' })
  assert.deepEqual(threadStatus(th({}), now), { state: 'open', peer: null })
  assert.deepEqual(threadStatus(th({ open: false, peer_active_now: true }), now), { state: 'closed', peer: null })
  // the one hover names the thread, contact last-seen when known, and who handles it (never Active/Inactive)
  const title = threadTitle(th({ weak: [{ name: 'kid' }], peer_active_at: '2026-12-05T14:55:00.000Z' }), PEER, 'auth-fix', now)
  assert.equal(title.split('\n')[0], 'Thread auth-fix with @net:alex.3f9c2a')
  assert.ok(title.includes('Contact last seen 5m ago') && title.includes('Bound to scout') && title.includes('Weak links: kid'))
  assert.ok(!/This org:|Inactive|Active now/i.test(title), title)
  assert.equal(threadTitle(null, 'alex.3f9c2a', 'auth-fix', now), 'Thread auth-fix with @net:alex.3f9c2a')
})

test('T7 the Threads tab lists every thread, open first; each row offers what its state allows', () => {
  const list = [th({ name: 'shut', open: false }), th({ name: 'zeta' }), th({ name: 'new', known: false, binder: { name: 'scout', kind: 'agent', pending: true } }),
    th({ name: 'loose', binder: null })]
  const rows = threadRows(list)
  assert.deepEqual(rows.map((r) => [r.thread.name, r.status.state, r.pending]),
    [['loose', 'open', false], ['new', 'open', true], ['zeta', 'open', false], ['shut', 'closed', false]])
  assert.equal(rows[0]!.key, threadKey(PEER, 'loose'))
  assert.deepEqual(threadRowActions(th(), 'ok'), { actions: ['move', 'unbind', 'weak', 'close'], disabled: {} })
  assert.deepEqual(threadRowActions(th({ binder: null }), 'ok'), { actions: ['bind', 'weak', 'close'], disabled: {} })
  assert.deepEqual(threadRowActions(th({ open: false }), 'ok'), { actions: ['move', 'unbind', 'weak', 'reopen'], disabled: {} })
  assert.deepEqual(threadRowActions(th(), 'hub').disabled, { close: NO_THREADS_HUB })
  assert.deepEqual(threadRowActions(th({ open: false }), 'hub').disabled, { reopen: NO_THREADS_HUB })
  assert.deepEqual(threadRowActions(th({ known: false }), 'ok').disabled, { close: THREAD_NOT_ON_HUB })
  // the feed's row is the newer word on a thread the whole list also holds
  const merged = mergeThreads([th({ listening: false }), th({ name: 'shut', open: false })], [th({ listening: true })])
  assert.deepEqual(merged.map((t) => [t.name, t.listening]), [['auth-fix', true], ['shut', true]])
  // who can be linked: live agents and projects as binder, live agents as weak link, never the holder of that link
  const nodes = [{ id: 'scout', state: 'live', tier: 'a' }, { id: 'kid', state: 'live', tier: 'a' }, { id: 'lee', state: 'live', tier: 'a' },
    { id: 'intake', state: 'live', kind: 'project' }, { id: 'gone', state: 'retired', tier: 'a' }]
  const t = th({ weak: [{ name: 'kid' }] })
  assert.deepEqual(threadNodeChoices(nodes, 'binder', t).map((c) => c.id), ['intake', 'kid', 'lee'])
  assert.deepEqual(threadNodeChoices(nodes, 'weak', t).map((c) => c.id), ['lee'])
  // the window at one thread never falls back: an answered list without the thread is "absent"
  assert.equal(threadViewState([th()], true, true, false, PEER, 'auth-fix'), 'ready')
  assert.equal(threadViewState([], true, false, false, PEER, 'auth-fix'), 'loading')
  assert.equal(threadViewState([], true, true, false, PEER, 'auth-fix'), 'absent')
  assert.equal(threadViewState([], true, false, true, PEER, 'auth-fix'), 'failed')
  assert.equal(threadViewState([th()], false, true, false, PEER, 'auth-fix'), 'absent')
  // a mail row names its thread: an org-mailbox entry by `_thread`, a project's job row by extra.org_inbox.hub_thread
  assert.deepEqual(mailRowThread({ from: PEER, to: '@org', _thread: 'auth-fix' }), { peer: PEER, name: 'auth-fix' })
  assert.deepEqual(mailRowThread({ from: PEER, to: 'intake', extra: { org_inbox: { hub_thread: 'auth-fix' } } }), { peer: PEER, name: 'auth-fix' })
  assert.equal(mailRowThread({ from: PEER, to: '@org' }), null)
  assert.equal(mailRowThread({ from: 'scout', to: 'kid', _thread: 'auth-fix' }), null)
})

test('T8 "Include threads" would save one preset per name and links, never the contact', () => {
  const saved = (name: string) => name !== 'gone'
  const inbox = { threads: [
    th({ name: 'auth-fix', peer: '@net:alex.3f9c2a' }),
    th({ name: 'auth-fix', peer: '@net:acme' }),                                   // same name and links, another contact: one preset
    th({ name: 'auth-fix', peer: '@net:acme.two', weak: [{ name: 'kid' }] }),      // same name, other links: its own preset
    th({ name: 'lost', binder: { name: 'gone', kind: 'agent', pending: false } }), // nothing saved holds it: no preset
    th({ name: 'shut', open: false }),
  ] }
  const { presets, dropped } = threadPresetPreview(inbox, saved)
  assert.equal(dropped, 0)
  assert.equal(presets.length, 2)
  assert.deepEqual(presets.map((p) => p.name), ['auth-fix', 'auth-fix'])
  assert.deepEqual(presets.map((p) => p.weak).sort(), [[], ['kid']])
  assert.ok(presets.every((p) => !JSON.stringify(p).includes('alex') && !JSON.stringify(p).includes('acme')))
  assert.deepEqual(threadPresetPreview({}, saved), { presets: [], dropped: 0 })
})

test('T9 names and identity: the slug shown before creating, the key every link carries, the reference', () => {
  assert.equal(threadSlug('Release notes!'), 'release-notes')
  assert.equal(threadSlug('  Déjà vu -- 2 '), 'deja-vu-2')
  assert.equal(threadSlug('!!!'), '')
  assert.equal(threadSlug('a'.repeat(80)).length, 64)
  // the create form has no standing hint: the rule shows only for what a name cannot have (user 2026-12-04)
  assert.equal(threadNameNote(''), '', 'an empty field says nothing')
  assert.equal(threadNameNote('release-notes'), '', 'a valid name says nothing')
  assert.equal(threadNameNote('  release-notes '), '')
  assert.equal(threadNameNote('Release notes!'), `${THREAD_NAME_RULE} It will be named release-notes.`, 'POSITIVE CONTROL: an invalid character brings the rule')
  assert.equal(threadNameNote('!!!'), THREAD_NAME_RULE, 'nothing of it can be kept: the rule alone')
  assert.ok(THREAD_NAME_RULE.includes('64'))
  assert.equal(validThreadName('auth-fix'), true)
  for (const bad of ['', 'Auth', '-auth', 'auth-', 'auth--fix', 'auth_fix', 'auth.fix', 'a'.repeat(65)]) assert.equal(validThreadName(bad), false, bad)
  assert.equal(validThreadName('a'.repeat(64)), true)
  assert.equal(threadKey('@net:Alex.3f9c2a', 'auth-fix'), 'alex.3f9c2a/auth-fix')
  assert.deepEqual(parseThreadKey('alex.3f9c2a/auth-fix'), { peer: '@net:alex.3f9c2a', name: 'auth-fix' })
  assert.equal(parseThreadKey('alex.3f9c2a'), null)
  assert.equal(parseThreadKey('alex.3f9c2a/Auth'), null)
  assert.deepEqual(threadRef('acme', PEER, 'auth-fix'), { kind: 'thread', org: 'acme', contact: 'alex.3f9c2a', id: 'auth-fix' })
  assert.equal(threadRef('acme', '@org:other', 'auth-fix'), null)
})

// Review 2026-12-04, OT-14: a pending thread request is drawn with THE "Audience requested" card. The row made
// for it must be an event the card's decoder accepts, or the card falls back to plain text.
test('a thread request is the audience-requested event the shared card reads', async () => {
  const { threadRequestRow } = await import('../src/canvas/hubthreads')
  const { decodeEventRow } = await import('../src/events/decode')
  const { projectEvent } = await import('../src/events/project')
  const req = { id: 7, peer: PEER, thread: 'auth-fix', node: 'kid', kind: 'agent' as const, role: 'weak' as const,
    requested_by: 'kid', reason: 'I wrote the changelog', decider: 'scout' }
  const row = threadRequestRow(req, 'acme')
  const decoded = decodeEventRow(row, 'operator')
  assert.equal(decoded.kind, 'known', JSON.stringify(decoded))
  if (decoded.kind !== 'known') return
  assert.equal(decoded.event.variant, 'access.audience_requested')
  assert.equal(projectEvent(decoded.event, 'kid').title, 'Audience requested')
  const ev = row.ev as { stage: string; target: string; reason: string; from_node: string }
  assert.deepEqual([ev.stage, ev.from_node, ev.reason], ['target', 'kid', 'I wrote the changelog'])
  assert.equal(ev.target, 'a weak link to the thread auth-fix with @net:alex.3f9c2a')
  // the user's own to decide, for a project its manager asked for
  const mine = threadRequestRow({ ...req, node: 'ops', kind: 'project', role: 'primary', decider: 'user', reason: null }, 'acme')
  const e2 = mine.ev as { stage: string; target: string; reason: string }
  assert.deepEqual([e2.stage, e2.target, e2.reason], ['user', 'the binding of the thread auth-fix with @net:alex.3f9c2a, for the project ops', ''])
  assert.equal(decodeEventRow(mine, 'operator').kind, 'known')
  // NEGATIVE CONTROL: the decoder does refuse a row that is not that event
  assert.equal(decodeEventRow({ ...row, ev: { ...(row.ev as object), stage: 'nowhere' } }, 'operator').kind, 'unsupported')
})

// Review 2026-12-04, OT-14: a preset whose binder was left out of its template is used only with a chosen one.
test('a preset whose binder was left out owes a choice before it is used', async () => {
  const { presetBinderArg } = await import('../src/canvas/hubthreads')
  assert.deepEqual(presetBinderArg({}, undefined), {}, 'POSITIVE CONTROL: a preset that has its binder, or never had one, owes none')
  assert.deepEqual(presetBinderArg({ binder_missing: false }, 'a:scout'), {}, 'and no choice replaces a binder that is there')
  assert.equal(presetBinderArg({ binder_missing: true }, undefined), null)
  assert.equal(presetBinderArg({ binder_missing: true }, ''), null)
  assert.deepEqual(presetBinderArg({ binder_missing: true }, '@extern'), { agent: '@extern' }, 'nobody is bound: the org mailbox')
  assert.deepEqual(presetBinderArg({ binder_missing: true }, 'a:scout'), { agent: 'scout' })
  assert.deepEqual(presetBinderArg({ binder_missing: true }, 'p:ops'), { project: 'ops' })
  for (const bad of ['a:', 'p:', 'x:scout', 'scout']) assert.equal(presetBinderArg({ binder_missing: true }, bad), null, bad)
})

// Review 2026-12-04, OT-14 item 1: the tile's fourth choice and the question a drop on a thread chip asks. Both are
// the org mailbox's own dialog (ConfirmModal), mounted here.
test('the tile question offers "Open a thread…" to an agent, and says why when no hub has threads', async (t) => {
  const { flush, inAct, mountView } = await import('./harness')
  const { InboxReplaceConfirm } = await import('../src/canvas/inboxreplace')
  const buttons = () => [...document.querySelectorAll<HTMLButtonElement>('button')]
  let opened = 0, replaced = 0
  const view = await mountView(<InboxReplaceConfirm id="scout" current="front" onConfirm={() => { replaced++ }}
    onWeak={() => {}} onThread={() => { opened++ }} close={() => {}} />, (el) => el)
  await flush()
  const open = buttons().find((b) => b.textContent === 'Open a thread…')
  assert.ok(open && !open.disabled, buttons().map((b) => b.textContent).join('|'))
  await inAct(() => { open.click() })
  assert.deepEqual([opened, replaced], [1, 0], 'it neither replaces the holder nor adds a weak link')
  view.unmount()
  const off = await mountView(<InboxReplaceConfirm id="scout" current="front" onConfirm={() => {}}
    onThread={() => { opened++ }} threadWhy={NO_THREADS_HUB} close={() => {}} />, (el) => el)
  await flush()
  const disabled = buttons().find((b) => b.textContent === 'Open a thread…')!
  assert.deepEqual([disabled.disabled, disabled.title], [true, NO_THREADS_HUB])
  off.unmount()
  // NEGATIVE CONTROL: a project's drop, and an older engine, are asked what they always were
  const plain = await mountView(<InboxReplaceConfirm id="intake" current="front" onConfirm={() => {}} close={() => {}} />, (el) => el)
  t.after(() => plain.unmount())
  await flush()
  assert.ok(!buttons().some((b) => b.textContent === 'Open a thread…'))
})

test('a drop on a thread chip that asks first: bind or replace, or a weak link for an agent', async (t) => {
  const { flush, inAct, mountView } = await import('./harness')
  const { ThreadDropConfirm } = await import('../src/canvas/inboxreplace')
  const buttons = () => [...document.querySelectorAll<HTMLButtonElement>('button')]
  let bound = 0, weak = 0
  const view = await mountView(<ThreadDropConfirm id="kid" thread="auth-fix" replaces="scout"
    onBind={() => { bound++ }} onWeak={() => { weak++ }} close={() => {}} />, (el) => el)
  await flush()
  assert.match(document.body.textContent ?? '', /Replace scout as the binder of the thread auth-fix with kid\?/)
  assert.match(document.body.textContent ?? '', /Or give kid a weak link: it may write in the thread and gets the replies to its own messages, and new mail still goes to scout\./)
  await inAct(() => { buttons().find((b) => b.textContent === 'Add a weak link')!.click() })
  assert.deepEqual([bound, weak], [0, 1])
  view.unmount()
  // a thread nobody is bound to, and a project (no weak link is offered)
  const free = await mountView(<ThreadDropConfirm id="ops" thread="auth-fix" replaces={null} onBind={() => { bound++ }} close={() => {}} />, (el) => el)
  t.after(() => free.unmount())
  await flush()
  assert.match(document.body.textContent ?? '', /Bind the thread auth-fix to ops\?/)
  assert.ok(!buttons().some((b) => b.textContent === 'Add a weak link'))
  await inAct(() => { buttons().find((b) => b.textContent === 'Bind')!.click() })
  assert.equal(bound, 1)
})

// USER 2026-12-04 mbbad86631ed1 and m2950bea2b35d: a thread is refused only when no hub that reaches the contact has
// threads; the reason names the hubs.
test('newThreadOff: per contact, any hub with threads is enough; a hub that says nothing is not counted against', async () => {
  const { newThreadOff } = await import('../src/canvas/hubthreads')
  const old = { enabled: true, name: 'depot', version: 'v2.6.1', address: 'http://d:8765', features: ['blocks'], roster: [{ slug: 'Sam.77aa01' }, { slug: 'both.1b2c3d' }] }
  const cap = { enabled: true, name: 'office', version: '2.7.0', address: 'http://o:8765', features: ['threads'], roster: [{ slug: 'alex.3f9c2a' }, { slug: 'both.1b2c3d' }] }
  assert.equal(newThreadOff('alex.3f9c2a', [old, cap]), null)
  assert.equal(newThreadOff('both.1b2c3d', [old, cap]), null, 'the capable hub is the way')
  assert.equal(newThreadOff('@net:sam.77aa01', [old, cap]), 'Mail hub depot (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later.')
  // two hubs without, one with no name and no version (a v1 hub): by its address
  const v1 = { enabled: true, address: 'http://h:8765', features: [], roster: [{ slug: 'sam.77aa01' }] }
  assert.equal(newThreadOff('sam.77aa01', [old, v1]), 'Mail hubs depot (Mail hub 2.6.1) and http://h:8765 have no thread support: threads need Mail hub 2.7.0 or later.')
  // not counted against threads: a hub whose features are not told, a hub switched off, an address nobody lists
  assert.equal(newThreadOff('sam.77aa01', [old, { enabled: true, roster: [{ slug: 'sam.77aa01' }] }]), null)
  assert.equal(newThreadOff('sam.77aa01', [{ ...cap, roster: old.roster, enabled: false }, old]), 'Mail hub depot (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later.')
  assert.equal(newThreadOff('new.000000', [old, cap]), null)
  assert.equal(newThreadOff('', [old]), null)
  assert.equal(newThreadOff('sam.77aa01', null), null)
  // Review 2026-12-04 (@threads-astra): as the engine, only CONNECTED hubs count. A hub that is away and had
  // threads (or told nothing) does not keep Create on when the only connected hub that reaches the contact is old
  const away = { ...cap, roster: old.roster, connected: false }
  assert.equal(newThreadOff('sam.77aa01', [{ ...old, connected: true }, away]), 'Mail hub depot (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later.')
  assert.equal(newThreadOff('sam.77aa01', [{ ...old, connected: true }, { enabled: true, connected: false, roster: old.roster }]), 'Mail hub depot (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later.')
  assert.equal(newThreadOff('sam.77aa01', [{ ...old, connected: true }, { ...away, connected: true }]), null, 'POSITIVE CONTROL: connected, it is the way')
  assert.equal(newThreadOff('sam.77aa01', [{ ...old, connected: false }]), null, 'nothing connected reaches it: the engine says so')
  // no hub of the org has threads: the hubs are named there too
  const { noThreadsHubWhy } = await import('../src/canvas/hubthreads')
  assert.equal(noThreadsHubWhy([old, { ...v1, enabled: false }]), 'Mail hub depot (Mail hub 2.6.1) has no thread support: threads need Mail hub 2.7.0 or later.')
  assert.equal(noThreadsHubWhy(null), NO_THREADS_HUB)
})

// USER 2026-12-05 mbfc246671045 + m626fc33b89af: with several org-mailbox holders allowed, a thread may have several
// binders and they work as the holders do (docket threads-allow-several-bound-agents-per-thread-wh). The feed gives
// `binders` (the first granted first); `binder` stays the first, for older readers.
test('T10 several binders: a solid line to each, the chip, the drop adds, the row and the title name them all', () => {
  const two = th({ binder: { name: 'scout', kind: 'agent', pending: false },
    binders: [{ name: 'scout', kind: 'agent', pending: false }, { name: 'intake', kind: 'project', pending: true }] } as Partial<HubThread>)
  // a solid line from the chip to EACH binder; a pending one fainter
  const lines = threadLines({ threads: [two] }, false, TILE)
  assert.deepEqual(lines.map((l) => [l.to, l.cls]).sort(), [['intake', 'edge thread-line pending'], ['scout', 'edge thread-line']])
  // the chip: tinted as a project only when every binder is one; pending while any is
  assert.equal(threadChipClass(two), 'wd-chip thread-chip pending')
  const projects = th({ binder: { name: 'intake', kind: 'project' },
    binders: [{ name: 'intake', kind: 'project' }, { name: 'pool', kind: 'project' }] } as Partial<HubThread>)
  assert.equal(threadChipClass(projects), 'wd-chip thread-chip project')
  // with several allowed a drop ADDS a binder (as a drop on the tile adds a holder); one allowed: it replaces
  assert.deepEqual(threadChipDropAction(two, 'lee', 'agent', 'holder', true), { kind: 'bind', replaces: null })
  assert.deepEqual(threadChipDropAction(two, 'lee', 'agent', 'ask', true), { kind: 'ask', weakOk: true, replaces: null })
  assert.equal(threadDropHint(two, 'lee', 'agent', 'holder', true), 'Drop: lee becomes a binder of auth-fix, beside scout and project intake')
  assert.equal(threadChipDropAction(two, 'intake', 'project', 'holder', true).kind, 'noop', 'the second binder already holds it')
  assert.deepEqual(threadChipDropAction(th(), 'lee', 'agent', 'holder', false), { kind: 'bind', replaces: 'scout' }, 'POSITIVE CONTROL: one binder allowed')
  // a node that binds it is offered as neither binder nor weak link again
  const nodes = [{ id: 'scout', state: 'live', tier: 'opus' }, { id: 'intake', state: 'live', kind: 'project' }, { id: 'lee', state: 'live', tier: 'opus' }]
  assert.deepEqual(threadNodeChoices(nodes, 'binder', two).map((c) => c.id), ['lee'])
  assert.deepEqual(threadNodeChoices(nodes, 'weak', two).map((c) => c.id), ['lee'])
  // the row: with several allowed a bound thread is offered another binder, not a move
  assert.deepEqual(threadRowActions(two, 'ok', true).actions, ['bind', 'unbind', 'weak', 'close'])
  assert.deepEqual(threadRowActions(two, 'ok', false).actions, ['move', 'unbind', 'weak', 'close'], 'POSITIVE CONTROL')
  // the title names every binder
  assert.match(threadTitle(two, PEER, 'auth-fix'), /Bound to scout and project intake \(pending/)
  // the list signature sees the second binder
  assert.notEqual(threadsSig([two]), threadsSig([th()]))
})

test('T12 threadRows respects nowMs and threadNeedsSeenTick guards the 30 s re-tick', () => {
  const t0 = Date.parse('2026-12-05T15:00:00.000Z')
  const t1 = Date.parse('2026-12-05T15:05:00.000Z')
  const seen = th({ name: 'alpha', peer_active_at: '2026-12-05T14:55:00.000Z' })
  assert.equal(threadRows([seen], t0)[0]!.status.peer, 'Contact last seen 5m ago')
  assert.equal(threadRows([seen], t1)[0]!.status.peer, 'Contact last seen 10m ago')
  assert.equal(threadNeedsSeenTick(seen), true)
  assert.equal(threadNeedsSeenTick(th({ peer_active_now: true, peer_active_at: '2026-12-05T14:55:00.000Z' })), false)
  assert.equal(threadNeedsSeenTick(th({ open: false, peer_active_at: '2026-12-05T14:55:00.000Z' })), false)
  assert.equal(threadNeedsSeenTick(th({})), false)
})

// Q10 (@coordinator-opus m9bd3b8f6ee80): a template preset keeps every binder; one with several, applied where one
// binder is allowed, asks which one first.
test('T11 presets with several binders: the preview keeps every saved binder, the row names them, one allowed asks for the one', () => {
  const two = th({ name: 'pair', binders: [{ name: 'scout', kind: 'agent' }, { name: 'leaf', kind: 'agent' }, { name: 'outsider', kind: 'agent' }] } as Partial<HubThread>)
  const { presets } = threadPresetPreview({ threads: [two] }, (n) => n !== 'outsider')
  assert.deepEqual(presets.map((p) => [p.name, p.binder?.name, (p as { more_binders?: string[] }).more_binders]), [['pair', 'scout', ['leaf']]])
  const p = { binder: { name: 'scout', kind: 'agent' as const }, binders: [{ name: 'scout', kind: 'agent' as const }, { name: 'leaf', kind: 'agent' as const }], weak: [] }
  assert.equal(presetLinksWords(p), '→ scout and leaf')
  // several holders allowed: nothing to choose; one allowed: the one binder is chosen first
  assert.deepEqual(presetBinderArg(p, undefined, true), {})
  assert.equal(presetBinderArg(p, undefined, false), null)
  assert.deepEqual(presetBinderArg(p, 'a:leaf', false), { agent: 'leaf' })
  assert.deepEqual(presetBinderArg({ binder: p.binder, weak: [] }, undefined, false), {}, 'POSITIVE CONTROL: one binder owes no choice')
})

// Ruling (@coordinator-opus 2026-12-08 m6af32c3ed75e, docket copy-thread-mention-context-menu-entry-in-hubcha):
// Orgtree keeps "Copy reference" on hub thread menus; pin that its copied text is the exact @thread mention and
// round-trips through parseRef for both local and remote org windows.
test('T13 hubThreadMenuEntries Copy reference copies exact @thread mention and round-trips through parseRef', async (t) => {
  const { flush, inAct, mountView } = await import('./harness')
  const { hubThreadMenuEntries } = await import('../src/canvas/hubthreadsui')
  const { isMenuItem } = await import('../src/canvas/contextmenu')
  const { parseRef } = await import('../src/canvas/workrefs')
  const { useRemoteHere } = await import('../src/remotehere')
  const { remoteFeed, remoteView } = await import('./remotefeed.fixture')

  const writes: string[] = []
  const nav = window.navigator as unknown as Record<string, unknown>
  const hadClip = Object.getOwnPropertyDescriptor(nav, 'clipboard')
  Object.defineProperty(nav, 'clipboard', {
    configurable: true,
    value: { writeText: (text: string) => { writes.push(text); return Promise.resolve() } },
  })
  t.after(() => {
    if (hadClip) Object.defineProperty(nav, 'clipboard', hadClip)
    else delete nav.clipboard
  })

  function Here() { useRemoteHere(); return null }
  const galaxy = remoteView({ orgs: [{ alias: 'acme-galaxy', remote_slug: 'acme', name: 'Acme', local_id: -1, gone: false }] })
  const feed = remoteFeed(t, () => new Response('{}'))
  const view = await mountView(<Here />, (el) => el)
  t.after(() => view.unmount())
  await feed.remotes([galaxy], undefined)

  const anchor = document.createElement('button')
  const toasts: string[] = []
  const localMenu = hubThreadMenuEntries('acme', threadKey(PEER, 'auth-fix'), anchor, (lines) => { toasts.push(...lines) })
  const localCopy = localMenu.find((e) => isMenuItem(e) && e.label === 'Copy reference')
  assert.ok(localCopy && isMenuItem(localCopy), 'local thread menu offers Copy reference')
  assert.equal(localCopy.title, '@thread:acme/alex.3f9c2a/auth-fix')
  await inAct(async () => { localCopy.onSelect(); await flush(3) })
  assert.deepEqual(writes, ['@thread:acme/alex.3f9c2a/auth-fix'])
  assert.deepEqual(toasts, ['Copied!'])
  assert.deepEqual(parseRef(writes[0]!), { kind: 'thread', org: 'acme', contact: 'alex.3f9c2a', id: 'auth-fix' })

  // Remote org window: alias "acme-galaxy" copies the owning engine's slug "acme" and round-trips back to "acme-galaxy"
  writes.length = 0
  toasts.length = 0
  await feed.remotes([galaxy], galaxy)
  const remoteMenu = hubThreadMenuEntries('acme-galaxy', threadKey(PEER, 'auth-fix'), anchor, (lines) => { toasts.push(...lines) })
  const remoteCopy = remoteMenu.find((e) => isMenuItem(e) && e.label === 'Copy reference')
  assert.ok(remoteCopy && isMenuItem(remoteCopy), 'remote thread menu offers Copy reference')
  assert.equal(remoteCopy.title, '@thread:acme/alex.3f9c2a/auth-fix')
  await inAct(async () => { remoteCopy.onSelect(); await flush(3) })
  assert.deepEqual(writes, ['@thread:acme/alex.3f9c2a/auth-fix'])
  assert.deepEqual(toasts, ['Copied!'])
  assert.deepEqual(parseRef(writes[0]!), { kind: 'thread', org: 'acme-galaxy', contact: 'alex.3f9c2a', id: 'auth-fix' })
  await feed.remotes([galaxy], undefined)
})
