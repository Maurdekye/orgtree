// Proof: what a person sends on one device also reaches their other devices, through no more
// hubs than that needs. Orgtree's and Hubchat's own code over real Mail hubs (docket
// sending-through-several-hubs-the-sender-s-own-de; docs/multi-hub-v1.md of the Mail hub,
// "The sender's own devices"). Synthetic accounts, all on loopback.
//   hubs     P (public) and S (star), T without multi-hub delivery (--old-hub). The org is on all
//   Ann      Hubchat, desk on P and S, steam and frame on S alone, later an old one on P alone
//   Bea      the same with T instead of S, without the old one
//   Kim      Hubchat, one device, on P alone
//   1  S is off as Ann's desk writes to the org: P takes it. S is back: steam and frame get it too
//   2  so the chat's last message came through P. The desk writes again: S alone has it, and all
//      three devices and rhea have it once
//   3  rhea answers: all three devices show it once
//   4  a file, and a message in a new thread: S alone, all three devices
//   5  2 and 3 for Bea: T names no devices
//   6  Ann's old device was on P alone and is closed: P gets a copy too. Then it's signed out: S alone
//   7  Ann writes to Kim: P alone, for S doesn't know Kim
//   8  P is the chat's priority hub: P alone, and the desk's delivery details say that a device of
//      hers misses it. Then automatic again: S alone, and they say nothing
// The desk reaches its hubs through a relay each, which tells when it asks for the device list
// (it chooses by that list). Hubchat 1.11 never asks: it fails 1, 2, 4's thread, 5, 6 while the old
// device is only closed, and 8. About 17 minutes with it.
// --only 5: that part alone (the parts lean on nothing but the connections).
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-own-devices.mjs
//   --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <HUB_TEST_PG folder>
//   --old-hub <orgtree-mailhub.exe 2.12, for the hub without it; needed when --hub is 2.13.0 or newer>

import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

import { Proof } from '../proof.mjs'
import { HubWorld, person } from '../realhubs.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
let world, P, S, T

export async function setup(flags) {
  for (const k of ['hub', 'device', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'mhown').start()
  P = await world.hub(flags.hub, 'p', { multihub: true })
  S = await world.hub(flags.hub, 's', { multihub: true })
  T = await world.hub(flags['old-hub'] ?? flags.hub, 't', { multihub: false })
  return { hub: flags.hub, reachHubs: [P.url, S.url, T.url],
    fixture: { org: { name: 'Galaxy' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-own-devices')
  try { return await proof(rig, p, flags) } finally {
    p.keep(rig, { agents: ['rhea'], grep: /net\.|hub|route|copy|copies/i })
    world.stop()
  }
}

async function proof(rig, p, flags) {
  const part = n => typeof flags.only !== 'string' || flags.only.split(',').includes(String(n))
  const q = s => String(s).replace(/'/g, "''")
  const wait = async (what, timeout, fn, every = 250) => { try { return await rig.waitFor(fn, { what, timeout, every }) } catch (e) { p.note(e.message); return null } }

  // ---- everyone connects
  await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: [P, S, T].map(h => ({ address: h.url, enabled: true })) })
  const seen = async h => ((await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []).some(x => x.address === h.url && x.connected)
  const orgOn = h => wait(`the org to be on hub ${h.name}`, 180000, () => seen(h).then(x => x || null), 1000)
  const orgs = [await orgOn(P), await orgOn(S), await orgOn(T)]
  const identity = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(rig.org)}' AND state = 'active'`)?.i
  const org = (typeof identity === 'string' ? JSON.parse(identity) : identity)?.slug

  const [ann, bea, kim] = ['ann', 'bea', 'kim'].map(person)
  const open = (who, name) => world.device(flags.device, who, name)
  const on = (d, h) => wait(`${d.who.id}'s ${d.name} to be on hub ${h.hub?.name ?? h.name}`, 120000, async () => (await d.connected()).includes(h.url) || null)
  const join = async (d, h) => { await d.ask('add_hub', { address: h.url }); return !!await on(d, h) }
  /** The desk's way to a hub, and how often it asked there for the device list. */
  const relay = async h => {
    const w = await world.way(h)
    w.lists = 0
    w.trap(text => { w.lists += (text.match(/GET \/api\/devices[ ?]/g) ?? []).length; return false })
    return w
  }
  const annP = await relay(P), annS = await relay(S), beaP = await relay(P), beaT = await relay(T)
  /** A person's desk with its ways, their other devices, and the hub those are on. */
  const people = {
    ann: { who: ann, desk: open(ann, 'desk'), ways: [annP, annS], others: [open(ann, 'steam'), open(ann, 'frame')], home: S },
    bea: { who: bea, desk: open(bea, 'desk'), ways: [beaP, beaT], others: [open(bea, 'steam'), open(bea, 'frame')], home: T },
  }
  const k = open(kim, 'kim')
  const joined = [await join(k, P)]
  for (const x of Object.values(people)) {
    for (const d of x.others) joined.push(await join(d, x.home))
    for (const w of x.ways) joined.push(await join(x.desk, w))
  }
  if (!p.check('the org and everyone\'s devices are on their hubs', orgs.every(Boolean) && joined.every(Boolean) && !!org, { orgs, joined })) return p.summary()

  // ---- helpers
  // The desk reads its device list as a hub connects, so `again` breaks its connections. It never
  // starts the desk again: for 5 minutes after a start Hubchat owes every hub a copy (section 3, rule 0).
  let reads = true
  const lists = async (x, ways, before) => {
    for (const [i, w] of ways.entries()) if (!await wait(`${x.who.id}'s desk to ask hub ${w.hub.name} for the device list`, reads ? 60000 : 1000, () => w.lists > before[i] || null)) reads = false
    await sleep(4000)
  }
  const again = async x => {
    const before = x.ways.map(w => w.lists)
    for (const w of x.ways) w.drop()
    await sleep(3000)
    for (const w of x.ways) await on(x.desk, w)
    await lists(x, x.ways, before)
  }
  /** `h` is off while `fn` runs; afterwards everybody is on it again. */
  const without = async (x, h, fn) => {
    const way = x.ways.find(w => w.hub === h)
    h.stop()
    await wait(`the desk to lose hub ${h.name}`, 60000, async () => !(await x.desk.connected()).includes(way.url) || null)
    await wait(`the org to lose hub ${h.name}`, 60000, async () => !await seen(h) || null)
    await fn()
    const before = [way.lists]
    await h.start()
    await on(x.desk, way); await orgOn(h)
    for (const d of x.others) await on(d, h)
    await lists(x, [way], before)
  }
  const hubs = body => [P, S, T].filter(h => world.sql(h, `SELECT 1 FROM mailhub.messages WHERE body = '${q(body)}' LIMIT 1`)).map(h => h.name).join('')
  const times = async (d, chat, body) => (await d.shown(chat, body)).times
  const ids = {}
  const send = (x, body, peer = org, files) => x.desk.ask('send', { id: ids[body] = crypto.randomUUID(), peer, body, ...(files ? { files } : {}) })
  /** Whether the desk says that one of the sender's own devices, or the recipient's, misses a message. */
  const misses = async (x, body) => { const d = (await x.desk.ask('message', { id: ids[body] }))?.delivery ?? {}; return { own_short: !!d.own_short, short: !!d.short, routes: d.routes?.length ?? 0 } }
  const wakes = body => rig.fakeLog('rhea').filter(l => l.kind === 'turn' && JSON.stringify(l.prompt ?? '').includes(body)).length
  /** On which hubs a message is and how often each device shows it, after a second copy had time to come. */
  const state = async (x, body, chat = org, late = 45000) => {
    const all = [x.desk, ...x.others]
    await wait(`"${body}" on all of ${x.who.id}'s devices`, late, async () => { for (const d of all) if (!await times(d, chat, body)) return null; return true })
    await sleep(12000)
    const out = { hubs: hubs(body) }
    for (const d of all) out[d.name] = await times(d, chat, body)
    return out
  }
  const everywhere = got => got.desk === 1 && got.steam === 1 && got.frame === 1
  /** What the desk writes goes through `want` alone and shows once on each device; rhea has it once. */
  const write = async (what, x, body, want, { files, chat = org, agent = true } = {}) => {
    // a busy PC can break the connections; a hub that is away is owed a copy
    for (const w of x.ways) await on(x.desk, w)
    await send(x, body, chat, files)
    const got = await state(x, body, chat)
    if (agent) { await wait(`rhea's turn with "${body}"`, 30000, () => wakes(body) || null); got.rhea = wakes(body) }
    return p.check(what, got.hubs === want && everywhere(got) && (!agent || got.rhea === 1), got)
  }
  const answer = async (what, x, body) => {
    const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${x.who.address}`, body })
    if (!r.ok) return p.check(what, false, r)
    return p.check(what, everywhere(await state(x, body)), await state(x, body, org, 1000))
  }
  /** The chat's last message came through P, because the other hub was off. */
  const lastThroughP = async (x, body) => {
    await without(x, x.home, async () => {
      await send(x, body)
      await wait(`"${body}" on hub p`, 60000, () => hubs(body) === 'p' || null)
      await wait(`rhea's turn with "${body}"`, 60000, () => wakes(body) || null)
      p.check(`${x.who.id}: while hub ${x.home.name} is off, hub P takes the message`, hubs(body) === 'p' && wakes(body) === 1, { hubs: hubs(body), rhea: wakes(body) })
    })
  }

  // the org and both people know each other, and the hubs have said whom they reach
  await wait('both people to see the org', 60000, async () => { for (const [h, w] of [[P, ann], [S, ann], [P, bea], [T, bea]]) if (!(await h.ok('GET', '/api/roster', w)).roster.some(r => r.slug === org)) return null; return true })
  for (const x of Object.values(people)) {
    await again(x)
    await send(x, `hello from ${x.who.id}`); await state(x, `hello from ${x.who.id}`, org, 20000)
    await rig.tool('rhea', 'orgtree_message', { to: `@net:${x.who.address}`, body: `hello ${x.who.id}` }); await state(x, `hello ${x.who.id}`, org, 20000)
  }
  p.note('how often each desk asked for its device list', Object.fromEntries([['ann P', annP], ['ann S', annS], ['bea P', beaP], ['bea T', beaT]].map(([n, w]) => [n, w.lists])))
  await sleep(30000)
  const A = people.ann

  // ---- 1, 2, 3
  if (part(1) || part(2) || part(3)) {
    const m1 = 'ONE: written while hub S is off'
    await lastThroughP(A, m1)
    const got = await state(A, m1, org, 120000)
    p.check('1: hub S is back: steam and frame get it too, each once, and rhea not again', everywhere(got) && wakes(m1) === 1, { ...got, rhea: wakes(m1) })
    await write('2: the chat\'s last message came through P: the next one goes through S alone, and is once on all three devices and with rhea', A, 'TWO: from the desk', 's')
    await answer('3: rhea\'s answer is once on all three devices', A, 'THREE: from rhea')
  }

  // ---- 4
  if (part(4)) {
    const file = path.join(world.dir, 'note.txt')
    fs.writeFileSync(file, 'synthetic '.repeat(400))
    await write('4: a message with a file goes through S alone, and is once on all three devices', A, 'FOUR: with a file', 's', { files: [file] })
    const files = {}
    for (const d of [A.desk, ...A.others]) files[d.name] = (await d.ask('chat', { peer: org })).messages.find(m => m.body === 'FOUR: with a file')?.attachments?.map(a => a.name) ?? null
    p.check('4: and each of them has the file', Object.values(files).every(f => f?.length === 1 && f[0] === 'note.txt'), files)
    await A.desk.ask('create_thread', { peer: org, thread: 'from-ann' })
    await sleep(15000)
    await write('4: a message in a new thread goes through S alone, and is once on all three devices', A, 'FOUR: in a new thread', 's', { chat: `${org}/from-ann`, agent: false })
  }

  // ---- 5
  if (part(5)) {
    const B = people.bea
    await lastThroughP(B, 'FIVE: written while hub T is off')
    await write('5: hub T names no devices: the next one still goes through T alone, and is once on all three devices and with rhea', B, 'FIVE: from the desk', 't')
    await answer('5: and rhea\'s answer is once on all three devices', B, 'FIVE: from rhea')
  }

  // ---- 6
  if (part(6)) {
    const old = open(ann, 'old')
    p.check('6: Ann\'s old device was on hub P', await join(old, P))
    await sleep(5000); old.stop(); await sleep(2000)
    await again(A)
    await write('6: the old device is closed but not signed out: P gets a copy too, and it\'s once on the other three devices', A, 'SIX: the old device is closed', 'ps')
    await P.ok('DELETE', '/api/devices/old', ann)
    await again(A)
    await write('6: it\'s signed out: S alone', A, 'SIX: the old device is signed out', 's')
  }

  // ---- 7
  if (part(7)) {
    const m7 = 'SEVEN: to Kim'
    await send(A, m7, kim.address)
    await wait('Kim to have it', 45000, async () => await times(k, ann.address, m7) || null)
    await sleep(12000)
    const got = { hubs: hubs(m7), kim: await times(k, ann.address, m7), desk: await times(A.desk, kim.address, m7) }
    p.check('7: Kim is on hub P alone: it goes through P, and she has it once', got.hubs === 'p' && got.kim === 1 && got.desk === 1, got)
  }

  // ---- 8
  if (part(8)) {
    await A.desk.ask('send_hub', { peer: org, hub: annP.url })
    const m8 = 'EIGHT: P is the priority hub'
    await send(A, m8)
    await wait(`rhea's turn with "${m8}"`, 45000, () => wakes(m8) || null)
    await sleep(12000)
    const got = { hubs: hubs(m8), desk: await times(A.desk, org, m8), rhea: wakes(m8) }
    p.check('8: P is the priority hub: it goes through P alone', got.hubs === 'p' && got.desk === 1 && got.rhea === 1, got)
    const told = await misses(A, m8)
    p.check('8: and the delivery details say that a device of hers misses it, and none of the org', told.own_short && !told.short, told)
    await A.desk.ask('send_hub', { peer: org, hub: null })
    await write('8: automatic again: S alone', A, 'EIGHT: automatic again', 's')
    const quiet = await misses(A, 'EIGHT: automatic again')
    p.check('8: and they say nothing now', !quiet.own_short && !quiet.short, quiet)
  }
  return p.summary()
}
