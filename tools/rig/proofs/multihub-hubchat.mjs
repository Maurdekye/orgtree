// Proof: Orgtree's and Hubchat's own code over real Mail hubs with multi-hub
// delivery on (docket build-private-alpha-artifacts-for-voice-notes-an;
// @coordinator-opus mbd4f4ac76575). Everything on loopback, synthetic accounts.
//   hubs     A and B, C without it (--old-hub)
//   org      this run's engine on all three; rhea holds the org mailbox
//   Pat      two devices running Hubchat's real core: desk on A, phone on B
//   Quinn    two devices, both on C
//   1  rhea writes to Pat: a copy through each hub, each device shows it once
//   2  Pat writes to rhea: she wakes once. Through both hubs by the hubs' own
//      API, since Hubchat uses one hub for an agent (one hub reaches her); with
//      --sending also from Hubchat itself
//   3  hub B stops with a copy on its way to it and comes back. A phone that has
//      only B misses what is sent while B is down: a known limit, recorded, not
//      judged (@coordinator-opus mb04d8f1f1ada)
//   4  1 and 2 again in a named thread (made on both hubs through the API: both
//      apps make a thread on one hub)
//   5  the desk joins B, meets the second copy, reads; the phone's badge clears
//   6  C: one hub, no copies, read clears on the other device, as before
//   7  (--sending) Pat's desk, on A and B, writes to Rob, whose desk is on A and
//      phone on B: Hubchat sends through both, each device shows it once
//   8  (--priority) Pat's desk has hub B as rhea's priority hub; B stops: the
//      message still reaches her through A, once, also after B is back
//   9  (--lost) a device whose only hub is down, or just back, misses nothing:
//      one message while B is down and ten from the moment it answers again,
//      from rhea and (with --sending) from Hubchat; then 3's limit is gone
// Files and reactions are left out.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-hubchat.mjs
//   --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <HUB_TEST_PG folder>
//   --old-hub <orgtree-mailhub.exe 2.12, for the hub without it; needed when --hub is 2.13.0 or newer>

import crypto from 'node:crypto'

import { Proof } from '../proof.mjs'
import { HubWorld, person, sha256 } from '../realhubs.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
const COPIES = 'message_copies_v1'
let world, A, B, C

export async function setup(flags) {
  for (const k of ['hub', 'device', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'multihub').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true })
  C = await world.hub(flags['old-hub'] ?? flags.hub, 'c', { multihub: false })
  return { hub: flags.hub, reachHubs: [A.url, B.url, C.url],
    fixture: { org: { name: 'Two hubs' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-hubchat')
  try { return await proof(rig, p, flags) } finally {
    for (const h of world.hubs) p.file(`hub-${h.name}.json`, h.health)
    p.keep(rig, { agents: ['rhea'], grep: /net\.|hub|route|copy|copies/i })
    world.stop()
  }
}

async function proof(rig, p, flags) {
  const q = s => String(s).replace(/'/g, "''")
  const wait = async (what, timeout, fn) => { try { return await rig.waitFor(fn, { what, timeout }) } catch (e) { p.note(e.message); return null } }
  p.check('hubs A and B have multi-hub delivery on, hub C has it off', A.health.features.includes(COPIES) && B.health.features.includes(COPIES) && !C.health.features.includes(COPIES))

  // ---- everyone connects
  await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: [A, B, C].map(h => ({ address: h.url, enabled: true })) })
  const up = await wait('the org to connect to three hubs', 120000, async () => {
    const t = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    return [A, B, C].every(h => t.some(x => x.address === h.url && x.connected)) || null
  })
  if (!p.check('the engine connects to all three', !!up)) return p.summary()
  const identity = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(rig.org)}' AND state = 'active'`).i
  const org = { address: (typeof identity === 'string' ? JSON.parse(identity) : identity).slug }
  const pat = person('pat'), quinn = person('quinn')
  const desk = world.device(flags.device, pat, 'desk'), phone = world.device(flags.device, pat, 'phone')
  const q1 = world.device(flags.device, quinn, 'desk'), q2 = world.device(flags.device, quinn, 'phone')
  const join = async (d, h) => {
    await d.ask('add_hub', { address: h.url })
    return !!await wait(`${d.name} to connect to ${h.name}`, 60000, async () => (await d.connected()).includes(h.url) || null)
  }
  const joined = [await join(desk, A), await join(phone, B), await join(q1, C), await join(q2, C)]
  if (!p.check('Pat\'s desk connects to A and phone to B, Quinn\'s two devices to C', joined.every(Boolean), joined)) return p.summary()

  // ---- helpers
  const legs = body => rig.sql(`SELECT l.hub, l.state, l.settled, l.last_err FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE i.body = '${q(body)}' ORDER BY l.rank`)
  const row = body => rig.one(`SELECT id, state, hub, last_err FROM ot.org_inbox WHERE dir = 'out' AND body = '${q(body)}' ORDER BY id DESC LIMIT 1`)
  const write = async (to, body, thread) => {
    const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${to.address}`, body, ...(thread ? { thread } : {}) })
    if (!r.ok) p.check(`rhea can send "${body}"`, false, r)
    return r.ok
  }
  const arrives = (d, body, chat = org.address, timeout = 60000) => wait(`${d.name} to show "${body}"`, timeout, async () => (await d.shown(chat, body)).times > 0 || null)
  /** After everything had time to arrive a second time. */
  const once = async (what, devices, body, chat = org.address) => {
    for (const d of devices) await arrives(d, body, chat)
    await sleep(6000)
    const seen = {}
    for (const d of devices) seen[d.name] = await d.shown(chat, body)
    return p.check(what, Object.values(seen).every(s => s.times === 1 && s.alerts === 1), seen)
  }
  const wakes = body => rig.fakeLog('rhea').filter(l => l.kind === 'turn' && JSON.stringify(l.prompt ?? '').includes(body)).length
  const wokenOnce = async (what, body) => {
    await wait(`rhea's turn with "${body}"`, 60000, () => wakes(body) || null)
    await sleep(8000)
    const got = { turns: wakes(body), rows: rig.sql(`SELECT id FROM ot.org_inbox WHERE dir = 'in' AND body = '${q(body)}'`).length, mail: rig.sql(`SELECT id FROM ot.mail WHERE body = '${q(body)}'`).length }
    return p.check(what, got.turns === 1 && got.rows === 1, got)
  }
  const ownerOn = async (h, who, address) => (await h.ok('GET', '/api/roster', who)).roster.find(r => r.slug === address)?.picture_owner
  /** One message of a person through several hubs, as docs/multi-hub-v1.md section 4 has a sender do it. */
  const sendCopies = async (who, hubs, body, thread, refs) => {
    const id = crypto.randomUUID(), sent_at = new Date().toISOString()
    const [from_owner, to_owner] = [await ownerOn(hubs[0], who, who.address), await ownerOn(hubs[0], who, org.address)]
    const conversation = thread ? `thread:${thread}` : 'main'
    const content_digest = sha256(JSON.stringify(['mailhub/content/v1', from_owner, to_owner, conversation, id, null, sent_at, null, null, null, sha256(body), []]))
    const facts = []
    for (const h of hubs) {
      const r = await h.ok('POST', thread ? '/api/threads/send' : '/api/send', who, { id, to: org.address, sent_at, body, ...(thread ? { thread_id: thread, thread_ref: refs[h.name] } : {}),
        copy: { v: 1, from_owner, to_owner, conversation, content_digest, generation: '1', intended_legs: hubs.length, push_selectors: { to: [], from: [] } } })
      facts.push(r.route_facts.facts[0])
    }
    for (const h of hubs) await h.ok('POST', `/api/messages/${id}/routes`, who, { generation: '1', settled: true, facts })
    return id
  }
  /** Both hubs have told the engine who they reach once a message goes through both. */
  const planned = async (thread) => {
    for (let i = 1; i <= 8; i++) {
      const body = `getting ready ${thread ?? 'main'} ${i}`
      if (!await write(pat, body, thread)) return false
      await wait('it to leave', 30000, () => row(body)?.state !== 'queued' || null)
      if (legs(body).length === 2) return true
      await sleep(5000)
    }
    return false
  }

  /** `send` to a person with one device on A and one on B alone, around a stop of B. */
  const lostHub = async (who, send, devices, chat) => {
    B.stop()
    await sleep(8000)
    const bodies = [`NINE: ${who}, while B is down`]
    await send(bodies[0])
    await sleep(3000)
    await B.start()
    for (let i = 1; i <= 10; i++) { bodies.push(`NINE: ${who}, B just back ${i}`); await send(bodies[i]); await sleep(1000) }
    await wait('the last of them on both devices', 120000, async () => {
      for (const d of devices) for (const b of bodies) if ((await d.shown(chat, b)).times === 0) return null
      return true
    })
    await sleep(8000)
    const off = []
    for (const b of bodies) for (const d of devices) { const s = await d.shown(chat, b); if (s.times !== 1 || s.alerts !== 1) off.push([b, d.name, s.times, s.alerts]) }
    p.check(`9: from ${who}: one message while hub B is down and ten from the moment it is back: each on both devices, once, with one alert`, off.length === 0, { not_so: off })
  }

  // ---- 1
  if (!p.check('1: once both devices have announced themselves, the engine sends through both hubs', await planned())) return p.summary()
  const m1 = 'ONE: from the agent through both hubs'
  await write(pat, m1)
  await once('1: agent to person: the desk (hub A) and the phone (hub B) each show it once, with one alert', [desk, phone], m1)
  await wait('both hubs to hold the full list', 30000, () => { const l = legs(m1); return (l.length === 2 && l.every(x => x.settled)) || null })
  p.check('1: both hubs took it, and it is settled', legs(m1).length === 2 && legs(m1).every(l => l.state === 'accepted' && l.settled), legs(m1))

  // ---- 2 (through the hubs' API: Hubchat's sending comes later)
  const m2 = 'TWO: from the person through both hubs'
  await sendCopies(pat, [A, B], m2)
  await wokenOnce('2 (sent through the hub API): person to agent through both hubs: rhea wakes once and has it once', m2)
  await arrives(desk, m2); await arrives(phone, m2)
  const echo = { desk: await desk.shown(org.address, m2), phone: await phone.shown(org.address, m2) }
  p.check('2 (sent through the hub API): Pat\'s own message shows once on each device, without an alert', Object.values(echo).every(s => s.times === 1 && s.alerts === 0), echo)

  const fromHubchat = async (d, body, to = org.address) => { await d.ask('send', { id: crypto.randomUUID(), peer: to, body }) }
  if (flags.sending) {
    const m2b = 'TWO: from the person, sent by Hubchat'
    await fromHubchat(desk, m2b)
    await wokenOnce('2: sent by Hubchat itself: rhea wakes once and has it once', m2b)
    p.note('2, known limit: what the desk sent, on the phone, which shares no hub with it', { desk: (await desk.shown(org.address, m2b)).times, phone: (await phone.shown(org.address, m2b)).times })
  }

  // ---- 4 before 3: both hubs are up and the devices still apart
  const topic = 'two-hubs', refs = {}
  for (const h of [A, B]) refs[h.name] = (await h.ok('POST', '/api/threads', pat, { with: org.address, thread: topic, op: crypto.randomUUID() })).thread.id
  const chat = `${org.address}/${topic}`
  await wait('the thread on both devices', 60000, async () => ((await desk.ask('threads')).some(t => t.key === chat) && (await phone.ask('threads')).some(t => t.key === chat)) || null)
  const bind = () => rig.tool('rhea', 'orgtree_thread', { action: 'grant', peer: `@net:${pat.address}`, thread: topic, agent: 'rhea' })
  let bound = null
  await wait('the engine to know the thread and bind rhea', 60000, async () => { bound = await bind(); return bound.ok || null })
  p.check('4: rhea is bound to the thread', !!bound?.ok, bound)
  p.check('4: in the thread too, the engine sends through both hubs', await planned(topic))
  const m4 = 'FOUR: from the agent in the thread'
  await write(pat, m4, topic)
  await once('4: in a named thread, each device shows the agent\'s message once, with one alert', [desk, phone], m4, chat)
  const outside = { desk: await desk.shown(org.address, m4), phone: await phone.shown(org.address, m4) }
  p.check('4: and not in the main chat', Object.values(outside).every(s => s.times === 0), outside)
  const m4b = 'FOUR: the reply in the thread'
  await sendCopies(pat, [A, B], m4b, topic, refs)
  await wokenOnce('4 (reply sent through the hub API): the reply in the thread wakes rhea once', m4b)

  if (flags.sending) {
    const m4c = 'FOUR: the reply in the thread, sent by Hubchat'
    await fromHubchat(desk, m4c, chat)
    await wokenOnce('4: a reply in the thread sent by Hubchat itself wakes rhea once', m4c)
    p.check('4: and it is in the thread', rig.sql(`SELECT id FROM ot.org_inbox WHERE dir = 'in' AND body = '${q(m4c)}' AND hub_thread = '${topic}'`).length === 1)
  }

  // ---- 3, the devices apart
  // what a hub says of who can be reached lasts 90 s: no moment of it may fall back to one hub
  const sweep = Array.from({ length: 20 }, (_, i) => `SWEEP ${String(i + 1).padStart(2, '0')}`)
  for (const body of sweep) { await write(pat, body); await sleep(5000) }
  await sleep(6000)
  const swept = []
  for (const body of sweep) swept.push([body, legs(body).length, (await desk.shown(org.address, body)).times, (await phone.shown(org.address, body)).times])
  const off = swept.filter(([, l, d, f]) => l !== 2 || d !== 1 || f !== 1)
  p.check('3: 20 messages over 100 s, one every 5 s: each goes through both hubs and shows once on each device', off.length === 0, { sent: swept.length, not_so: off })
  const m3a = 'THREE: before the hub stops', m3b = 'THREE: on its way as the hub stops', m3x = 'THREE: while the hub is down', m3c = 'THREE: after it came back'
  await write(pat, m3a)
  await once('3: before the stop, each device shows it once', [desk, phone], m3a)
  const release = await world.holdMail(B)
  await write(pat, m3b)
  await arrives(desk, m3b)
  const onWay = legs(m3b)
  B.stop()
  release()
  p.check('3: hub B stops with its copy not yet taken; hub A has the other', onWay.length === 2 && onWay.filter(l => l.state === 'queued').length === 1 && (await desk.shown(org.address, m3b)).times === 1, onWay)
  await write(pat, m3x)
  p.check('3: while hub B is down the desk on hub A gets the next message', !!await arrives(desk, m3x), { legs: legs(m3x), row: row(m3x) })
  await B.start()
  await wait('the phone and the engine to be back on B', 120000, async () => ((await phone.connected()).includes(B.url)
    && ((await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []).some(x => x.address === B.url && x.connected)) || null)
  const late = await arrives(phone, m3b, org.address, 120000)
  p.check('3: hub B is back and takes the copy it was owed: the phone, which has only hub B, shows it', !!late, legs(m3b))
  await write(pat, m3c)
  await once('3: after the return, each device shows the next message once', [desk, phone], m3c)
  const all = {}
  for (const d of [desk, phone]) for (const b of [m1, m2, m3a, m3b, m3c]) all[`${d.name}: ${b.split(':')[0]} ${b.slice(-14)}`] = (await d.shown(org.address, b)).times
  p.check('3: nothing is lost or shown twice', Object.values(all).every(n => n === 1) && (await desk.shown(org.address, m3x)).times === 1, all)
  if (flags.lost) {
    await arrives(phone, m3x, org.address, 90000)
    await once('9: the message sent while B was down reaches the phone, which has only B, once', [desk, phone], m3x)
    await lostHub('rhea', body => write(pat, body), [desk, phone], org.address)
  } else p.note('3, known limit: the message sent while B was down, on the phone that has only B', { times: (await phone.shown(org.address, m3x)).times, legs: legs(m3x) })

  // ---- 5
  const before = { desk: (await desk.shown(org.address, m1)).unread, phone: (await phone.shown(org.address, m1)).unread }
  p.check('5: both devices have unread messages', before.desk > 0 && before.phone > 0, before)
  await desk.ask('read', { peer: org.address })
  await sleep(8000)
  p.note('5, known limit: read on the desk while the two devices share no hub', { phone_unread_before: before.phone, phone_unread: (await phone.shown(org.address, m1)).unread })
  await join(desk, B)
  await wait('the desk to meet the copies on B', 60000, async () => (await desk.shown(org.address, m1)).hubs.length === 2 || null)
  const met = await desk.shown(org.address, m1)
  p.check('5: the desk joins hub B and meets the second copy: still one message, one alert, now on two hubs', met.times === 1 && met.alerts === 1 && met.hubs.length === 2, met)
  const cleared = await wait('the phone\'s badge to clear', 60000, async () => (await phone.shown(org.address, m1)).unread === 0 || null)
  p.check('5: with a hub in common, what the desk read clears on the phone', !!cleared, { phone_unread: (await phone.shown(org.address, m1)).unread })
  const m5 = 'FIVE: read on the desk'
  await write(pat, m5)
  await once('5: a new message shows once on each', [desk, phone], m5)
  await desk.ask('read', { peer: org.address })
  p.check('5: read on the desk, cleared on the phone', !!await wait('the phone to clear', 30000, async () => (await phone.shown(org.address, m5)).unread === 0 || null), await phone.shown(org.address, m5))

  // ---- 7, while Pat's desk is on both hubs
  if (flags.sending) {
    const rob = person('rob')
    const r1 = world.device(flags.device, rob, 'rob-desk'), r2 = world.device(flags.device, rob, 'rob-phone')
    await join(r1, A); await join(r2, B)
    await sleep(10000)
    const m7 = 'SEVEN: Hubchat to Hubchat through both hubs'
    await fromHubchat(desk, m7, rob.address)
    await once('7: Hubchat to Hubchat, his devices on different hubs: each shows it once, with one alert', [r1, r2], m7, pat.address)
    const mine = await desk.shown(rob.address, m7)
    p.check('7: the sender shows it once', mine.times === 1, mine)
    const back = 'SEVEN: Rob answers from his phone'
    await fromHubchat(r2, back, pat.address)
    await once('7: his answer shows once on the desk and the phone of Pat', [desk, phone], back, rob.address)
    if (flags.lost) await lostHub('Hubchat', body => fromHubchat(desk, body, rob.address), [r1, r2], pat.address)
  }

  // ---- 3 again, both devices on both hubs
  await join(phone, A)
  if (flags.priority) await desk.ask('send_hub', { peer: org.address, hub: B.url })
  await sleep(8000)
  B.stop()
  const m3d = 'THREE: down again, devices on both hubs'
  await write(pat, m3d)
  await once('3: with both devices on both hubs, a stopped hub costs nothing', [desk, phone], m3d)
  const m8 = 'EIGHT: the priority hub is down'
  if (flags.priority) {
    await fromHubchat(desk, m8)
    await wokenOnce('8: the priority hub is stopped: the message reaches rhea through the other hub, once', m8)
  }
  await B.start()
  await sleep(15000)
  await once('3: and its return shows nothing twice', [desk, phone], m3d)
  if (flags.priority) {
    await wokenOnce('8: and it stays one message, one wake, after the priority hub is back', m8)
    const at = await desk.shown(org.address, m8)
    p.check('8: the sending device shows it once', at.times === 1, at)
    const m8b = 'EIGHT: the priority hub is up again'
    // an app tries a lost hub again after up to 32 s; while it is away the other hub takes the message
    await wait('the desk to be back on hub B', 60000, async () => (await desk.connected()).includes(B.url) || null)
    await sleep(5000)
    await fromHubchat(desk, m8b)
    await wokenOnce('8: with the priority hub up, the next message reaches rhea once', m8b)
    const used = (await desk.shown(org.address, m8b)).hubs
    p.check('8: and it goes through the priority hub alone, which reaches her', used.length === 1 && used[0].startsWith(B.url), used)
    await desk.ask('send_hub', { peer: org.address, hub: null })
  }

  // ---- 6
  const m6 = 'SIX: from the agent on a hub without it'
  await write(quinn, m6)
  await once('6: on hub C, both of Quinn\'s devices show it once', [q1, q2], m6)
  const onC = (await C.ok('GET', `/api/history?with=${org.address}`, quinn)).messages.find(m => m.body === m6)
  p.check('6: it went as ordinary mail: no copies kept, no receipts on it', legs(m6).length === 0 && !!onC && !('route_facts' in onC) && !('content_digest' in onC), { legs: legs(m6), onC: onC && Object.keys(onC) })
  const m6b = 'SIX: Quinn answers from Hubchat'
  await q1.ask('send', { id: crypto.randomUUID(), peer: org.address, body: m6b })
  await wokenOnce('6: Quinn\'s answer from Hubchat wakes rhea once', m6b)
  await q1.ask('read', { peer: org.address })
  p.check('6: read on one of Quinn\'s devices clears the other', !!await wait('Quinn\'s phone to clear', 30000, async () => (await q2.shown(org.address, m6)).unread === 0 || null))
  return p.summary()
}
