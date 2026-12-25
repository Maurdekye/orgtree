// Proof: one thread on several real Mail hubs, with Orgtree's and Hubchat's own
// code (docket threads-on-several-mail-hubs; @coordinator-opus mefd65075b581).
// Everything on loopback, synthetic accounts.
//   hubs     A and B, C without multi-hub delivery (--old-hub)
//   org      rhea holds the org mailbox, finn below her is bound to threads
//   Pat      desk on A and B, phone on B only
//   Rob      desk on A, phone on B: a message to him needs both hubs
//   Quinn    one device, on C.   Sam: one device, on A and C
//   1  a thread made in either app is on A and B, and one thread in both apps
//   2  with either hub stopped, thread messages arrive both ways, once
//   3  threads made, closed or reopened while a hub is stopped end up the same on it
//   4  a message written before a close and arriving after it leaves the thread closed
//   5  threads from when both sides had one hub stay there until somebody writes in
//      them (multihub-old-threads.mjs)
//   6  C: as today, and no copies on it
//   --lost  the apps keep a lost hub's devices: no wait after a hub is back, and
//      a hub removed from the organization is owed nothing
//   7  a thread bound to an agent wakes that agent alone, once; the reply is in it
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-threads.mjs
//   --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <HUB_TEST_PG folder>
//   --old-hub <orgtree-mailhub.exe 2.12, for the hub without it; needed when --hub is 2.13.0 or newer>

import crypto from 'node:crypto'

import { Proof } from '../proof.mjs'
import { HubWorld, person, sha256 } from '../realhubs.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
let world, A, B, C

export async function setup(flags) {
  for (const k of ['hub', 'device', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'mhthreads').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true })
  C = await world.hub(flags['old-hub'] ?? flags.hub, 'c', { multihub: false })
  return { hub: flags.hub, reachHubs: [A.url, B.url, C.url],
    fixture: { org: { name: 'Two hubs' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 8 }, { name: 'finn', tier: 'haiku', parent: 'rhea', grant: 0 }],
      scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-threads')
  try { return await proof(rig, p, flags) } finally {
    for (const h of world.hubs) p.file(`hub-${h.name}.json`, h.health)
    p.keep(rig, { agents: ['rhea', 'finn'], grep: /net\.|hub|route|copy|copies|thread/i })
    world.stop()
  }
}

async function proof(rig, p, flags) {
  /** Apps that forget a lost hub's devices need this long to know them again. */
  const RETURN = flags.lost ? 0 : 15000
  const q = s => String(s).replace(/'/g, "''")
  const wait = async (what, timeout, fn) => { try { return await rig.waitFor(fn, { what, timeout }) } catch (e) { p.note(e.message); return null } }
  const useHubs = async hubs => {
    // a hub that stays keeps its id, as in the app; without it the hub is another one to the engine
    const known = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: hubs.map(h => ({ ...(known.find(x => x.address === h.url)?.id ? { id: known.find(x => x.address === h.url).id } : {}), address: h.url, enabled: true })) })
    return engineOn(hubs)
  }
  const engineOn = async hubs => !!await wait(`the org to be connected to ${hubs.map(h => h.name)}`, 120000, async () => {
    const t = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    return hubs.every(h => t.some(x => x.address === h.url && x.connected)) || null
  })
  const join = async (d, h) => {
    await d.ask('add_hub', { address: h.url })
    return deviceOn(d, h)
  }
  const deviceOn = async (d, h) => !!await wait(`${d.name} to be connected to ${h.name}`, 120000, async () => (await d.connected()).includes(h.url) || null)

  // ---- 5, first half: one hub on both sides, as before this change
  if (!p.check('the engine connects to hub A alone', await useHubs([A]))) return p.summary()
  const identity = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(rig.org)}' AND state = 'active'`).i
  const org = { address: (typeof identity === 'string' ? JSON.parse(identity) : identity).slug }
  const [pat, rob, quinn, sam] = ['pat', 'rob', 'quinn', 'sam'].map(person)
  const dev = (who, name) => world.device(flags.device, who, name)
  const desk = dev(pat, 'desk'), phone = dev(pat, 'phone'), r1 = dev(rob, 'rob-desk'), r2 = dev(rob, 'rob-phone'), q1 = dev(quinn, 'quinn'), s1 = dev(sam, 'sam')
  if (!p.check('Pat\'s desk connects to hub A', await join(desk, A))) return p.summary()

  // ---- helpers
  const thread = async (action, who, name, more = {}, by = 'rhea') => rig.tool(by, 'orgtree_thread', { action, peer: `@net:${who.address}`, thread: name, ...more })
  const must = async (what, promise) => { const r = await promise; if (!r.ok) p.check(what, false, r); return r.ok }
  /** The hub's own copy, or null. */
  const onHub = async (h, who, name, other = org.address) => (await h.ok('GET', `/api/threads?with=${other}&state=all&limit=200`, who)).threads.find(t => t.thread === name) ?? null
  const states = async (who, name, other, hubs = [A, B]) => Object.fromEntries(await Promise.all(hubs.map(async h => [h.name, (await onHub(h, who, name, other))?.state ?? 'none'])))
  const bothAre = (what, who, name, state, other, timeout = 90000) => wait(`${name} to be ${state} on both hubs (${what})`, timeout, async () => Object.values(await states(who, name, other)).every(s => s === state) || null)
  const inEngine = (who, name) => rig.sql(`SELECT hub, open, thread_of FROM ot.hub_threads WHERE name = '${q(name)}' AND peer LIKE '%${who.address}'`)
  const inDevice = async (d, name, other = org.address) => (await d.ask('threads')).filter(t => t.contact === other && t.thread === name)
  /** Both apps' own view: one thread, on this many hubs, in this state. */
  const view = async (who, name, d) => {
    const e = inEngine(who, name), t = await inDevice(d, name)
    return { engine: { hubs: e.length, threads: new Set(e.map(x => x.thread_of)).size, open: e.map(x => x.open) }, device: { threads: t.length, hubs: t[0]?.hubs.length ?? 0, open: t[0]?.open } }
  }
  const one = (v, hubs, open) => v.engine.hubs === hubs && v.engine.threads === 1 && v.engine.open.every(o => o === open) && v.device.threads === 1 && v.device.hubs === hubs && v.device.open === open
  const same = async (what, who, name, d, open, timeout = 60000) => {
    await wait(`${name} to look the same everywhere`, timeout, async () => one(await view(who, name, d), 2, open) || null)
    const v = await view(who, name, d), h = await states(who, name)
    return p.check(what, one(v, 2, open) && Object.values(h).every(s => s === (open ? 'open' : 'closed')), { hubs: h, ...v })
  }
  const write = async (by, to, body, name, more = {}) => must(`${by} can send "${body}"`, rig.tool(by, 'orgtree_message', { to: `@net:${to.address}`, body, ...(name ? { thread: name } : {}), ...more }))
  const say = (d, body, name, to = org.address) => d.ask('send', { id: crypto.randomUUID(), peer: `${to}/${name}`, body })
  const shown = (d, body, name, other = org.address) => d.shown(`${other}/${name}`, body)
  const arrives = (d, body, name, other, timeout = 90000) => wait(`${d.name} to show "${body}"`, timeout, async () => (await shown(d, body, name, other)).times > 0 || null)
  const once = async (what, devices, body, name, other) => {
    for (const d of devices) await arrives(d, body, name, other)
    await sleep(6000)
    const seen = {}
    for (const d of devices) seen[d.name] = await shown(d, body, name, other)
    return p.check(what, Object.values(seen).every(s => s.times === 1 && s.alerts === 1), seen)
  }
  const wakes = (agent, body) => rig.fakeLog(agent).filter(l => l.kind === 'turn' && JSON.stringify(l.prompt ?? '').includes(body)).length
  const woken = async (what, body, name, agent = 'finn', other = 'rhea') => {
    await wait(`${agent}'s turn with "${body}"`, 90000, () => wakes(agent, body) || null)
    await sleep(8000)
    const got = { [agent]: wakes(agent, body), [other]: wakes(other, body), rows: rig.sql(`SELECT hub_thread FROM ot.org_inbox WHERE dir = 'in' AND body = '${q(body)}'`).map(r => r.hub_thread) }
    return p.check(what, got[agent] === 1 && got[other] === 0 && got.rows.length === 1 && got.rows[0] === name, got)
  }
  const legs = body => rig.sql(`SELECT l.hub, l.state, l.settled, l.last_err FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE i.body = '${q(body)}' ORDER BY l.rank`)

  await wait('the org and Pat to know each other', 60000, async () => (await A.ok('GET', '/api/roster', pat)).roster.some(r => r.slug === org.address) || null)
  await sleep(4000)
  await must('rhea makes a thread while there is one hub', thread('create', pat, 'old-org', { agent: 'finn' }))
  await desk.ask('create_thread', { peer: org.address, thread: 'old-pat' })
  await wait('the engine to hear of old-pat', 60000, () => inEngine(pat, 'old-pat').length || null)
  await must('finn is bound to old-pat', thread('grant', pat, 'old-pat', { agent: 'finn' }))

  // ---- everyone on their hubs
  const joined = [await useHubs([A, B, C]), await join(desk, B), await join(phone, B), await join(r1, A), await join(r2, B), await join(q1, C), await join(s1, A), await join(s1, C)]
  if (!p.check('the org, Pat, Rob, Quinn and Sam are on their hubs', joined.every(Boolean), joined)) return p.summary()
  await sleep(20000)

  // ---- 1
  await must('rhea makes a thread for finn', thread('create', pat, 'from-org', { agent: 'finn' }))
  await same('1: a thread made in Orgtree is on both hubs, and one thread in Orgtree and on Pat\'s desk', pat, 'from-org', desk, true)
  const made = await desk.ask('create_thread', { peer: org.address, thread: 'from-pat' })
  await same('1: a thread made in Hubchat is on both hubs, and one thread in both apps', pat, 'from-pat', desk, true)
  p.check('1: and it was new', made.existed === false, made)
  await must('finn is bound to from-pat', thread('grant', pat, 'from-pat', { agent: 'finn' }))
  const small = { from_org: await inDevice(phone, 'from-org'), from_pat: await inDevice(phone, 'from-pat') }
  p.check('1: Pat\'s phone, on B alone, has both', small.from_org.length === 1 && small.from_pat.length === 1, small)

  // ---- 7
  const m7 = 'SEVEN: Pat asks in the thread'
  await say(desk, m7, 'from-org')
  await woken('7: a message in the bound thread wakes finn once, and rhea not at all', m7, 'from-org')
  const asked = rig.one(`SELECT m.uid FROM ot.mail m WHERE m.body = '${q(m7)}' AND m.recipient_name = 'finn'`)?.uid
  const m7b = 'SEVEN: finn answers'
  await write('finn', pat, m7b, null, { reply_to: asked })
  await once('7: finn\'s reply, sent without naming the thread, is in the same thread, once on each device', [desk, phone], m7b, 'from-org')
  const outside = { desk: (await desk.shown(org.address, m7b)).times, phone: (await phone.shown(org.address, m7b)).times }
  p.check('7: and not in the main chat', outside.desk === 0 && outside.phone === 0, outside)
  const m7c = 'SEVEN: in the thread Hubchat made'
  await say(phone, m7c, 'from-pat')
  await woken('7: the same in the thread made in Hubchat, from Pat\'s phone', m7c, 'from-pat')

  // threads the later parts change; made early so both hubs have them
  await sleep(45000)
  for (const n of ['close-org', 'open-org', 'flip']) await must(`rhea makes ${n}`, thread('create', pat, n))
  for (const n of ['close-pat', 'open-pat']) await desk.ask('create_thread', { peer: org.address, thread: n })
  await must('rhea makes late-org', thread('create', rob, 'late-org', { agent: 'finn' }))
  await desk.ask('create_thread', { peer: rob.address, thread: 'late-pat' })
  for (const n of ['close-org', 'open-org', 'flip', 'close-pat', 'open-pat']) await bothAre('made', pat, n, 'open')
  await bothAre('made', rob, 'late-org', 'open'); await bothAre('made', rob, 'late-pat', 'open', pat.address)
  await must('rhea closes open-org', thread('close', pat, 'open-org'))
  await desk.ask('set_thread_open', { peer: org.address, thread: 'open-pat', open: false })
  await same('3: closed in Orgtree with both hubs up: closed on both and in both apps', pat, 'open-org', desk, false)
  await same('3: closed in Hubchat with both hubs up: closed on both and in both apps', pat, 'open-pat', desk, false)

  // ---- 2 and 3, each hub in turn
  let closed = { org: 'close-org', pat: 'close-pat' }, opened = { org: 'open-org', pat: 'open-pat' }
  for (const [down, up, devices] of [[B, A, [desk]], [A, B, [desk, phone]]]) {
    const D = `hub ${down.name.toUpperCase()} stopped`
    down.stop()
    await sleep(3000)
    const out = `TWO: finn to Pat, ${D}`, back = `TWO: Pat to finn, ${D}`, back2 = `TWO: Pat to finn in his own thread, ${D}`
    await write('finn', pat, out, 'from-org')
    await once(`2: ${D}: finn's message arrives in the thread, once`, devices, out, 'from-org')
    await say(desk, back, 'from-org')
    await woken(`2: ${D}: Pat's message in Orgtree's thread wakes finn once`, back, 'from-org')
    await say(desk, back2, 'from-pat')
    await woken(`2: ${D}: and in Hubchat's thread`, back2, 'from-pat')

    const fresh = { org: `new-org-${down.name}`, pat: `new-pat-${down.name}` }
    await must(`rhea makes ${fresh.org}`, thread('create', pat, fresh.org))
    p.check(`3: ${D}: Hubchat can make a thread`, await desk.ask('create_thread', { peer: org.address, thread: fresh.pat }).then(r => !r.existed, e => { p.note(String(e)); return false }))
    await must(`rhea closes ${closed.org}`, thread('close', pat, closed.org))
    await desk.ask('set_thread_open', { peer: org.address, thread: closed.pat, open: false })
    await must(`rhea reopens ${opened.org}`, thread('reopen', pat, opened.org))
    await desk.ask('set_thread_open', { peer: org.address, thread: opened.pat, open: true })
    await must('rhea closes flip', thread('close', pat, 'flip'))
    await wait('Pat\'s desk to see flip closed', 60000, async () => (await inDevice(desk, 'flip'))[0]?.open === false || null)
    await sleep(1500)
    await desk.ask('set_thread_open', { peer: org.address, thread: 'flip', open: true })
    await sleep(6000)
    p.note(`${D}: on the other hub`, Object.fromEntries(await Promise.all([fresh.org, fresh.pat, closed.org, closed.pat, opened.org, opened.pat, 'flip'].map(async n => [n, (await onHub(up, pat, n))?.state ?? 'none']))))

    await down.start()
    await engineOn([A, B]); await deviceOn(desk, down)
    if (down === B) { await deviceOn(phone, B); await deviceOn(r2, B) } else await deviceOn(r1, A)
    await sleep(RETURN)
    const N = `hub ${down.name.toUpperCase()} is back`
    await same(`3: ${N}: the thread Orgtree made meanwhile is there too`, pat, fresh.org, desk, true, 120000)
    await same(`3: ${N}: the thread Hubchat made meanwhile is there too`, pat, fresh.pat, desk, true, 120000)
    await same(`3: ${N}: closed in Orgtree meanwhile: closed there too`, pat, closed.org, desk, false, 120000)
    await same(`3: ${N}: closed in Hubchat meanwhile: closed there too`, pat, closed.pat, desk, false, 120000)
    await same(`3: ${N}: reopened in Orgtree meanwhile: open there too`, pat, opened.org, desk, true, 120000)
    await same(`3: ${N}: reopened in Hubchat meanwhile: open there too`, pat, opened.pat, desk, true, 120000)
    await same(`3: ${N}: closed in Orgtree, then reopened in Hubchat: open everywhere`, pat, 'flip', desk, true, 120000)
    await sleep(8000)
    const again = { out: await Promise.all(devices.map(d => shown(d, out, 'from-org'))), finn: [wakes('finn', back), wakes('finn', back2)] }
    p.check(`2: ${N}: nothing shows or wakes twice`, again.out.every(s => s.times === 1 && s.alerts === 1) && again.finn.every(n => n === 1), again)
    // the second round takes them the other way
    const was = closed; closed = opened; opened = was
    await sleep(20000)
  }

  // ---- 4: with the hub itself, where the order is certain
  const raw = async (h, body, age_ms) => {
    const id = crypto.randomUUID(), sent_at = new Date(Date.now() - age_ms).toISOString()
    const owner = async a => (await h.ok('GET', '/api/roster', pat)).roster.find(r => r.slug === a)?.picture_owner
    const [from_owner, to_owner] = [await owner(pat.address), await owner(org.address)]
    const content_digest = sha256(JSON.stringify(['mailhub/content/v1', from_owner, to_owner, 'thread:late-raw', id, null, sent_at, null, null, null, sha256(body), []]))
    await h.ok('POST', '/api/threads/send', pat, { id, to: org.address, sent_at, body, thread_id: 'late-raw', thread_ref: (await onHub(h, pat, 'late-raw')).id,
      copy: { v: 1, from_owner, to_owner, conversation: 'thread:late-raw', content_digest, generation: '1', intended_legs: 1, push_selectors: { to: [], from: [] }, age_ms } })
  }
  await must('rhea makes late-raw', thread('create', pat, 'late-raw', { agent: 'finn' }))
  await bothAre('made', pat, 'late-raw', 'open')
  await sleep(5000)
  await must('rhea closes late-raw', thread('close', pat, 'late-raw'))
  await bothAre('closed', pat, 'late-raw', 'closed')
  const m4 = 'FOUR: written before the close, given to the hub after it'
  await raw(B, m4, 60000)
  await woken('4: given to a hub after the close, the message still reaches finn once', m4, 'late-raw')
  await same('4: and the thread stays closed on both hubs and in both apps', pat, 'late-raw', desk, false)
  await raw(B, 'FOUR: written after the close', 0)
  p.check('4: control: one written after the close reopens it', !!await wait('late-raw to open', 60000, async () => ((await onHub(B, pat, 'late-raw')).state === 'open' && (await inDevice(desk, 'late-raw'))[0].open && inEngine(pat, 'late-raw').some(x => x.open)) || null), await view(pat, 'late-raw', desk))

  // ---- 4 with the apps: a copy waits for B while the thread is closed
  for (const [name, other, body, send, close] of [
    ['late-org', org.address, 'FOUR: from Orgtree, on its way as B stops', b => write('finn', rob, b, 'late-org'), () => must('rhea closes late-org', thread('close', rob, 'late-org'))],
    ['late-pat', pat.address, 'FOUR: from Hubchat, on its way as B stops', b => say(desk, b, 'late-pat', rob.address), () => desk.ask('set_thread_open', { peer: rob.address, thread: 'late-pat', open: false })],
  ]) {
    const release = await world.holdMail(B)
    await send(body)
    const first = await arrives(r1, body, name, other)
    B.stop(); release()
    p.check(`4: ${name}: Rob's desk has the message through hub A, his phone's hub stopped before it took it`, !!first && (await shown(r2, body, name, other)).times === 0, { legs: legs(body) })
    await sleep(2000)
    await close()
    await wait(`${name} to be closed on A`, 60000, async () => (await onHub(A, rob, name, other)).state === 'closed' || null)
    await B.start()
    await engineOn([A, B]); await deviceOn(desk, B); await deviceOn(r2, B); await deviceOn(phone, B)
    await sleep(RETURN)
    await once(`4: ${name}: the message arrives late, once on each device`, [r1, r2], body, name, other)
    await sleep(15000)
    const end = { hubs: await states(rob, name, other), rob_desk: (await inDevice(r1, name, other))[0]?.open, rob_phone: (await inDevice(r2, name, other))[0]?.open,
      sender: name === 'late-org' ? inEngine(rob, name).map(x => x.open) : (await inDevice(desk, name, rob.address)).map(t => t.open) }
    p.check(`4: ${name}: and the thread stays closed everywhere`, end.hubs.a === 'closed' && end.hubs.b === 'closed' && end.rob_desk === false && end.rob_phone === false && end.sender.every(o => o === false), end)
  }

  // ---- 5, second half
  const old = { old_org: await states(pat, 'old-org'), old_pat: await states(pat, 'old-pat') }
  p.check('5: the older threads are on hub A alone, after every hub was up and down', Object.values(old).every(s => s.a === 'open' && s.b === 'none'), old)
  const m5 = 'FIVE: finn in the older thread', m5b = 'FIVE: Pat in the older thread'
  await write('finn', pat, m5, 'old-org')
  await once('5: a message in it still arrives, once', [desk], m5, 'old-org')
  await say(desk, m5b, 'old-pat')
  await woken('5: and Pat\'s message in it wakes finn once', m5b, 'old-pat')
  await must('rhea closes old-org', thread('close', pat, 'old-org'))
  p.check('5: closing it works', !!await wait('old-org to close', 60000, async () => ((await onHub(A, pat, 'old-org')).state === 'closed' && (await inDevice(desk, 'old-org'))[0].open === false) || null))

  // ---- 6
  await must('rhea makes a thread with Quinn', thread('create', quinn, 'plain', { agent: 'finn' }))
  await wait('Quinn to see it', 60000, async () => (await inDevice(q1, 'plain')).length || null)
  const m6 = 'SIX: finn to Quinn', m6b = 'SIX: Quinn to finn'
  await write('finn', quinn, m6, 'plain')
  await once('6: on hub C, finn\'s message shows once', [q1], m6, 'plain')
  p.check('6: as ordinary mail, without copies', legs(m6).length === 0, legs(m6))
  await say(q1, m6b, 'plain')
  await woken('6: Quinn\'s message wakes finn once', m6b, 'plain')
  await must('rhea closes plain', thread('close', quinn, 'plain'))
  const shut = await wait('Quinn to see it closed', 60000, async () => (await inDevice(q1, 'plain'))[0].open === false || null)
  await q1.ask('set_thread_open', { peer: org.address, thread: 'plain', open: true })
  const reopened = await wait('the engine to see it open', 60000, () => inEngine(quinn, 'plain').every(x => x.open) || null)
  p.check('6: closing in Orgtree and reopening in Hubchat work', !!shut && !!reopened && inEngine(quinn, 'plain').length === 1, { shut, reopened, engine: inEngine(quinn, 'plain') })
  C.stop()
  await sleep(3000)
  await must('rhea makes a thread with Sam', thread('create', sam, 'half'))
  await s1.ask('create_thread', { peer: org.address, thread: 'half-too' })
  await C.start()
  await engineOn([A, B, C]); await deviceOn(s1, C)
  await sleep(40000)
  const half = { half: await states(sam, 'half', org.address, [A, C]), half_too: await states(sam, 'half-too', org.address, [A, C]) }
  p.check('6: a thread shared through A and C is on A alone: C gets no copy', Object.values(half).every(s => s.a === 'open' && s.c === 'none'), half)

  const owed = rig.sql('SELECT hub, name, kind, open, tries, last_err FROM ot.hub_thread_owed')
  p.check('at the end Orgtree owes no hub anything', owed.length === 0, owed)

  if (flags.lost) {
    await useHubs([A, C])
    await must('rhea closes from-org', thread('close', pat, 'from-org'))
    await must('rhea makes a thread after the removal', thread('create', pat, 'after-removal'))
    await write('finn', rob, 'after the removal', 'late-org')
    await sleep(15000)
    const left = rig.sql('SELECT hub, name, kind, open FROM ot.hub_thread_owed')
    const copies = rig.sql(`SELECT l.hub, l.state FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE i.body = 'after the removal'`)
    const at = { from_org: await states(pat, 'from-org'), after: await states(pat, 'after-removal') }
    p.check('hub B removed from the organization: closing a thread and making one work on A, and nothing is owed to B', left.length === 0 && copies.length <= 1 && at.from_org.a === 'closed' && at.after.a === 'open' && at.after.b === 'none', { left, copies, at })
  }
  return p.summary()
}
