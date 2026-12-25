// Proof: what breaks, and what is away, never loses mail or holds up the rest. Orgtree's
// and Hubchat's own code over real Mail hubs (docket publish-orgtree-4-15-0-hubchat-1-10-0-
// and-mail-h; @coordinator-opus m243884130ecf). Synthetic accounts, all on loopback.
//   hubs     A, B and C with HUB_MULTIHUB=1. The org reaches B, and Kim too, through a
//            relay each (realhubs.mjs Way)
//   Pat      Hubchat, desk on A alone, phone on A and B, tablet on B alone
//   Rob      Hubchat, desk on A alone, phone on C alone: his mail never needs hub B
//   Kim      Hubchat, on all three; so are the org (rhea) and a second org (sam)
//   Zoe      A and B, writes and unsends through the hubs' API, as an app does
//   1  a message is unsent while the phone is off: it's gone once the phone opens
//   2  30 messages while the phone is off: all there soon after it opens
//   3  a device's request for its read grant fails once: copies that only its hub brings
//      show soon all the same (its 2nd, then another device's 3rd /healthz is cut)
//   4  240 copies wait for hub B, which is off: Rob's mail, also from the second org, goes
//      out at once; the same after Orgtree and Hubchat were restarted with B still off,
//      once when everything has been sent and once while messages are still queued. The
//      tablet, on hub B alone, gets all of them when B is back
//   5  hub B takes connections and never answers: Rob's mail goes out promptly
//   6  a copied message waits for a busy agent; B goes off, it's unsent on A: it's gone at
//      once. B is back and hears of the unsend 5 s later: she never gets it. Nor when B
//      never hears of it and still has its copy, also after Orgtree was restarted, and also
//      when Orgtree hears of the unsend before it gets any copy. Control: a message on B
//      that isn't unsent reaches her
//   7  a copied message is unsent, its sender leaves hub B, Orgtree restarts: no endless
//      polling. And a file whose sender leaves before it's downloaded still arrives
//   8  the hub goes away while the agent's claim of a message is on its way: she gets it
//   9  a sender is connected to hub B again, but its next request for the hub's state (the
//      read grant) hangs, or fails once: 30 messages sent meanwhile all reach the tablet
//  10  hub C restarts: the first messages after it reach Rob's phone, from both orgs too
//  11  only by name (--only 11, --rounds 12): messages from both orgs and Kim to several
//      contacts, with a file and in a thread too, wait while every hub is off; both apps are
//      stopped and started again, and by turns A and C come up with them (B is off), or C
//      alone and A 45 s later, or all three at once. Every device gets each message once
//  12  only by name, on an engine 4.14.4 (--only 12 --new <the newer engine>): with hub C
//      alone up, 4.14.4 ties texts to C, where their contacts aren't, and more texts wait;
//      then the newer Orgtree starts for the first time, A comes up 45 s later: every text
//      is on its desk once, in order. So are messages with files (Yen), the files whole, and
//      messages in a thread that is on C alone, whose contact (Xen) has moved to A and B: they
//      stay in the thread
//  13  only by name, on an engine 4.15.1 (--only 13 --new <the newer engine>): updated, messages
//      are unsent on A alone; then 4.15.1 again, with B back, and then the newer one again. What
//      was gone stays gone. One that Orgtree never had a copy of: only the newer one drops it
//  14  someone unsends in Hubchat while hub B and other devices are off (Pat's phone, Kim's
//      second device), or on that second device while the first is off: it's gone from every
//      device, also once they and hub B are back. So for rhea, while she is busy or Orgtree is
//      off. Read on hub B, which Kim couldn't ask, or by rhea: it stays, and Kim has it as read
// --only 1,4: those parts alone. Without it 1 to 10 and 14 run, about 40 minutes: give the run an hour,
// or split it, as in --only 6,1,2,3,5 and --only 7,8,9 and --only 10,14 and --only 4.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-breaks.mjs
//   --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <HUB_TEST_PG folder>

import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

import { Proof } from '../proof.mjs'
import { HubWorld, person, sha256 } from '../realhubs.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
let world, A, B, C, orgB, kimB

export async function setup(flags) {
  for (const k of ['hub', 'device', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'mhbreaks').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true })
  C = await world.hub(flags.hub, 'c', { multihub: true })
  orgB = await world.way(B); kimB = await world.way(B)
  return { hub: flags.hub, reachHubs: [A.url, orgB.url, C.url],
    fixture: { org: { name: 'Three hubs' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }], scenario: { default: { turns: [
      { name: 'busy', match: 'STAY-BUSY', steps: [{ sleep_ms: 45000 }, { text: 'Done.' }] }, { name: 'plain', steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-breaks')
  try { return await proof(rig, p, flags) } finally {
    p.keep(rig, { agents: ['rhea'], grep: /net\.|hub|route|copy|copies|claim/i })
    world.stop()
  }
}

async function proof(rig, p, flags) {
  const part = n => typeof flags.only !== 'string' || flags.only.split(',').includes(String(n))
  const q = s => String(s).replace(/'/g, "''")
  const wait = async (what, timeout, fn, every = 250) => { try { return await rig.waitFor(fn, { what, timeout, every }) } catch (e) { p.note(e.message); return null } }

  // ---- everyone connects
  const second = (await rig.api('POST', '/api/orgs', { name: 'Second org', dirs: [], net_autoconnect: false })).slug
  await rig.op({ op: 'hire', name: 'sam', parent: null, tier: 'haiku', grant: 0 }, { org: second })
  const seen = async (org, h) => ((await rig.api('GET', `/api/orgs/${org}`)).net?.hubs ?? []).some(x => x.address === h.url && x.connected)
  const orgOn = (org, hubs = [A, orgB, C]) => wait(`${org} to be on ${hubs.length} hubs`, 180000, async () => { for (const h of hubs) if (!await seen(org, h)) return null; return true }, 1000)
  const address = org => { const i = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(org)}' AND state = 'active'`)?.i; return (typeof i === 'string' ? JSON.parse(i) : i)?.slug }
  for (const o of [rig.org, second]) await rig.api('POST', `/api/orgs/${o}/settings`, { net_hubs: [A, orgB, C].map(h => ({ address: h.url, enabled: true })) })
  const orgs = [await orgOn(rig.org), await orgOn(second)]
  const org = address(rig.org), org2 = address(second)
  const [pat, rob, kim, zoe, yan] = ['pat', 'rob', 'kim', 'zoe', 'yan'].map(person)
  const open = (who, name) => world.device(flags.device, who, name)
  const on = (d, h) => wait(`${d.name} to be on ${h.url}`, 120000, async () => (await d.connected()).includes(h.url) || null)
  const join = async (d, h) => { await d.ask('add_hub', { address: h.url }); return !!await on(d, h) }
  const desk = open(pat, 'desk'), tablet = open(pat, 'tablet'), r1 = open(rob, 'rob-desk'), r2 = open(rob, 'rob-phone')
  let phone = open(pat, 'phone'), k = open(kim, 'kim')
  const z = open(zoe, 'zoe'), y = open(yan, 'yan')
  const joined = []
  for (const [d, h] of [[desk, A], [tablet, B], [phone, A], [phone, B], [r1, A], [r2, C], [k, A], [k, kimB], [k, C], [z, A], [z, B], [y, B]]) joined.push(await join(d, h))
  // their accounts exist now; from here on they use the hubs' API
  z.stop(); y.stop()
  if (!p.check('both orgs and everyone\'s devices are connected', orgs.every(Boolean) && joined.every(Boolean), { orgs, joined })) return p.summary()
  const everyone = async () => {
    for (const o of [rig.org, second]) await orgOn(o)
    for (const [d, h] of [[tablet, B], [phone, A], [phone, B], [k, A], [k, kimB], [k, C], [r2, C]]) await on(d, h)
    await sleep(15000)
  }

  // ---- helpers
  const post = async (from, agent, who, body) => { const r = await rig.tool(agent, 'orgtree_message', { to: `@net:${who.address}`, body }, { org: from }); if (!r.ok) p.check(`${agent} can send "${body}"`, false, r); return r.ok }
  const rhea = (who, body) => post(rig.org, 'rhea', who, body)
  const ids = {}
  const kims = async (who, body) => { ids[body] = crypto.randomUUID(); await k.ask('send', { id: ids[body], peer: who.address, body }); return true }
  const senders = [['Orgtree', org, rhea], ['Hubchat', kim.address, kims]]
  const everySender = [...senders, ['the second org', org2, (who, body) => post(second, 'sam', who, body)]]
  const has = async (d, chat, body) => (await d.shown(chat, body)).times
  /** The newest 200 texts of `who`'s chat with `chat` on hub `h`. */
  const texts = async (h, who, chat) => (await h.ok('GET', `/api/history?with=${chat}&limit=200`, who)).messages.map(m => m.body)
  const through = async (hubs, who, chat, body) => { const at = []; for (const h of hubs) if ((await texts(h, who, chat)).includes(body)) at.push(h.name); return at }
  let n = 0
  /** Every sender's mail to `who` goes through both `hubs`. */
  const ready = async (who, hubs, d, sends) => {
    for (const [name, from, send] of sends) {
      let ok = false
      for (let i = 0; i < 12 && !ok; i++) {
        const body = `ready ${++n}`
        await send(who, body)
        await wait(`"${body}"`, 30000, async () => await has(d, from, body) || null)
        await sleep(1500)
        ok = (await through(hubs, who, from, body)).length === 2
        if (!ok) await sleep(5000)
      }
      if (!p.check(`${name}: a message to ${who.id} goes through both of his hubs`, ok)) return false
    }
    return true
  }
  /** Rob is on hubs A and C: how long until both his devices show each message. */
  const prompt = async (what, limit) => {
    const all = []
    for (const [name, chat, send] of everySender) for (let i = 1; i <= 2; i++) { const body = `${what}: ${name} to Rob ${i}`; all.push({ name: `${name} ${i}`, chat, body, t: Date.now(), ms: null }); await send(rob, body) }
    const end = Date.now() + 45000
    while (Date.now() < end && all.some(m => m.ms === null)) {
      for (const m of all) if (m.ms === null && await has(r1, m.chat, m.body) && await has(r2, m.chat, m.body)) m.ms = Date.now() - m.t
      await sleep(100)
    }
    p.check(`${what}: mail that doesn't need hub B is on both of Rob's devices within ${limit / 1000} s, from each sender`, all.every(m => m.ms !== null && m.ms <= limit), { took_ms: Object.fromEntries(all.map(m => [m.name, m.ms])), missing: (await Promise.all(all.filter(m => m.ms === null).map(async m => `${m.name}: ${await has(r1, m.chat, m.body) ? 'phone (hub C)' : 'desk (hub A)'}`))) })
    return Math.max(...all.map(m => m.ms ?? 45000))
  }
  const ownerOn = async (h, who, slug) => (await h.ok('GET', '/api/roster', who)).roster.find(r => r.slug === slug)?.picture_owner
  /** One message to rhea's org through `hubs`, as docs/multi-hub-v1.md section 4 has a sender do it. */
  const copies = async (who, hubs, body, file) => {
    const id = crypto.randomUUID(), sent_at = new Date().toISOString()
    const [from_owner, to_owner] = [await ownerOn(hubs[0], who, who.address), await ownerOn(hubs[0], who, org)]
    const files = file ? [[file.name, file.bytes.length, sha256(file.bytes)]] : []
    const content_digest = sha256(JSON.stringify(['mailhub/content/v1', from_owner, to_owner, 'main', id, null, sent_at, null, null, null, sha256(body), files]))
    const facts = []
    for (const h of hubs) {
      const attachments = []
      if (file) {
        const r = await fetch(`${h.url}/api/attachments?name=${encodeURIComponent(file.name)}`, { method: 'POST', headers: { 'X-Org-Auth': `${who.address}:${who.secret}` }, body: file.bytes })
        attachments.push((await r.json()).id)
      }
      const r = await h.ok('POST', '/api/send', who, { id, from: who.address, to: org, sent_at, body, ...(file ? { attachments } : {}),
        copy: { v: 1, from_owner, to_owner, conversation: 'main', content_digest, generation: '1', intended_legs: hubs.length, push_selectors: { to: [], from: [] } } })
      facts.push(r.route_facts.facts[0])
    }
    if (hubs.length > 1) for (const h of hubs) await h.ok('POST', `/api/messages/${id}/routes`, who, { generation: '1', settled: true, facts })
    return id
  }
  const unsend = (h, who, id) => h.call('POST', `/api/messages/${id}/cancel`, who, {})
  const told = body => rig.fakeLog('rhea').filter(l => JSON.stringify(l).includes(body)).length
  const mail = body => rig.sql(`SELECT id, state, turn_id FROM ot.mail WHERE body = '${q(body)}'`)
  const turnsTried = () => Number(rig.one(`SELECT last_value AS n FROM ${rig.one(`SELECT pg_get_serial_sequence('ot.turns', 'id') AS s`).s}`).n)
  const busy = async () => {
    await rig.waitFor(() => rig.turns('rhea').every(t => t.ended_at) || null, { what: 'rhea to be idle', timeout: 90000, every: 2000 })
    const text = `STAY-BUSY ${++n}`
    await rig.userMail('rhea', text)
    return !!await wait('rhea to be busy', 60000, () => rig.fakeLog('rhea').some(l => l.kind === 'turn' && JSON.stringify(l).includes(text)) || null)
  }

  await everyone()
  if (part(1) || part(2) || part(3) || part(4) || part(5)) if (!await ready(pat, [A, B], desk, senders)) return p.summary()

  // ---- 1
  if (part(1)) {
    const was = 'ONE: seen on the phone, then unsent', kept = 'ONE: not unsent', away = 'ONE: sent and unsent while the phone is off'
    for (const b of [was, kept]) await kims(pat, b)
    await wait('the phone to show both', 60000, async () => (await has(phone, kim.address, was) && await has(phone, kim.address, kept)) || null)
    await sleep(3000)
    phone.stop()
    await sleep(3000)
    await kims(pat, away)
    await wait('the desk to show it', 60000, async () => await has(desk, kim.address, away) || null)
    await sleep(3000)
    const at = [await through([A, B], pat, kim.address, was), await through([A, B], pat, kim.address, away)], why = []
    for (const b of [was, away]) await k.ask('cancel', { id: ids[b] }).catch(e => why.push(e.message))
    await wait('the desk to drop both', 60000, async () => (!await has(desk, kim.address, was) && !await has(desk, kim.address, away)) || null)
    const still = [await has(desk, kim.address, was), await has(desk, kim.address, away), ...(await through([A, B], pat, kim.address, was)), ...(await through([A, B], pat, kim.address, away))]
    p.check('1: unsent while the phone is off: gone from the desk and from both hubs', at.every(x => x.length === 2) && !why.length && still.every(x => !x), { at, why, still })
    phone = open(pat, 'phone')
    await on(phone, A); await on(phone, B)
    await wait('the phone to drop it', 60000, async () => !await has(phone, kim.address, was) || null)
    const left = { seen: await has(phone, kim.address, was), away: await has(phone, kim.address, away), kept: await has(phone, kim.address, kept) }
    p.check('1: and gone from the phone once it is opened again; the other message stays', left.seen === 0 && left.away === 0 && left.kept === 1, left)
  }

  // ---- 2
  if (part(2)) for (const [name, from, send] of senders) {
    await sleep(15000)
    phone.stop()
    await sleep(3000)
    const all = Array.from({ length: 30 }, (_, i) => `TWO: ${name} ${String(i + 1).padStart(2, '0')}`)
    for (const b of all) await send(pat, b)
    const both = async () => { const [a, b] = [await texts(A, pat, from), await texts(B, pat, from)]; return all.filter(x => a.includes(x) && b.includes(x)).length }
    await wait('all of them on both hubs', 120000, async () => await both() === 30 || null, 1000)
    const sent = await both(), t = Date.now()
    const count = async () => { const got = (await phone.ask('chat', { peer: from })).messages.map(m => m.body).filter(b => all.includes(b)); return [got.length, new Set(got).size] }
    phone = open(pat, 'phone')
    await on(phone, A)
    const connected = Date.now() - t
    await wait('all 30 on the phone', 180000, async () => (await count())[1] === 30 || null)
    const took = Date.now() - t - connected
    await sleep(5000)
    const [times, different] = await count()
    p.check(`2: 30 messages from ${name} while the phone is off: all there, once, within 10 s of its connection`, sent === 30 && times === 30 && different === 30 && took <= 10000, { through_both: sent, shown: times, to_connect_ms: connected, then_ms: took })
  }

  // ---- 3
  if (part(3)) for (const nth of [2, 3]) {
    const way = await world.way(B)
    let asked = 0
    const trap = way.trap(text => { for (const _ of text.match(/GET \/healthz/g) ?? []) if (++asked === nth) { setTimeout(() => trap.cut(), 50); return true } return false })
    const d = open(pat, `extra-${nth}`)
    p.check(`3: a device on hub B alone connects although request ${nth} for the hub's state is cut`, await join(d, way), { asked })
    for (const [name, from, send] of senders) {
      const body = `THREE: ${name}, request ${nth} cut`
      await send(pat, body)
      const t = Date.now()
      await wait(`"${body}" on the tablet`, 30000, async () => await has(tablet, from, body) || null)
      const tablets = Date.now() - t
      const there = await wait(`"${body}" on ${d.name}`, 90000, async () => await has(d, from, body) || null)
      p.check(`3: ${name}'s next message shows on it within 60 s`, !!there && Date.now() - t < 60000, { cut: trap.held.length, on_the_tablet_ms: tablets, on_it_ms: there ? Date.now() - t : null })
    }
    d.stop()
  }

  // ---- 6
  if (part(6)) {
    await everyone()
    const body = 'SIX: unsent while hub B is off'
    p.check('6: rhea is busy', await busy())
    const id = await copies(zoe, [A, B], body)
    await wait('the message to wait for rhea', 30000, () => mail(body).some(m => m.state === 'pending') || null)
    await sleep(5000)
    B.stop()
    await wait('the org to lose hub B', 60000, async () => !await seen(rig.org, orgB) || null)
    const waiting = mail(body), told0 = told(body), log0 = rig.engineLog().length
    const r = await unsend(A, zoe, id)
    const atOnce = await wait('the mail to be withdrawn', 10000, () => !mail(body).length || null, 250)
    const before = turnsTried()
    p.check('6: it waited unread, hub B is off, and hub A took the unsend: the mail is gone at once', r.status === 200 && r.json?.cancelled === true && waiting.length === 1 && told0 === 0 && !!atOnce, { answer: r, waiting, left: mail(body) })
    await wait('rhea to be free', 90000, () => rig.turns('rhea').every(t => t.ended_at) || null, 1000)
    const free = turnsTried()
    await sleep(30000)
    const after = turnsTried()
    p.check('6: in the next 30 s there is at most one try to start her, and she isn\'t told the text', after - free <= 1 && told(body) === 0, { tries: after - free, since_the_unsend: after - before, told: told(body), engine_log_bytes: rig.engineLog().length - log0 })
    await B.start()
    await orgOn(rig.org)
    // as an app does that has to connect first
    await sleep(5000)
    const r2nd = await unsend(B, zoe, id)
    const gone = await wait('the mail to be withdrawn', 60000, () => mail(body).every(m => m.state !== 'pending') || null, 1000)
    await sleep(75000)
    p.check('6: hub B is back and hears of the unsend 5 s later: the mail is gone, and she never got it', !!gone && told(body) === 0, { hub_b: r2nd, mail: mail(body), told: told(body) })

    const half = 'SIX: unsent on hub A alone', early = 'SIX: unsent on hub A before Orgtree got a copy', wanted = 'SIX: not unsent'
    await everyone()
    await busy()
    const other = await copies(zoe, [A, B], half)
    await wait('the message to wait for rhea', 30000, () => mail(half).some(m => m.state === 'pending') || null)
    await sleep(5000)
    B.stop()
    await wait('the org to lose hub B', 60000, async () => !await seen(rig.org, orgB) || null)
    const taken = [await unsend(A, zoe, other)]
    await wait('the mail to be withdrawn', 10000, () => !mail(half).length || null, 250)
    await wait('rhea to be free', 90000, () => rig.turns('rhea').every(t => t.ended_at) || null, 1000)
    // Orgtree is off while both hubs get this one; then it hears of the unsend from A, and B comes later
    await rig.crash()
    await B.start()
    const never = await copies(zoe, [A, B], early)
    await copies(zoe, [B], wanted)
    taken.push(await unsend(A, zoe, never))
    B.stop()
    await rig.restart()
    await wait('the org to be on hub A', 180000, () => seen(rig.org, A), 1000)
    await sleep(10000)
    await B.start()
    await orgOn(rig.org)
    const got = await wait('rhea to get the control', 150000, () => told(wanted) || null, 500)
    await sleep(75000)
    // POSITIVE CONTROL: hub B, which nobody told, would still have given them
    const still = [await unsend(B, zoe, other), await unsend(B, zoe, never)]
    p.check('6: hub B never hears of the unsend and still had its copy: she never gets either message, nor after a restart', taken.every(x => x.status === 200) && still.every(x => x.json?.cancelled === true && !x.json?.already_cancelled) && told(half) === 0 && told(early) === 0 && !mail(half).length && !mail(early).length, { taken, hub_b: still, told: [told(half), told(early)], mail: [mail(half), mail(early)] })
    p.check('6: control: a message on hub B alone that was not unsent reached her, once', !!got && mail(wanted).length === 1, { told: told(wanted), mail: mail(wanted) })
  }

  // ---- 14
  if (part(14)) {
    const to = who => who === 'rhea' ? { id: 'rhea', address: org } : who
    const cancel = (d, body) => d.ask('cancel', { id: ids[body] }).then(() => 'unsent', e => e.message)
    const row = async body => { const m = await k.ask('message', { id: ids[body] }); return m && { state: m.state, read_at: m.read_at ?? null } }
    const onBoth = async (who, body) => !!await wait(`"${body}" to be on both hubs`, 60000, async () => (await through([A, B], kim, to(who).address, body)).length === 2 || null)
    const withoutB = async () => { B.stop(); await wait('everybody to lose hub B', 60000, async () => !await seen(rig.org, orgB) && !(await k.connected()).includes(kimB.url) || null) }
    const count = async (names, body) => { const out = {}; for (const [name, d, chat] of names) out[name] = await has(d, chat, body); return out }
    const all = (m, n) => Object.values(m).every(x => x === n)
    let k2 = open(kim, 'kim-2')
    p.check('14: Kim has a second device, on hubs A and B', await join(k2, A) && await join(k2, B))
    await everyone()
    if (!await ready(pat, [A, B], desk, [senders[1]])) return p.summary()

    // from Kim's first device, while his second one, Pat's phone and hub B are off
    const gone = 'FOURTEEN: unsent while devices are off', kept = 'FOURTEEN: not unsent'
    for (const b of [gone, kept]) await kims(pat, b)
    const everywhere = () => [['desk', desk, kim.address], ['tablet', tablet, kim.address], ['phone', phone, kim.address], ['kim', k, pat.address], ['kim-2', k2, pat.address]]
    const had = await wait('every device to show both', 60000, async () => all(await count(everywhere(), gone), 1) && all(await count(everywhere(), kept), 1) || null)
    const at = [await onBoth(pat, gone), await onBoth(pat, kept)]
    await sleep(3000)
    phone.stop(); k2.stop()
    await withoutB()
    const said = await cancel(k, gone)
    await wait('the desk to drop it', 15000, async () => !await has(desk, kim.address, gone) || null)
    const now = await count([['desk', desk, kim.address], ['kim', k, pat.address]], gone)
    p.check('14: Pat\'s phone, Kim\'s second device and hub B are off: Kim can unsend, and it is gone from the devices that are on hub A', !!had && at.every(Boolean) && said === 'unsent' && all(now, 0), { had, at, said, now })
    phone = open(pat, 'phone'); k2 = open(kim, 'kim-2')
    await on(phone, A); await on(k2, A)
    await wait('both to drop it', 30000, async () => !await has(phone, kim.address, gone) && !await has(k2, pat.address, gone) || null)
    const opened = await count([['phone', phone, kim.address], ['kim-2', k2, pat.address]], gone)
    p.check('14: they are opened while hub B is still off: it is gone from both', all(opened, 0), opened)
    await B.start()
    await on(k, kimB); await on(tablet, B); await on(phone, B); await on(k2, B)
    await wait('the tablet to drop it', 60000, async () => !await has(tablet, kim.address, gone) || null)
    await sleep(30000)
    const end = await count(everywhere(), gone), stay = await count(everywhere(), kept), left = await through([A, B], pat, kim.address, gone)
    p.check('14: hub B is back: it is gone from every device and both hubs, and the other message is still on each device once', all(end, 0) && all(stay, 1) && !left.length, { unsent: end, kept: stay, on_hubs: left })

    // from Kim's second device, while the first, which sent it, and hub B are off
    const other = 'FOURTEEN: unsent on the sender\'s other device'
    await everyone()
    await kims(pat, other)
    await wait('every device to show it', 60000, async () => all(await count(everywhere(), other), 1) || null)
    await onBoth(pat, other)
    await sleep(3000)
    await withoutB()
    k.stop()
    const said2 = await cancel(k2, other)
    await sleep(3000)
    k = open(kim, 'kim')
    await on(k, A)
    await B.start()
    await on(k, kimB); await on(tablet, B); await on(k2, B); await on(phone, B)
    await wait('the tablet to drop it', 60000, async () => !await has(tablet, kim.address, other) || null)
    await sleep(30000)
    const end2 = await count(everywhere(), other)
    p.check('14: unsent on Kim\'s second device while the first and hub B are off: gone from every device, also after both are back', said2 === 'unsent' && all(end2, 0), { said: said2, end: end2 })

    // Kim hears nothing from hub B, where Pat's tablet reads it. His phone is off
    const readB = 'FOURTEEN: read on hub B, which Kim can\'t ask'
    await everyone()
    await kims(pat, readB)
    await wait('every device to show it', 60000, async () => all(await count(everywhere(), readB), 1) || null)
    await onBoth(pat, readB)
    await sleep(3000)
    phone.stop(); k2.stop()
    kimB.hang()
    await tablet.ask('read', { peer: kim.address })
    await sleep(3000)
    const said3 = await cancel(k, readB)
    await sleep(5000)
    kimB.go()
    await on(k, kimB)
    await wait('Kim to have it as read', 60000, async () => (await row(readB))?.state === 'read' || null)
    phone = open(pat, 'phone'); k2 = open(kim, 'kim-2')
    await on(phone, A); await on(phone, B); await on(k2, A); await on(k2, B)
    await sleep(30000)
    const mine = await row(readB), readers = await count([['tablet', tablet, kim.address], ['phone', phone, kim.address]], readB)
    p.check('14: read on hub B before Kim unsent it on hub A alone: it is back for Kim as read, and Pat\'s tablet, which read it, still has it', mine?.state === 'read' && readers.tablet === 1, { said: said3, kim: mine, readers, desk: await has(desk, kim.address, readB), kim_2: await has(k2, pat.address, readB) })
    p.note(`14: the same message on Pat's phone, which was off: ${readers.phone}`)

    // to rhea, an agent of the org
    const waits = 'FOURTEEN: to rhea, unsent while she is busy', off = 'FOURTEEN: to rhea, unsent while Orgtree is off', wanted = 'FOURTEEN: to rhea, not unsent', was = 'FOURTEEN: to rhea, already read'
    const rheas = b => kims(to('rhea'), b)
    const idle = () => wait('rhea to be free', 90000, () => rig.turns('rhea').every(t => t.ended_at) || null, 1000)
    // the org leaves hub C, so that its mail goes through A and B
    const orgHubs = hubs => rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: hubs.map(h => ({ address: h.url, enabled: true })) })
    await everyone()
    await orgHubs([A, orgB])
    await wait('the org to leave hub C', 60000, async () => !await seen(rig.org, C) || null)
    const settled = async () => { await orgOn(rig.org, [A, orgB]); await on(k, kimB); await sleep(15000) }
    // one hub reaches rhea, so Kim has a device on A alone and one on B alone: only both hubs reach them all
    const onA = open(kim, 'kim-a'), onlyB = open(kim, 'kim-b')
    p.check('14: Kim has a device on hub A alone and one on hub B alone', await join(onA, A) && await join(onlyB, B))
    // the app reads which devices are on a hub as it connects
    k.stop(); k = open(kim, 'kim')
    await on(k, A)
    await settled()
    let twice = false
    for (let i = 0; i < 24 && !twice; i++) { const b = `ready ${++n}`; await kims(to('rhea'), b); await sleep(5000); twice = (await through([A, B], kim, org, b)).length === 2 }
    if (!p.check('14: messages from Kim to rhea go through both hubs', twice, { hub_a: await texts(A, kim, org), hub_b: await texts(B, kim, org), hub_c: await texts(C, kim, org) })) return p.summary()
    p.check('14: rhea is busy', await busy())
    await rheas(waits)
    await wait('the message to wait for rhea', 30000, () => mail(waits).some(m => m.state === 'pending') || null)
    await onBoth('rhea', waits)
    await sleep(3000)
    await withoutB()
    const waited = mail(waits).length, said4 = await cancel(k, waits)
    const atOnce = await wait('the mail to be withdrawn', 10000, () => !mail(waits).length || null)
    p.check('14: unsent in Hubchat while rhea is busy and hub B is off: the mail is gone at once', waited === 1 && said4 === 'unsent' && !!atOnce, { waited, said: said4, mail: mail(waits) })
    await idle()
    await rig.crash()
    await B.start()
    await on(k, kimB)
    await sleep(15000)
    for (const b of [off, wanted]) await rheas(b)
    const both = await onBoth('rhea', off)
    B.stop()
    await wait('Kim to lose hub B', 60000, async () => !(await k.connected()).includes(kimB.url) || null)
    const said5 = await cancel(k, off)
    await rig.restart()
    await wait('the org to be on hub A', 180000, () => seen(rig.org, A), 1000)
    await sleep(10000)
    await B.start()
    await orgOn(rig.org, [A, orgB]); await on(k, kimB)
    const got = await wait('rhea to get the control', 150000, () => told(wanted) || null, 500)
    await sleep(60000)
    p.check('14: unsent in Hubchat while Orgtree and hub B are off: rhea never gets it, nor the one from before', both && said5 === 'unsent' && [waits, off].every(b => told(b) === 0 && !mail(b).length), { both, said: said5, told: [told(waits), told(off)], mail: [mail(waits), mail(off)] })
    p.check('14: control: the message that was not unsent reached her, once', !!got && mail(wanted).length === 1, { told: told(wanted), mail: mail(wanted) })

    // she has read it
    await settled()
    await idle()
    await rheas(was)
    await wait('rhea to get it', 90000, () => told(was) || null, 500)
    await idle()
    await withoutB()
    const said6 = await cancel(k, was)
    await B.start()
    await orgOn(rig.org, [A, orgB]); await on(k, kimB)
    await sleep(30000)
    const last = await row(was)
    p.check('14: rhea has read it, and hub B is off: Kim is told "Already read", and it stays for both', /already read/i.test(said6) && last?.state === 'read' && mail(was).length === 1, { said: said6, kim: last, mail: mail(was) })
    k2.stop(); onA.stop(); onlyB.stop()
    await orgHubs([A, orgB, C])
    await orgOn(rig.org)
  }

  // ---- 7
  if (part(7)) {
    await everyone()
    const body = 'SEVEN: unsent, and then its sender leaves'
    p.check('7: rhea is busy', await busy())
    const id = await copies(zoe, [A, B], body)
    await wait('the message to wait for rhea', 30000, () => mail(body).some(m => m.state === 'pending') || null)
    await sleep(3000)
    const r = [await unsend(A, zoe, id), await unsend(B, zoe, id)]
    const gone = await wait('the mail to be withdrawn', 30000, () => mail(body).every(m => m.state !== 'pending') || null, 1000)
    p.check('7: unsent on both hubs before she read it', r.every(x => x.status === 200) && !!gone && told(body) === 0, { r, mail: mail(body) })
    await sleep(20000)
    const perMinute = async () => { const at = orgB.asked; await sleep(60000); return orgB.asked - at }
    const before = await perMinute()
    const left = await B.call('POST', '/api/unregister', zoe, { slug: zoe.address })
    await rig.restart()
    await orgOn(rig.org); await orgOn(second)
    await sleep(20000)
    const after = await perMinute()
    p.check('7: the sender left hub B and Orgtree was restarted: it asks hub B no more often than before', left.status === 200 && after <= before * 2 + 20, { left: left.status, requests_a_minute_before: before, after })

    const file = { name: 'seven.bin', bytes: crypto.randomBytes(300000) }, text = 'SEVEN: with a file, its sender leaves before the download'
    const trap = orgB.trap(t => /GET \/api\/attachments\//.test(t))
    await copies(yan, [B], text, file)
    await wait('the download to be on its way', 60000, () => trap.held.length || null)
    const off = await B.call('POST', '/api/unregister', yan, { slug: yan.address })
    const held = trap.held.length
    trap.cut()
    const got = await wait('rhea to get it', 120000, () => told(text) || null, 1000)
    p.check('7: a file whose sender leaves before it was downloaded: the message still reaches rhea', held > 0 && off.status === 200 && !!got, { held, off: off.status, mail: mail(text), incoming: rig.sql(`SELECT state, error FROM ot.net_incoming WHERE envelope->>'body' = '${q(text)}'`) })
  }

  // ---- 8
  if (part(8)) for (const how of ['the connection breaks', 'the hub restarts']) {
    await everyone()
    await wait('rhea to be idle', 90000, () => rig.turns('rhea').every(t => t.ended_at) || null, 2000)
    const kay = person(how.includes('restarts') ? 'kay' : 'joy'), kd = open(kay, kay.id)
    await join(kd, A); await join(kd, B)
    kd.stop()
    const body = `EIGHT: ${how} during the claim`, turns = rig.turns('rhea').length
    const trap = orgB.trap(t => /POST \/api\/receipts/.test(t) && /"claim": ?true/.test(t) || /^\{"claim": ?true/.test(t))
    await copies(kay, [A, B], body)
    const hit = await wait('the claim to be on its way to hub B', 30000, () => trap.held.length || null, 20)
    // everything but the claim breaks first, so the engine sees its connection end before the claim does
    if (how.includes('restarts')) B.stop()
    const claims = new Set(trap.held.map(([pair]) => pair))
    for (const pair of [...orgB.pairs]) if (!claims.has(pair)) { pair.c.destroy(); pair.h?.destroy() }
    await sleep(1000)
    trap.cut()
    if (how.includes('restarts')) await B.start()
    const got = await wait('rhea to get it', 60000, () => told(body) || null, 1000)
    await sleep(5000)
    const failures = rig.turns('rhea').slice(turns).filter(t => t.error)
    p.check(`8: ${how} while her claim is on its way: rhea gets the message, once, and nobody is told her program failed`, !!hit && !!got && rig.fakeLog('rhea').filter(l => l.kind === 'turn' && JSON.stringify(l.prompt ?? '').includes(body)).length === 1 && !failures.length, { claim_held: hit, told: told(body), mail: mail(body), failures })
  }

  // ---- 9
  if (part(9)) for (const [name, from, send] of senders) for (const how of ['hangs', 'fails once']) {
    await everyone()
    if (!await ready(pat, [A, B], desk, [[name, from, send]])) continue
    const way = name === 'Orgtree' ? orgB : kimB
    let asked = 0
    const trap = way.trap(text => {
      const n = (text.match(/GET \/healthz/g) ?? []).length
      if (!n) return false
      asked += n
      if (how === 'hangs') return asked >= 2
      if (asked !== 2) return false
      setTimeout(() => trap.cut(), 50)
      return true
    })
    const back = async () => name === 'Orgtree' ? await seen(rig.org, orgB) : (await k.connected()).includes(kimB.url)
    // a restart: every app then asks the hub anew who it is
    B.stop()
    await wait(`${name} to lose hub B`, 60000, async () => !await back() || null)
    asked = 0
    await B.start()
    // back, by its own word or because it asks for the grant
    await wait(`${name} to be back on hub B`, 120000, async () => trap.held.length > 0 || await back() || null, 50)
    const all = Array.from({ length: 30 }, (_, i) => `NINE: ${name}, the request ${how} ${i + 1}`), was = { asked, held: trap.held.length }
    for (const b of all) await send(pat, b)
    await sleep(20000)
    trap.cut()
    const count = async d => { const m = (await d.ask('chat', { peer: from })).messages.map(x => x.body).filter(b => all.includes(b)); return [m.length, new Set(m).size] }
    await wait('all of them on the tablet', 120000, async () => (await count(tablet))[1] === 30 || null, 1000)
    await sleep(5000)
    const [t, td] = await count(tablet), [d, dd] = await count(desk)
    p.check(`9: ${name} is back on hub B and its request for the read grant ${how}: 30 messages sent then are on the tablet, which has only hub B, and on the desk, once each`, t === 30 && td === 30 && d === 30 && dd === 30, { tablet: t, desk: d, as_they_were_sent: was, asked, trap_met: trap.held.length })
  }

  // ---- 11
  if (typeof flags.only === 'string' && part(11)) {
    const people = ['una', 'vic', 'wes', 'ada'].map(person).map(who => ({ who, a: open(who, `${who.id}-desk`), b: open(who, `${who.id}-tablet`) }))
    const all = []
    for (const x of people) all.push(await join(x.a, A), await join(x.b, B))
    if (!p.check('11: four more contacts, each with a desk on hub A alone and a tablet on hub B alone', all.every(Boolean), all)) return p.summary()
    await everyone()
    for (const x of people) if (!await ready(x.who, [A, B], x.a, everySender)) return p.summary()
    const una = people[0], made = await rig.tool('rhea', 'orgtree_thread', { action: 'create', peer: `@net:${una.who.address}`, thread: 'later', agent: 'rhea' })
    const threaded = made.ok && !!await wait('the thread to be on both hubs', 90000, async () => (await Promise.all([A, B].map(async h => (await h.ok('GET', `/api/threads?with=${org}&state=all&limit=200`, una.who)).threads.some(t => t.thread === 'later')))).every(Boolean) || null)
    if (!p.check('11: rhea has a thread with Una on both hubs', threaded, made)) return p.summary()
    const scratch = path.join(rig.data, 'scratch', rig.org, 'rhea')
    fs.mkdirSync(scratch, { recursive: true })
    const rounds = Number(flags.rounds ?? 12), kinds = ['A and C are up', 'C is up, A 45 s later', 'all three come up at once']
    let lost = 0, sentAll = 0
    for (let i = 1; i <= rounds; i++) {
      const kind = kinds[(i - 1) % 3], t0 = Date.now()
      await everyone()
      for (const x of people) { await on(x.a, A); await on(x.b, B) }
      for (const h of [A, B, C]) h.stop()
      await wait('both orgs to lose every hub', 60000, async () => { for (const o of [rig.org, second]) for (const h of [A, orgB, C]) if (await seen(o, h)) return null; return !(await k.connected()).length || null })
      // another contact, and another kind of message, is first each time
      const turn = people.map((_, j) => people[(i + j) % 4]), msgs = []
      const say = async (x, name, chat, what, send) => { const body = `ELEVEN ${i}: ${name} to ${x.who.id}, ${what}`; msgs.push({ x, name, chat, body }); await send(body) }
      const extra = [
        ['a file', async (x, body) => { const file = `r${i}-${x.who.id}.bin`; fs.writeFileSync(path.join(scratch, file), crypto.randomBytes(3000)); const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${x.who.address}`, body, attachments: [file] }); if (!r.ok) p.check('11: rhea can send a file', false, r) }],
        ['in a thread', async (x, body) => { const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${x.who.address}`, body, thread: 'later' }); if (!r.ok) p.check('11: rhea can write in the thread', false, r) }]]
      const extras = async () => { for (const [what, send] of i % 2 ? extra : [...extra].reverse()) { const x = what === 'a file' ? turn[0] : una; await say(x, 'Orgtree', what === 'a file' ? org : `${org}/later`, what, body => send(x, body)) } }
      if (i % 4 < 2) await extras()
      for (const m of [1, 2]) for (const x of turn) for (const [name, chat, send] of everySender) await say(x, name, chat, m, body => send(x.who, body))
      if (i % 4 >= 2) await extras()
      const queued = rig.one(`SELECT count(*)::int AS n FROM ot.org_inbox WHERE dir = 'out' AND state = 'queued' AND body LIKE 'ELEVEN ${i}:%'`).n
      k.stop()
      await rig.crash()
      const up = kind === kinds[0] ? [A, C] : kind === kinds[1] ? [C] : [A, B, C]
      const later = kind === kinds[2] ? (async () => { await sleep(500); for (const h of up) await h.start() })() : Promise.all(up.map(h => h.start()))
      if (kind !== kinds[2]) await later
      k = open(kim, 'kim')
      await rig.restart(); await later
      for (const o of [rig.org, second]) await orgOn(o, up.map(h => h === B ? orgB : h))
      if (kind === kinds[1]) { await sleep(45000); await A.start() }
      const missing = async w => { const out = []; for (const m of msgs) { const s = await m.x[w].shown(m.chat, m.body); if (s.times !== 1) out.push(`${m.body}: ${s.times}`) } return out }
      await wait('the desks to have them all', 240000, async () => !(await missing('a')).length || null, 2000)
      const desks = await missing('a'), owed = rig.one(`SELECT count(*)::int AS n FROM ot.org_inbox i WHERE i.body LIKE 'ELEVEN ${i}:%' AND EXISTS (SELECT 1 FROM ot.net_sent_legs l WHERE l.inbox_id = i.id AND l.state = 'queued')`).n
      if (kind !== kinds[2]) { await sleep(5000); await B.start() }
      await wait('the tablets to have them all', 240000, async () => !(await missing('b')).length || null, 2000)
      await sleep(5000)
      const tablets = await missing('b')
      lost += tablets.length + desks.length; sentAll += msgs.length
      p.check(`11, round ${i}, ${kind}: all ${msgs.length} messages are on their desk (hub A) and their tablet (hub B), each once`, !desks.length && !tablets.length && !(await missing('a')).length, { orgtree_queued_at_the_stop: queued, orgtree_owed_before_b: kind === kinds[2] ? undefined : owed, desks, tablets, took_s: Math.round((Date.now() - t0) / 1000) })
    }
    p.note(`11: ${sentAll} messages in ${rounds} rounds, ${lost} missing or doubled`)
  }

  // ---- 12
  if (typeof flags.only === 'string' && part(13)) {
    const older = flags.engine
    if (typeof older !== 'string' || typeof flags.new !== 'string') throw new Error('step 13 needs --engine <4.15.1> and --new <the newer engine>')
    const lost = 'THIRTEEN: unsent, Orgtree had both copies', never = 'THIRTEEN: unsent before Orgtree had a copy', wanted = 'THIRTEEN: not unsent', held = 'THIRTEEN: unsent on 4.15.1, which waits for hub B'
    const quiet = body => told(body) === 0 && !mail(body).length
    const idle = () => wait('rhea to be free', 90000, () => rig.turns('rhea').every(t => t.ended_at) || null, 1000)
    const without = async h => { h.stop(); await wait('the org to lose hub B', 60000, async () => !await seen(rig.org, orgB) || null) }
    await everyone()
    // 4.15.1 keeps it for hub B; the update removes it
    p.check('13: rhea is busy', await busy())
    const h = await copies(zoe, [A, B], held)
    await wait('the message to wait for rhea', 30000, () => mail(held).some(m => m.state === 'pending') || null)
    await sleep(5000)
    await without(B)
    const r = [await unsend(A, zoe, h)]
    await sleep(5000)
    p.check('13: 4.15.1 still holds the unsent message for hub B', r[0].status === 200 && mail(held).length === 1 && told(held) === 0, { r, mail: mail(held) })
    await idle()
    await sleep(5000)
    p.check('13: and she did not get it when she was free', mail(held).length === 1 && told(held) === 0, { mail: mail(held), told: told(held) })
    await rig.restart({ engine: flags.new })
    p.check('13: after the update it is gone', quiet(held), { told: told(held), mail: mail(held) })
    await B.start()
    await everyone()
    p.check('13: rhea is busy again', await busy())
    const l = await copies(zoe, [A, B], lost)
    await wait('the message to wait for rhea', 30000, () => mail(lost).some(m => m.state === 'pending') || null)
    await sleep(5000)
    await without(B)
    r.push(await unsend(A, zoe, l))
    await wait('the mail to be withdrawn', 10000, () => !mail(lost).length || null, 250)
    await idle()
    await rig.crash(); await B.start()
    const n = await copies(zoe, [A, B], never)
    r.push(await unsend(A, zoe, n))
    B.stop()
    await rig.restart({ engine: flags.new })
    await wait('the org to be on hub A', 180000, () => seen(rig.org, A), 1000)
    await sleep(10000)
    // back to 4.15.1, and hub B with its two copies is there
    await rig.restart({ engine: older })
    await B.start()
    await orgOn(rig.org)
    await copies(zoe, [B], wanted)
    const got = await wait('rhea to get the control', 120000, () => told(wanted) || null, 500)
    await sleep(90000)
    p.check('13: back on 4.15.1: what was unsent and gone stays gone', r.every(x => x.status === 200) && quiet(held) && quiet(lost), { told: [told(held), told(lost)], mail: [mail(held), mail(lost)] })
    p.check('13: control: a message that was not unsent reaches her there', !!got, { told: told(wanted) })
    p.note(`13: back on 4.15.1, the message it never had a copy of: ${JSON.stringify({ told: told(never), mail: mail(never) })}`)
    await idle()
    const before = [held, lost, never].map(told)
    await rig.restart({ engine: flags.new })
    await orgOn(rig.org)
    await sleep(45000)
    p.check('13: updated again: nothing comes back', JSON.stringify([held, lost, never].map(told)) === JSON.stringify(before) && quiet(held) && quiet(lost), { told: before, mail: [mail(held), mail(lost)] })
  }

  if (typeof flags.only === 'string' && part(12)) {
    const people = ['una', 'vic', 'wes'].map(person).map(who => ({ who, a: open(who, `${who.id}-desk`), b: open(who, `${who.id}-tablet`) }))
    const orgsSend = [['Orgtree', org, rhea], ['the second org', org2, (who, body) => post(second, 'sam', who, body)]]
    for (const x of people) { await join(x.a, A); await join(x.b, B) }
    await everyone()
    for (const x of people) for (const [name, chat, send] of orgsSend) {
      const body = `TWELVE, before: ${name} to ${x.who.id}`
      await send(x.who, body)
      p.check(`12: on 4.14.4 ${name}'s message to ${x.who.id} arrives`, !!await wait(`"${body}"`, 60000, async () => await has(x.a, chat, body) + await has(x.b, chat, body) || null))
    }
    // two more, for messages with files and in a thread
    const scratch = path.join(rig.data, 'scratch', rig.org, 'rhea')
    fs.mkdirSync(scratch, { recursive: true })
    const [yen, xen] = ['yen', 'xen'].map(person).map(who => ({ who })), files = {}
    const write = async (x, body, thread, bytes) => {
      if (bytes) { const name = `${x.who.id}-${bytes}.bin`, data = crypto.randomBytes(bytes); fs.writeFileSync(path.join(scratch, name), data); files[body] = { name, sha: sha256(data) } }
      const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${x.who.address}`, body, ...(thread ? { thread } : {}), ...(bytes ? { attachments: [files[body].name] } : {}) })
      if (!r.ok) p.check(`12: rhea can send "${body}"`, false, r)
    }
    // Xen is on C alone when the thread is made, and moves
    const was = open(xen.who, 'xen-old')
    await join(was, C)
    const made = await wait('rhea to make the thread', 60000, async () => { const r = await rig.tool('rhea', 'orgtree_thread', { action: 'create', peer: `@net:${xen.who.address}`, thread: 'moved', agent: 'rhea' }); return r.ok || null }, 3000)
    await write(xen, 'TWELVE, before: in the thread', 'moved')
    const there = !!await wait('the thread message on hub C', 60000, async () => await has(was, `${org}/moved`, 'TWELVE, before: in the thread') || null)
    was.stop()
    const moved = await C.call('POST', '/api/unregister', xen.who, { slug: xen.who.address })
    for (const x of [yen, xen]) { x.a = open(x.who, `${x.who.id}-desk`); x.b = open(x.who, `${x.who.id}-tablet`); await join(x.a, A); await join(x.b, B) }
    await everyone()
    p.check('12: a thread made on hub C carries mail there; then its contact leaves C for A and B', !!made && there && moved.status === 200, { made, there, moved: moved.status })
    for (const x of [yen, xen]) { const body = `TWELVE, before: to ${x.who.id}`; await write(x, body); p.check(`12: on 4.14.4 a message to ${x.who.id} arrives`, !!await wait(`"${body}"`, 60000, async () => await has(x.a, org, body) + await has(x.b, org, body) || null)) }
    const msgs = []
    const off = async () => { for (const h of [A, B, C]) h.stop(); await wait('both orgs to lose every hub', 60000, async () => { for (const o of [rig.org, second]) for (const h of [A, orgB, C]) if (await seen(o, h)) return null; return true }) }
    const queue = async (x, what) => { for (const m of [1, 2]) for (const [name, chat, send] of orgsSend) { const body = `TWELVE, ${what}: ${name} to ${x.who.id} ${m}`; msgs.push({ x, chat, body }); await send(x.who, body) } }
    const refused = () => rig.sql(`SELECT id, body, hub, state, last_err FROM ot.org_inbox WHERE dir = 'out' AND state = 'queued' AND body LIKE 'TWELVE%' AND last_err LIKE 'no org registered%'`)
    /** The first message with a file and the first in the thread. */
    const special = () => refused().filter(m => ['a small file', 'thread, a text'].some(w => m.body === `TWELVE, queued: ${w}`))
    await off()
    for (const x of people) await queue(x, 'queued')
    const extra = [[yen, 'a small file', null, 3000], [yen, 'behind the file', null], [yen, 'a file of 2 MB', null, 2000000], [yen, 'behind that', null],
      [xen, 'thread, a text', 'moved'], [xen, 'thread, a file', 'moved', 300000], [xen, 'thread, behind the file', 'moved'], [xen, 'outside the thread', null]]
    for (const [x, what, thread, bytes] of extra) { const body = `TWELVE, queued: ${what}`; msgs.push({ x, chat: thread ? `${org}/${thread}` : org, body }); await write(x, body, thread, bytes) }
    await rig.crash(); await C.start(); await rig.restart()
    for (const o of [rig.org, second]) await orgOn(o, [C])
    await wait('4.14.4 to tie texts to hub C', 60000, () => (refused().length >= 4 && special().length === 2) || null)
    const stuck = refused()
    p.check('12: 4.14.4, with hub C alone: first texts are tied to hub C, which knows none of the contacts; the next ones wait behind them', stuck.length >= 1 && stuck.every(m => m.hub), stuck)
    p.check('12: and so are the first message with a file and the first one in the thread', special().length === 2 && special().every(m => m.hub), special())
    C.stop()
    await wait('both orgs to lose hub C', 60000, async () => !await seen(rig.org, C) && !await seen(second, C) || null)
    await rig.crash(); await C.start()
    const t0 = Date.now()
    await rig.restart({ engine: flags.new })
    for (const o of [rig.org, second]) await orgOn(o, [C])
    await sleep(45000)
    p.note(`12: the newer Orgtree, 45 s with hub C alone: ${JSON.stringify(rig.sql(`SELECT id, hub, last_err FROM ot.org_inbox WHERE dir = 'out' AND body LIKE 'TWELVE, %' AND state = 'queued' ORDER BY id`))}`)
    const c = C.name, tries = fs.readdirSync(path.join(rig.data, 'diagnostics', 'logs')).filter(f => f.startsWith('20')).map(f => path.join(rig.data, 'diagnostics', 'logs', f)).filter(f => fs.statSync(f).mtimeMs > t0)
    p.note(`12: refusals by hub ${c} in those 45 s: ` + tries.map(f => (fs.readFileSync(f, 'utf8').split('\n').filter(l => l.includes('net.stamp(') && l.includes('err="no org registered')).length)).pop())
    await A.start()
    for (const o of [rig.org, second]) await orgOn(o, [A, C])
    const missing = async w => { const out = []; for (const m of msgs) { const s = await m.x[w].shown(m.chat, m.body); if (s.times !== 1) out.push(`${m.body}: ${s.times}`) } return out }
    await wait('the desks to have them all', 240000, async () => !(await missing('a')).length || null, 2000)
    const desks = await missing('a')
    p.check(`12: hub A is up too: all ${msgs.length} messages from 4.14.4's queue are on their desks, each once`, !desks.length, { desks, stuck: refused() })
    const whole = async () => {
      const bad = []
      for (const m of msgs.filter(m => files[m.body])) {
        const { id } = await m.x.a.shown(m.chat, m.body), atts = async () => id ? (await m.x.a.ask('message', { id }))?.attachments ?? [] : []
        for (const a of await atts()) await m.x.a.ask('download', { id, file: a.local_id }).catch(e => bad.push(`${m.body}: ${e.message}`))
        await wait(`the file of "${m.body}"`, 60000, async () => { const a = await atts(); return (a.length === 1 && a[0].state === 'done') || null })
        const [a] = await atts()
        if (!a?.local_path || a.name !== files[m.body].name || !fs.existsSync(a.local_path) || sha256(fs.readFileSync(a.local_path)) !== files[m.body].sha) bad.push(`${m.body}: ${JSON.stringify(a ?? null)}`)
      }
      return bad
    }
    const broken = await whole()
    p.check(`12: the ${Object.keys(files).length} files are whole on the desk`, !broken.length, broken)
    const outside = (await xen.a.ask('chat', { peer: org })).messages.map(m => m.body).filter(b => b.includes('queued: thread'))
    p.check('12: what was written in the thread is nowhere outside it', !outside.length, outside)
    await B.start()
    await everyone()
    await write(xen, 'TWELVE, after: in the thread', 'moved')
    await wait('the next thread message on the desk', 60000, async () => await has(xen.a, `${org}/moved`, 'TWELVE, after: in the thread') || null)
    const next = { desk: await has(xen.a, `${org}/moved`, 'TWELVE, after: in the thread'), tablet: await has(xen.b, `${org}/moved`, 'TWELVE, after: in the thread') }
    p.check('12: every hub is up: the next message in the thread is on the desk once', next.desk === 1, next)
    p.note('12: on the tablets (hub B); nothing was stored of them, so a text from the old queue may be missing: ' + JSON.stringify(await missing('b')))
    for (const x of people) if (!await ready(x.who, [A, B], x.a, orgsSend)) return p.summary()
    p.check('12: and still each once', !(await missing('a')).length, await missing('a'))
    const order = []
    for (const [x, name, chat] of [...people.flatMap(x => orgsSend.map(([name, chat]) => [x, name, chat])), [yen, 'Orgtree', org], [xen, 'Orgtree, in the thread', `${org}/moved`]]) { const at = (await x.a.ask('chat', { peer: chat })).messages.map(m => m.body), want = msgs.filter(m => m.x === x && m.chat === chat).map(m => at.indexOf(m.body)); if (want.some((v, i) => i && v < want[i - 1])) order.push(`${name} to ${x.who.id}: ${want}`) }
    p.check('12: in the order they were written', !order.length, order)
  }

  if (!part(4) && !part(5) && !part(10)) return p.summary()
  await everyone()
  if (!await ready(rob, [A, C], r1, everySender)) return p.summary()
  const usual = await prompt('with every hub up', 15000)
  const limit = Math.max(10000, usual * 3)

  // ---- 4
  if (part(4)) for (const when of ['everything was sent', 'messages were still queued']) {
    await everyone()
    if (!await ready(pat, [A, B], desk, senders)) return p.summary()
    const all = {}
    B.stop()
    await wait('the org to lose hub B', 60000, async () => !await seen(rig.org, orgB) || null)
    for (const [name] of senders) all[name] = Array.from({ length: 120 }, (_, i) => `FOUR, restarted when ${when}: ${name} ${i + 1}`)
    // by turns, so that both apps still have some queued
    for (let i = 0; i < 120; i++) for (const [name, , send] of senders) await send(pat, all[name][i])
    /** The numbers `d` doesn't show. */
    const missing = async d => { const out = {}; for (const [name, from] of senders) { const m = (await d.ask('chat', { peer: from })).messages.map(x => x.body); out[name] = all[name].map((b, i) => m.includes(b) ? 0 : i + 1).filter(Boolean) } return out }
    const none = m => Object.values(m).every(x => !x.length)
    const rows = where => rig.one(`SELECT count(*)::int AS n FROM ot.org_inbox i WHERE i.dir = 'out' AND i.body LIKE 'FOUR, restarted when ${when}:%' AND ${where}`).n
    const owed = () => rows(`EXISTS (SELECT 1 FROM ot.net_sent_legs l WHERE l.inbox_id = i.id AND l.state = 'queued')`)
    if (when === 'everything was sent') {
      const sent = await wait('the desk to have them all', 600000, async () => none(await missing(desk)) || null, 2000)
      const waiting = owed()
      p.check('4: hub B is off: the desk has all 240, and each of the org\'s 120 also waits for hub B', !!sent && waiting === 120, { waiting, desk_misses: await missing(desk) })
      await prompt('4, hub B off', limit)
    } else {
      const states = (await k.ask('chat', { peer: pat.address })).messages.filter(m => all.Hubchat.includes(m.body)).map(m => m.state)
      p.note('4: as both apps are stopped: ' + JSON.stringify({ orgtree_queued: rows(`i.state = 'queued'`), hubchat_queued: states.filter(x => x === 'queued' || x === 'sending').length }))
    }
    k.stop()
    await rig.restart()
    k = open(kim, 'kim')
    for (const o of [rig.org, second]) await orgOn(o, [A, C])
    await on(k, A); await on(k, C)
    await prompt(`4, just restarted when ${when}, hub B still off`, limit)
    await sleep(100000)
    await prompt(`4, restarted when ${when}, two minutes on`, limit)
    const sent = await wait('the desk to have them all', 900000, async () => none(await missing(desk)) || null, 2000)
    p.check(`4, restarted when ${when}: the desk has all 240 while hub B is off`, !!sent, { desk_misses: await missing(desk), owed: owed() })
    await B.start()
    const t = Date.now()
    await wait('the tablet to have them all', 600000, async () => none(await missing(tablet)) || null, 2000)
    const took = Date.now() - t
    await sleep(10000)
    const got = {}
    for (const d of [desk, tablet]) for (const [name, from] of senders) { const m = (await d.ask('chat', { peer: from })).messages.map(x => x.body).filter(b => all[name].includes(b)); got[`${d.name}, ${name}`] = { shown: m.length, different: new Set(m).size } }
    p.check(`4, restarted when ${when}: hub B is back, and the tablet, which has only hub B, gets all 240, each once`, Object.values(got).every(g => g.shown === 120 && g.different === 120), { took_ms: took, got, tablet_misses: await missing(tablet) })
  }

  // ---- 10
  if (part(10)) for (let i = 1; i <= 3; i++) {
    await everyone()
    C.stop()
    await wait('everybody to lose hub C', 60000, async () => !await seen(rig.org, C) && !await seen(second, C) && !(await k.connected()).includes(C.url) || null)
    await C.start()
    for (const o of [rig.org, second]) await orgOn(o)
    await on(k, C)
    await prompt(`10, hub C just back, ${i}`, Math.max(15000, limit))
  }

  // ---- 5
  if (part(5)) {
    await everyone()
    if (!await ready(pat, [A, B], desk, senders)) return p.summary()
    orgB.hang(); kimB.hang()
    const t = Date.now(), all = Object.fromEntries(senders.map(([name]) => [name, Array.from({ length: 40 }, (_, i) => `FIVE: ${name} to Pat ${i + 1}`)]))
    for (const [name, , send] of senders) for (const b of all[name]) await send(pat, b)
    await prompt('5, hub B never answers', Math.max(15000, limit))
    await sleep(Math.max(0, 100000 - (Date.now() - t)))
    await prompt('5, after 100 s of silence', Math.max(15000, limit))
    for (const [name, from] of senders) {
      await wait(`Pat's desk to have ${name}'s`, 60000, async () => await has(desk, from, all[name][39]) || null)
      const got = (await desk.ask('chat', { peer: from })).messages.map(m => m.body).filter(b => all[name].includes(b))
      p.check(`5: ${name}'s 40 messages to Pat reach the desk through hub A, once`, got.length === 40 && new Set(got).size === 40, { shown: got.length, different: new Set(got).size })
    }
    orgB.go(); kimB.go()
    const missing = async () => { const out = {}; for (const [name, from] of senders) { const m = (await tablet.ask('chat', { peer: from })).messages.map(x => x.body); out[name] = all[name].filter(b => !m.includes(b)).length } return out }
    await wait('the tablet to get what waited for hub B', 420000, async () => Object.values(await missing()).every(x => x === 0) || null, 2000)
    const left = await missing()
    p.check('5: hub B answers again: the tablet, which has only hub B, gets them too', Object.values(left).every(x => x === 0), { missing: left })
  }
  return p.summary()
}
