// Proof: a thread from when both sides had one Mail hub goes on the other shared
// hubs with the next message, with Orgtree's and Hubchat's own code (user 2026-12-22;
// docket threads-on-several-mail-hubs; @coordinator-opus m0aaecf3b2aa1).
//   hubs     A and B, C without multi-hub delivery (--old-hub)
//   org      rhea holds the org mailbox, finn below her is bound to the threads
//   Pat      desk on A, later on B too; phone, later, on B only
//   Kim      Hubchat, desk on A, later on B too; writes to Rob: desk on A, phone, later,
//            on B only
//   Quinn    one device, on A, later on C too
//   The threads are made and written in while everybody has hub A alone.
//   1  the next message, from each app: the thread is on B too, the message reaches the
//      phone; one thread, its older messages stay on A, the unread count goes on
//   2  finn stays bound: woken once by the message that spreads it, and by the next
//   3  both apps write at the same moment
//   4  B is down: the message doesn't wait; when it is back B gets the thread and then
//      that message, so a device on B alone misses nothing. Old threads and ones made
//      while B is down, from both apps (@coordinator-opus mead013ee57cd)
//   5  a closed thread isn't copied until it is reopened, also by a message itself
//   6  a thread hub B cleaned up (closed for 30 days, without mail there) goes on it
//      again once it is reopened and written in (@coordinator-opus m355955e00022)
//   7  C gets no thread
//   8  finn writes in 34 old threads at once, and a hub takes 30 new threads a minute:
//      the desk has every message soon, the phone, on B alone, every one once
//      (@coordinator-opus m6f14e4d81f6b)
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-old-threads.mjs
//   --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <HUB_TEST_PG folder>
//   --old-hub <orgtree-mailhub.exe 2.12, for the hub without it; needed when --hub is 2.13.0 or newer>

import crypto from 'node:crypto'

import { Proof } from '../proof.mjs'
import { HubWorld, person } from '../realhubs.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
let world, A, B, C

export async function setup(flags) {
  for (const k of ['hub', 'device', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'mhold').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true })
  C = await world.hub(flags['old-hub'] ?? flags.hub, 'c', { multihub: false })
  return { hub: flags.hub, reachHubs: [A.url, B.url, C.url],
    fixture: { org: { name: 'Two hubs' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 8 }, { name: 'finn', tier: 'haiku', parent: 'rhea', grant: 0 }],
      scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-old-threads')
  try { return await proof(rig, p, flags) } finally {
    for (const h of world.hubs) p.file(`hub-${h.name}.json`, h.health)
    p.keep(rig, { agents: ['rhea', 'finn'], grep: /net\.|hub|route|copy|copies|thread/i })
    world.stop()
  }
}

async function proof(rig, p, flags) {
  const q = s => String(s).replace(/'/g, "''")
  // --quick: short waits, for a run on versions that don't have it. Connecting (120 s) keeps its time
  const wait = async (what, timeout, fn) => { try { return await rig.waitFor(fn, { what, timeout: flags.quick && timeout !== 120000 ? Math.min(timeout, 20000) : timeout }) } catch (e) { p.note(e.message); return null } }
  const engineOn = async hubs => !!await wait(`the org to be connected to ${hubs.map(h => h.name)}`, 120000, async () => {
    const t = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    return hubs.every(h => t.some(x => x.address === h.url && x.connected)) || null
  })
  const useHubs = async hubs => {
    // a hub that stays keeps its id, as in the app
    const known = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: hubs.map(h => { const id = known.find(x => x.address === h.url)?.id; return { ...(id ? { id } : {}), address: h.url, enabled: true } }) })
    return engineOn(hubs)
  }
  const deviceOn = async (d, h) => !!await wait(`${d.name} to be connected to ${h.name}`, 120000, async () => (await d.connected()).includes(h.url) || null)
  const join = async (d, h) => { await d.ask('add_hub', { address: h.url }); return deviceOn(d, h) }

  if (!p.check('the engine connects to hub A alone', await useHubs([A]))) return p.summary()
  const identity = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(rig.org)}' AND state = 'active'`).i
  const org = { address: (typeof identity === 'string' ? JSON.parse(identity) : identity).slug }
  const pat = person('pat'), quinn = person('quinn'), kim = person('kim'), rob = person('rob')
  const desk = world.device(flags.device, pat, 'desk'), phone = world.device(flags.device, pat, 'phone'), q1 = world.device(flags.device, quinn, 'quinn')
  const kDesk = world.device(flags.device, kim, 'kim-desk'), rDesk = world.device(flags.device, rob, 'rob-desk'), rPhone = world.device(flags.device, rob, 'rob-phone')
  if (!p.check('Pat\'s, Kim\'s and Rob\'s desks and Quinn connect to hub A alone', await join(desk, A) && await join(q1, A) && await join(kDesk, A) && await join(rDesk, A))) return p.summary()

  // ---- helpers
  const thread = (action, who, name, more = {}) => rig.tool('rhea', 'orgtree_thread', { action, peer: `@net:${who.address}`, thread: name, ...more })
  const must = async (what, promise) => { const r = await promise; if (!r.ok) p.check(what, false, r); return r.ok }
  const onHub = async (h, who, name, other = org.address) => (await h.ok('GET', `/api/threads?with=${other}&state=all&limit=200`, who)).threads.find(t => t.thread === name) ?? null
  const states = async (who, name, hubs = [A, B], other) => Object.fromEntries(await Promise.all(hubs.map(async h => [h.name, (await onHub(h, who, name, other))?.state ?? 'none'])))
  const inEngine = (who, name) => rig.sql(`SELECT hub, open, thread_of FROM ot.hub_threads WHERE name = '${q(name)}' AND peer LIKE '%${who.address}'`)
  const binders = (who, name) => rig.sql(`SELECT a.name FROM ot.hub_thread_links l JOIN ot.agents a ON a.id = l.node_id WHERE l.name = '${q(name)}' AND l.peer LIKE '%${who.address}' AND l.role = 'primary' AND l.ended_at IS NULL`).map(r => r.name)
  const inDevice = async (d, name, other = org.address) => (await d.ask('threads')).filter(t => t.contact === other && t.thread === name)
  const write = (body, name, who = pat) => must(`finn can send "${body}"`, rig.tool('finn', 'orgtree_message', { to: `@net:${who.address}`, body, thread: name }))
  const say = (body, name, d = desk, to = org.address) => d.ask('send', { id: crypto.randomUUID(), peer: `${to}/${name}`, body }).catch(e => p.check(`${d.name} can send "${body}"`, false, e.message))
  const shown = (d, body, name, other = org.address) => d.shown(`${other}/${name}`, body)
  const arrives = (d, body, name, timeout = 90000, other) => wait(`${d.name} to show "${body}"`, timeout, async () => (await shown(d, body, name, other)).times > 0 || null)
  const wakes = (agent, body) => rig.fakeLog(agent).filter(l => l.kind === 'turn' && JSON.stringify(l.prompt ?? '').includes(body)).length
  const woken = async (what, body, name) => {
    await wait(`finn's turn with "${body}"`, 90000, () => wakes('finn', body) || null)
    await sleep(8000)
    const got = { finn: wakes('finn', body), rhea: wakes('rhea', body), rows: rig.sql(`SELECT hub_thread FROM ot.org_inbox WHERE dir = 'in' AND body = '${q(body)}'`).map(r => r.hub_thread) }
    return p.check(what, got.finn === 1 && got.rhea === 0 && got.rows.length === 1 && got.rows[0] === name, got)
  }
  const once = async (what, devices, body, name, other, timeout) => {
    const t = Date.now()
    for (const d of devices) await arrives(d, body, name, timeout, other)
    const ms = Date.now() - t
    await sleep(6000)
    const seen = {}
    for (const d of devices) seen[d.name] = await shown(d, body, name, other)
    return p.check(what, Object.values(seen).every(s => s.times === 1 && s.alerts === 1), { waited_ms: ms, ...seen })
  }
  /** On A and B, one thread in Orgtree and on the desk, on both hubs there, finn still its binder. */
  const spread = async (what, name, timeout = 90000) => {
    const look = async () => {
      const e = inEngine(pat, name), t = await inDevice(desk, name)
      return { hubs: await states(pat, name), engine: { hubs: e.length, threads: new Set(e.map(x => x.thread_of)).size, open: e.map(x => x.open) }, desk: { threads: t.length, hubs: t[0]?.hubs.length ?? 0, open: t[0]?.open }, binders: binders(pat, name) }
    }
    const good = v => v.hubs.a === 'open' && v.hubs.b === 'open' && v.engine.hubs === 2 && v.engine.threads === 1 && v.engine.open.every(Boolean) && v.desk.threads === 1 && v.desk.hubs === 2 && v.desk.open && v.binders.length === 1 && v.binders[0] === 'finn'
    await wait(`${name} to be on both hubs everywhere`, timeout, async () => good(await look()) || null)
    const v = await look()
    return p.check(what, good(v), v)
  }

  // ---- the old threads, with a message each way
  await wait('the org and Pat to know each other', 60000, async () => (await A.ok('GET', '/api/roster', pat)).roster.some(r => r.slug === org.address) || null)
  await sleep(4000)
  const kims = ['down-kim', 'shut-kim']
  const byOrg = ['old-org', 'both', 'down-org', 'shut-org', 'shut-write'], byPat = ['old-pat', 'down-pat', 'shut-pat']
  for (const n of byOrg) await must(`rhea makes ${n}`, thread('create', pat, n, { agent: 'finn' }))
  for (const n of byPat) await desk.ask('create_thread', { peer: org.address, thread: n })
  for (const n of byPat) {
    await wait(`the engine to hear of ${n}`, 60000, () => inEngine(pat, n).length || null)
    await must(`finn is bound to ${n}`, thread('grant', pat, n, { agent: 'finn' }))
  }
  await must('rhea makes a thread with Quinn', thread('create', quinn, 'plain', { agent: 'finn' }))
  for (const n of [...byOrg, ...byPat]) { await write(`EARLIER in ${n}`, n); await say(`EARLIER from Pat in ${n}`, n) }
  for (const n of [...byOrg, ...byPat]) { await arrives(desk, `EARLIER in ${n}`, n); await wait(`finn to have the earlier one in ${n}`, 60000, () => wakes('finn', `EARLIER from Pat in ${n}`) || null) }
  for (const n of kims) {
    await kDesk.ask('create_thread', { peer: rob.address, thread: n })
    await say(`EARLIER in ${n}`, n, kDesk, rob.address)
    await arrives(rDesk, `EARLIER in ${n}`, n, 60000, kim.address)
  }
  // a hub takes 30 new threads a minute, so in two parts
  const many = Array.from({ length: 34 }, (_, i) => `many-${i + 1}`)
  for (const n of many) {
    if (n === 'many-18') await sleep(65000)
    await must(`rhea makes ${n}`, thread('create', pat, n, { agent: 'finn' }))
  }
  await wait('Pat to have all of them', 60000, async () => { const t = await desk.ask('threads'); return many.every(n => t.some(x => x.thread === n)) || null })
  await must('rhea closes shut-write', thread('close', pat, 'shut-write'))
  await kDesk.ask('set_thread_open', { peer: rob.address, thread: 'shut-kim', open: false })
  await must('rhea closes shut-org', thread('close', pat, 'shut-org'))
  await desk.ask('set_thread_open', { peer: org.address, thread: 'shut-pat', open: false })

  // ---- the other hubs come in
  const joined = [await useHubs([A, B, C]), await join(desk, B), await join(phone, B), await join(q1, C), await join(kDesk, B), await join(rPhone, B)]
  if (!p.check('the org, Pat, Kim, Rob and Quinn are on their new hubs', joined.every(Boolean), joined)) return p.summary()
  await sleep(30000)
  const still = Object.fromEntries(await Promise.all([...byOrg, ...byPat].map(async n => [n, (await states(pat, n)).b])))
  for (const n of kims) still[n] = (await states(kim, n, [A, B], rob.address)).b
  p.check('nobody has written yet: every old thread is on hub A alone', Object.values(still).every(s => s === 'none'), still)

  // ---- 1 and 2
  const unread = (await shown(desk, 'EARLIER in old-org', 'old-org')).unread
  const made = async n => { const t = (await inDevice(desk, n))[0]; return { by: t?.created_by, at: t?.created_at } }
  const first = { org: await made('old-org'), pat: await made('old-pat') }
  const m1 = 'ONE: finn writes in the old thread'
  await write(m1, 'old-org')
  await once('1: from Orgtree: the next message in an old thread reaches the desk and the phone, which has only hub B, once', [desk, phone], m1, 'old-org')
  await spread('1: and the thread is on both hubs, still one thread, still finn\'s', 'old-org')
  const old1 = { desk: await shown(desk, 'EARLIER in old-org', 'old-org'), phone: (await shown(phone, 'EARLIER in old-org', 'old-org')).times }
  p.check('1: its older messages are on the desk once and stay on hub A; the unread count goes on', old1.desk.times === 1 && old1.desk.hubs.length === 1 && old1.phone === 0 && old1.desk.unread === unread + 1, { unread_before: unread, ...old1 })
  const m2 = 'TWO: Pat writes in the old thread'
  await say(m2, 'old-pat')
  await woken('2: from Hubchat: the message that spreads the thread wakes finn once, nobody else', m2, 'old-pat')
  await spread('1: and that thread is on both hubs, still one thread, still finn\'s', 'old-pat')
  p.check('1: Pat\'s phone, on hub B alone, has that thread', !!await wait('the phone to have old-pat', 60000, async () => (await inDevice(phone, 'old-pat')).length === 1 || null))
  const now = { org: await made('old-org'), pat: await made('old-pat') }
  p.check('1: who made each thread, and when, is still as in the original', !!first.org.by && JSON.stringify(first) === JSON.stringify(now), { first, now })
  const m2b = 'TWO: and from the phone, which knows only hub B'
  await say(m2b, 'old-org', phone)
  await woken('2: a message from the phone, through the new hub, wakes finn once, in the same thread', m2b, 'old-org')

  // ---- 3
  const m3 = 'THREE: finn, at the same moment', m3b = 'THREE: Pat, at the same moment'
  await Promise.all([write(m3, 'both'), say(m3b, 'both')])
  await once('3: both apps write at once: finn\'s message shows once on each device', [desk, phone], m3, 'both')
  await woken('3: and Pat\'s wakes finn once', m3b, 'both')
  await spread('3: and it is one thread on both hubs', 'both')

  // ---- 4
  B.stop()
  await sleep(8000)
  const m4 = 'FOUR: finn, while hub B is down', m4b = 'FOUR: Pat, while hub B is down'
  let t0 = Date.now()
  await write(m4, 'down-org')
  await arrives(desk, m4, 'down-org', 60000)
  const took = Date.now() - t0
  p.check('4: hub B is down: finn\'s message in an old thread doesn\'t wait for it', took < 20000 && (await shown(desk, m4, 'down-org')).times === 1, { ms: took })
  t0 = Date.now()
  await say(m4b, 'down-pat')
  await wait('finn\'s turn', 60000, () => wakes('finn', m4b) || null)
  const took2 = Date.now() - t0
  p.check('4: nor does Pat\'s', took2 < 20000 && wakes('finn', m4b) === 1, { ms: took2 })
  const m4k = 'FOUR: Kim to Rob, while hub B is down', m4n = 'FOUR: finn, in a thread made while hub B is down', m4kn = 'FOUR: Kim, in a thread made while hub B is down'
  t0 = Date.now()
  await say(m4k, 'down-kim', kDesk, rob.address)
  await arrives(rDesk, m4k, 'down-kim', 60000, kim.address)
  const took3 = Date.now() - t0
  p.check('4: nor Kim\'s to Rob', took3 < 20000 && (await shown(rDesk, m4k, 'down-kim', kim.address)).times === 1, { ms: took3 })
  await must('rhea makes a new thread', thread('create', pat, 'new-org', { agent: 'finn' }))
  await write(m4n, 'new-org')
  await kDesk.ask('create_thread', { peer: rob.address, thread: 'new-kim' })
  await say(m4kn, 'new-kim', kDesk, rob.address)
  await once('4: a new thread, made while hub B is down: finn\'s message is on the desk at once', [desk], m4n, 'new-org')
  await once('4: and Kim\'s on Rob\'s desk', [rDesk], m4kn, 'new-kim', kim.address)
  await B.start()
  await engineOn([A, B]); await deviceOn(desk, B); await deviceOn(phone, B); await deviceOn(kDesk, B); await deviceOn(rPhone, B)
  await spread('4: hub B is back and gets the thread Orgtree wrote in', 'down-org', 360000)
  await spread('4: and the one Hubchat wrote in', 'down-pat', 360000)
  // Orgtree's pauses between tries grow to 5 minutes
  await once('4: finn\'s message from meanwhile reaches the phone, which has only hub B, once', [desk, phone], m4, 'down-org', undefined, 360000)
  await once('4: and Kim\'s reaches Rob\'s', [rDesk, rPhone], m4k, 'down-kim', kim.address, 360000)
  await once('4: in the new thread too: finn\'s message', [desk, phone], m4n, 'new-org', undefined, 360000)
  await once('4: and Kim\'s', [rDesk, rPhone], m4kn, 'new-kim', kim.address, 360000)
  for (const n of ['down-kim', 'new-kim']) {
    const v = { hubs: await states(kim, n, [A, B], rob.address), kim: (await inDevice(kDesk, n, rob.address)).map(t => t.hubs.length), rob: (await inDevice(rDesk, n, kim.address)).length }
    p.check(`4: ${n} is on both hubs, one thread`, v.hubs.a === 'open' && v.hubs.b === 'open' && v.kim.length === 1 && v.kim[0] === 2 && v.rob === 1, v)
  }
  const m4c = 'FOUR: finn, once hub B is back'
  await write(m4c, 'down-org')
  await once('4: the next one in it reaches both devices, once', [desk, phone], m4c, 'down-org')
  p.check('4: and nothing before it shows or wakes twice', (await shown(desk, m4, 'down-org')).times === 1 && wakes('finn', m4b) === 1)

  // ---- 5
  const shut = { org: await states(pat, 'shut-org'), pat: await states(pat, 'shut-pat') }
  p.check('5: the closed old threads are still on hub A alone, closed', Object.values(shut).every(s => s.a === 'closed' && s.b === 'none'), shut)
  await must('rhea reopens shut-org', thread('reopen', pat, 'shut-org'))
  await desk.ask('set_thread_open', { peer: org.address, thread: 'shut-pat', open: true })
  await wait('both to be open on A', 60000, async () => ((await states(pat, 'shut-org')).a === 'open' && (await states(pat, 'shut-pat')).a === 'open') || null)
  const m5 = 'FIVE: finn, after reopening', m5b = 'FIVE: Pat, after reopening'
  await write(m5, 'shut-org')
  await once('5: reopened in Orgtree, then written in: the message reaches both devices, once', [desk, phone], m5, 'shut-org')
  await spread('5: and the thread is on both hubs, open', 'shut-org')
  await say(m5b, 'shut-pat')
  await woken('5: reopened in Hubchat, then written in: finn is woken once', m5b, 'shut-pat')
  await spread('5: and that thread is on both hubs, open', 'shut-pat')

  const m5c = 'FIVE: finn, in a thread that is still closed', m5k = 'FIVE: Kim, in a thread that is still closed'
  await write(m5c, 'shut-write')
  await once('5: a message from finn that reopens a closed old thread itself reaches both devices, once', [desk, phone], m5c, 'shut-write', undefined, 360000)
  await spread('5: and the thread is on both hubs, open', 'shut-write')
  await say(m5k, 'shut-kim', kDesk, rob.address)
  await once('5: and one from Kim reaches both of Rob\'s, once', [rDesk, rPhone], m5k, 'shut-kim', kim.address, 360000)
  const sk = await states(kim, 'shut-kim', [A, B], rob.address)
  p.check('5: and that thread is on both hubs, open', sk.a === 'open' && sk.b === 'open', sk)

  // ---- 6: hub B's own clean-up takes a closed thread without mail
  for (const [n, make] of [['gone-org', () => must('rhea makes gone-org', thread('create', pat, 'gone-org', { agent: 'finn' }))], ['gone-pat', () => desk.ask('create_thread', { peer: org.address, thread: 'gone-pat' })]]) {
    await make()
    await wait(`${n} to be on both`, 90000, async () => Object.values(await states(pat, n)).every(s => s === 'open') || null)
    await must(`finn is bound to ${n}`, thread('grant', pat, n, { agent: 'finn' }))
    await must(`rhea closes ${n}`, thread('close', pat, n))
    await wait(`${n} to be closed on both`, 90000, async () => Object.values(await states(pat, n)).every(s => s === 'closed') || null)
  }
  await sleep(5000)
  B.stop()
  world.sql(B, "UPDATE mailhub.threads SET state_at = state_at - interval '40 days', created_at = created_at - interval '40 days' WHERE thread IN ('gone-org', 'gone-pat')")
  await B.start()
  await engineOn([A, B]); await deviceOn(desk, B); await deviceOn(phone, B)
  await wait('both apps to hear that hub B removed them', 90000, async () => {
    for (const n of ['gone-org', 'gone-pat']) if (inEngine(pat, n).length !== 1 || (await inDevice(desk, n))[0]?.hubs.length !== 1) return null
    return true
  })
  const swept = { org: await states(pat, 'gone-org'), pat: await states(pat, 'gone-pat') }
  if (p.check('6: hub B removed two closed, empty threads by itself; hub A still has them', Object.values(swept).every(s => s.a === 'closed' && s.b === 'none'), swept)) {
    await must('rhea reopens gone-org', thread('reopen', pat, 'gone-org'))
    await desk.ask('set_thread_open', { peer: org.address, thread: 'gone-pat', open: true })
    await sleep(3000)
    const m6 = 'SIX: finn, in a thread hub B removed', m6b = 'SIX: Pat, in a thread hub B removed'
    await write(m6, 'gone-org')
    await once('6: reopened and written in by finn: the message reaches both devices, once', [desk, phone], m6, 'gone-org')
    await say(m6b, 'gone-pat')
    await woken('6: reopened and written in by Pat: finn is woken once', m6b, 'gone-pat')
    await spread('6: the one finn wrote in is on hub B again, one thread, open', 'gone-org')
    await spread('6: and so is the one Pat wrote in', 'gone-pat')
  }

  // ---- 7
  const m7 = 'SEVEN: finn to Quinn, on A and C'
  await write(m7, 'plain', quinn)
  await once('7: in Quinn\'s old thread the message arrives once', [q1], m7, 'plain')
  await sleep(20000)
  const c = await states(quinn, 'plain', [A, C])
  p.check('7: hub C, without multi-hub delivery, gets no copy of the thread', c.a === 'open' && c.c === 'none', c)

  // ---- 8
  await sleep(60000)
  const before = await Promise.all(many.map(async n => (await states(pat, n)).b))
  p.check('8: the 34 old threads are on hub A alone', before.every(s => s === 'none'), before.filter(s => s !== 'none').length)
  const m8 = n => `EIGHT: finn in ${n}.`
  const have = async d => (await Promise.all(many.map(n => shown(d, m8(n), n)))).map(s => ({ times: s.times, alerts: s.alerts }))
  const all = v => v.every(s => s.times > 0)
  t0 = Date.now()
  await Promise.all(many.map(n => write(m8(n), n)))
  const wrote = Date.now() - t0
  await wait('the desk to show all 34', 120000, async () => all(await have(desk)) || null)
  const onDesk = Date.now() - t0
  const early = (await Promise.all(many.map(async n => (await states(pat, n)).b))).filter(s => s === 'open').length
  p.check('8: finn writes in all 34 within a minute, and the desk shows them without waiting for hub B', wrote < 60000 && onDesk < wrote + 30000 && all(await have(desk)), { wrote_ms: wrote, desk_ms: onDesk })
  p.note('8: hub B then has this many of the 34 threads', early)
  await wait('the phone to show all 34', 600000, async () => all(await have(phone)) || null)
  const onPhone = Date.now() - t0
  await sleep(6000)
  for (const d of [desk, phone]) {
    const v = await have(d)
    p.check(`8: ${d.name} shows each of the 34 once, with one alert`, v.every(s => s.times === 1 && s.alerts === 1), { ms: d === desk ? onDesk : onPhone, missing: many.filter((_, i) => !v[i].times), twice: many.filter((_, i) => v[i].times > 1 || v[i].alerts > 1) })
  }

  const owed = rig.sql('SELECT hub, name, kind, open, tries, last_err FROM ot.hub_thread_owed')
  p.check('at the end Orgtree owes no hub anything', owed.length === 0, owed)
  return p.summary()
}
