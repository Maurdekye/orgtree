// Proof: files between Orgtree's and Hubchat's own code over real Mail hubs with
// multi-hub delivery on (@coordinator-opus m605bf831479d). Loopback, synthetic
// accounts, generated files. "Whole" always means: downloaded on that device and
// the same SHA-256 as the file that was sent.
//   hubs     A and B; C without it (--old-hub); D with it, files up to 1 MB
//   org      rhea holds the org mailbox
//   Pat      desk on A, phone on B: a file to him needs both hubs
//   Kim      desk on A and B, tablet on A, phone on B
//   Quinn    one device, on C.   Sam: desk on A, phone on D
//   1  rhea to Pat, two small files (all hubs at once) and one of 12 MB (one hub first)
//   2  Pat and Kim to rhea; and a copy through both hubs: one wake, one download
//   3  Kim to Pat, small and large
//   4  a hub is down when the file is sent: the other device has it at once, the
//      device on that hub once it is back
//   5  a hub is gone when the file is fetched: it comes from the other one
//   6  in a named thread, both ways
//   7  taken back: gone from both devices, also when one hub was down
//   8  D takes no file this big: the device elsewhere gets it, nothing stays stuck
//   9  C: as today
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-files.mjs
//   --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <HUB_TEST_PG folder>
//   --old-hub <orgtree-mailhub.exe 2.12, for the hub without it; needed when --hub is 2.13.0 or newer>

import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

import { Proof } from '../proof.mjs'
import { HubWorld, person, sha256 } from '../realhubs.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
const SMALL = 300_000, LARGE = 12_000_000, TOO_BIG = 2_000_000
let world, A, B, C, D

export async function setup(flags) {
  for (const k of ['hub', 'device', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'mhfiles').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true })
  C = await world.hub(flags['old-hub'] ?? flags.hub, 'c', { multihub: false })
  D = await world.hub(flags.hub, 'd', { multihub: true, env: { HUB_MAX_FILE_BYTES: '1000000' } })
  return { hub: flags.hub, reachHubs: [A.url, B.url, C.url, D.url],
    fixture: { org: { name: 'Two hubs' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-files')
  try { return await proof(rig, p, flags) } finally {
    for (const h of world.hubs) p.file(`hub-${h.name}.json`, h.health)
    p.keep(rig, { agents: ['rhea'], grep: /net\.|hub|route|copy|copies|transfer|upload|download/i })
    world.stop()
  }
}

async function proof(rig, p, flags) {
  const q = s => String(s).replace(/'/g, "''")
  const wait = async (what, timeout, fn) => { try { return await rig.waitFor(fn, { what, timeout }) } catch (e) { p.note(e.message); return null } }
  const engineOn = hubs => wait(`the org to be connected to ${hubs.map(h => h.name)}`, 120000, async () => {
    const t = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    return hubs.every(h => t.some(x => x.address === h.url && x.connected)) || null
  })
  const deviceOn = (d, h) => wait(`${d.name} to be connected to ${h.name}`, 120000, async () => (await d.connected()).includes(h.url) || null)
  const join = async (d, h) => { await d.ask('add_hub', { address: h.url }); return !!await deviceOn(d, h) }

  await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: [A, B, C, D].map(h => ({ address: h.url, enabled: true })) })
  if (!p.check('the engine connects to all four hubs', !!await engineOn([A, B, C, D]))) return p.summary()
  const identity = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(rig.org)}' AND state = 'active'`).i
  const org = { address: (typeof identity === 'string' ? JSON.parse(identity) : identity).slug }
  const [pat, kim, quinn, sam] = ['pat', 'kim', 'quinn', 'sam'].map(person)
  const dev = (who, name) => world.device(flags.device, who, name)
  const desk = dev(pat, 'pat-desk'), phone = dev(pat, 'pat-phone'), kDesk = dev(kim, 'kim-desk'), kTablet = dev(kim, 'kim-tablet'), kPhone = dev(kim, 'kim-phone')
  const q1 = dev(quinn, 'quinn'), sDesk = dev(sam, 'sam-desk'), sPhone = dev(sam, 'sam-phone')
  const joined = [await join(desk, A), await join(phone, B), await join(kDesk, A), await join(kDesk, B), await join(kTablet, A), await join(kPhone, B), await join(q1, C), await join(sDesk, A), await join(sPhone, D)]
  if (!p.check('every device is on its hubs', joined.every(Boolean), joined)) return p.summary()
  await sleep(20000)

  // ---- helpers
  const scratch = path.join(rig.data, 'scratch', rig.org, 'rhea'), own = path.join(world.dir, 'files')
  fs.mkdirSync(scratch, { recursive: true }); fs.mkdirSync(own, { recursive: true })
  /** A new file with its own bytes: { name, path, sha }. */
  const make = (dir, name, bytes) => {
    const b = crypto.randomBytes(bytes), at = path.join(dir, name)
    fs.writeFileSync(at, b)
    return { name, path: at, bytes, sha: sha256(b) }
  }
  const write = async (to, body, files, thread) => {
    const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${to.address}`, body, attachments: files.map(f => f.name), ...(thread ? { thread } : {}) })
    if (!r.ok) p.check(`rhea can send "${body}"`, false, r)
    return r.ok
  }
  const send = async (d, to, body, files) => { const id = crypto.randomUUID(); await d.ask('send', { id, peer: to, body, files: files.map(f => f.path) }); return id }
  const arrives = (d, chat, body, timeout = 120000) => wait(`${d.name} to show "${body}"`, timeout, async () => (await d.shown(chat, body)).times > 0 || null)
  /** Shown once, announced once, and every file whole on that device. */
  const look = async (d, chat, body, files, timeout = 120000) => {
    if (!await arrives(d, chat, body, timeout)) return { shown: 0 }
    const { id } = await d.shown(chat, body)
    const atts = async () => (await d.ask('message', { id }))?.attachments ?? []
    const first = await atts()
    for (const a of first) await d.ask('download', { id, file: a.local_id }).catch(e => p.note(`${d.name}: ${e.message}`))
    await wait(`${d.name} to have the files of "${body}"`, 120000, async () => { const a = await atts(); return (a.length === files.length && a.every(x => x.state === 'done')) || null })
    const got = (await atts()).map(a => ({ name: a.name, state: a.state, error: a.error ?? undefined, same: !!a.local_path && fs.existsSync(a.local_path) && files.some(f => f.name === a.name && f.sha === sha256(fs.readFileSync(a.local_path))) }))
    await sleep(3000)
    const s = await d.shown(chat, body)
    return { shown: s.times, alerts: s.alerts, files: got }
  }
  const whole = (s, files) => s.shown === 1 && s.alerts === 1 && s.files?.length === files.length && s.files.every(f => f.state === 'done' && f.same)
  const allWhole = async (what, devices, chat, body, files) => {
    const seen = {}
    for (const d of devices) seen[d.name] = await look(d, chat, body, files)
    return p.check(what, Object.values(seen).every(s => whole(s, files)), seen)
  }
  const wakes = body => rig.fakeLog('rhea').filter(l => l.kind === 'turn' && JSON.stringify(l.prompt ?? '').includes(body)).length
  /** rhea woke once, one row, and the files in it are whole. */
  const reached = async (what, body, files, thread = null) => {
    await wait(`rhea's turn with "${body}"`, 120000, () => wakes(body) || null)
    await sleep(8000)
    const rows = rig.sql(`SELECT attachments, hub_thread FROM ot.org_inbox WHERE dir = 'in' AND body = '${q(body)}'`)
    const atts = rows.flatMap(r => typeof r.attachments === 'string' ? JSON.parse(r.attachments) : r.attachments ?? [])
    const got = { turns: wakes(body), rows: rows.length, thread: rows[0]?.hub_thread ?? null, files: atts.map(a => ({ name: a.name, same: !!a.path && fs.existsSync(a.path) && files.some(f => f.name === a.name && f.sha === sha256(fs.readFileSync(a.path))) })) }
    return p.check(what, got.turns === 1 && got.rows === 1 && got.thread === thread && got.files.length === files.length && got.files.every(f => f.same), got)
  }
  const row = body => rig.one(`SELECT id, state, hub, last_err FROM ot.org_inbox WHERE dir = 'out' AND body = '${q(body)}' ORDER BY id DESC LIMIT 1`)
  const legs = body => rig.sql(`SELECT l.hub, l.state, l.settled, l.last_err FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE i.body = '${q(body)}' ORDER BY l.rank`)
  const viaBoth = async (what, body) => {
    await wait(`both hubs to have "${body}"`, 90000, () => { const l = legs(body); return (l.length === 2 && l.every(x => x.state === 'accepted' && x.settled)) || null })
    const l = legs(body)
    return p.check(what, l.length === 2 && l.every(x => x.state === 'accepted' && x.settled), l)
  }

  // ---- 1
  const s1 = make(scratch, 'first small.bin', SMALL), s2 = make(scratch, 'zweite Größe.bin', SMALL), big1 = make(scratch, 'large.bin', LARGE)
  const m1 = 'ONE: two small files from rhea', m1b = 'ONE: a large file from rhea'
  await write(pat, m1, [s1, s2])
  await allWhole('1: two small files from an agent: whole on both of Pat\'s devices, which share no hub, shown once', [desk, phone], org.address, m1, [s1, s2])
  await viaBoth('1: and both hubs have the message', m1)
  await write(pat, m1b, [big1])
  await allWhole('1: a 12 MB file from an agent: whole on both devices', [desk, phone], org.address, m1b, [big1])
  await viaBoth('1: and both hubs have it', m1b)

  // ---- 2
  const s3 = make(own, 'from pat.bin', SMALL), big2 = make(own, 'large from kim.bin', LARGE)
  const m2 = 'TWO: a file from Pat\'s phone', m2b = 'TWO: a large file from Kim'
  await send(phone, org.address, m2, [s3])
  await reached('2: a file from Hubchat: rhea wakes once, with the whole file', m2, [s3])
  await send(kDesk, org.address, m2b, [big2])
  await reached('2: a 12 MB file from Hubchat: rhea wakes once, with the whole file', m2b, [big2])
  /** One message with a file through several hubs, by the hubs' own API: Hubchat needs one hub to reach an agent. */
  const copies = async (hubs, body, f) => {
    const id = crypto.randomUUID(), sent_at = new Date().toISOString()
    const owner = async a => (await hubs[0].ok('GET', '/api/roster', kim)).roster.find(r => r.slug === a)?.picture_owner
    const [from_owner, to_owner] = [await owner(kim.address), await owner(org.address)]
    const content_digest = sha256(JSON.stringify(['mailhub/content/v1', from_owner, to_owner, 'main', id, null, sent_at, null, null, null, sha256(body), [[f.name, f.bytes, f.sha]]]))
    const sentTo = []
    for (const h of hubs) {
      const up = await fetch(`${h.url}/api/attachments?name=${encodeURIComponent(f.name)}`, { method: 'POST', headers: { 'X-Org-Auth': `${kim.address}:${kim.secret}` }, body: fs.readFileSync(f.path) })
      sentTo.push([h, (await up.json()).id])
    }
    for (const [h, file] of sentTo) await h.ok('POST', '/api/send', kim, { id, to: org.address, sent_at, body, attachments: [file],
      copy: { v: 1, from_owner, to_owner, conversation: 'main', content_digest, generation: '1', intended_legs: hubs.length, push_selectors: { to: [], from: [] } } })
    return id
  }
  const s4 = make(own, 'twice.bin', LARGE), m2c = 'TWO: the same file through both hubs'
  const twice = await copies([A, B], m2c, s4)
  await reached('2: a message with a file that comes through both hubs: one wake, one file, whole', m2c, [s4])
  const fetched = rig.sql(`SELECT i.hub FROM ot.net_downloads d JOIN ot.net_incoming i ON i.id = d.incoming_id WHERE i.net_id = '${twice}'`)
  p.check('2: and it was downloaded once', fetched.length === 1, fetched)

  // ---- 3
  const s5 = make(own, 'to pat.bin', SMALL), big3 = make(own, 'large to pat.bin', LARGE)
  const m3 = 'THREE: a small file from Kim', m3b = 'THREE: a large file from Kim'
  await send(kDesk, pat.address, m3, [s5])
  await allWhole('3: a small file from Hubchat to Hubchat: whole on both devices', [desk, phone], kim.address, m3, [s5])
  await send(kDesk, pat.address, m3b, [big3])
  await allWhole('3: a 12 MB file from Hubchat to Hubchat: whole on both devices', [desk, phone], kim.address, m3b, [big3])

  // ---- 4
  B.stop()
  await sleep(8000)
  const big4 = make(scratch, 'while down.bin', LARGE), big5 = make(own, 'kim while down.bin', LARGE), s6 = make(scratch, 'small while down.bin', SMALL)
  const m4 = 'FOUR: a large file from rhea while hub B is down', m4b = 'FOUR: a small file from rhea while hub B is down', m4c = 'FOUR: a large file from Kim while hub B is down'
  await write(pat, m4, [big4]); await write(pat, m4b, [s6]); await send(kDesk, pat.address, m4c, [big5])
  await allWhole('4: hub B is down: Pat\'s desk has rhea\'s large file at once', [desk], org.address, m4, [big4])
  await allWhole('4: and her small one', [desk], org.address, m4b, [s6])
  await allWhole('4: and Kim\'s', [desk], kim.address, m4c, [big5])
  fs.rmSync(big5.path)
  await B.start()
  await allWhole('4: hub B is back: the phone, which has only B, gets rhea\'s large file', [phone], org.address, m4, [big4])
  await allWhole('4: and her small one', [phone], org.address, m4b, [s6])
  await allWhole('4: and Kim\'s, though Kim deleted the file after sending', [phone], kim.address, m4c, [big5])
  await engineOn([A, B]); await deviceOn(kDesk, B); await deviceOn(kPhone, B)
  await sleep(15000)

  // ---- 5
  const big6 = make(scratch, 'from either.bin', LARGE), m5 = 'FIVE: a file that is on both hubs'
  await write(kim, m5, [big6])
  await viaBoth('5: a file for Kim is on both hubs', m5)
  await wait('Kim\'s desk to know both', 60000, async () => (await kDesk.shown(org.address, m5)).hubs.length === 2 || null)
  const at = await kDesk.shown(org.address, m5)
  const from = (await kDesk.ask('message', { id: at.id })).attachments[0]?.hub
  const gone = from && from.startsWith(B.url) ? B : A
  gone.stop()
  await wait('Kim\'s desk to notice', 60000, async () => !(await kDesk.connected()).includes(gone.url) || null)
  await allWhole(`5: Kim's desk fetches it after the hub it would come from stopped: whole, from the other one`, [kDesk], org.address, m5, [big6])
  await gone.start()
  await engineOn([A, B]); for (const [d, h] of [[desk, A], [phone, B], [kDesk, A], [kDesk, B], [kTablet, A], [kPhone, B], [sDesk, A]]) await deviceOn(d, h)
  await sleep(15000)
  const s7 = make(own, 'agent either.bin', 40_000_000), m5b = 'FIVE: for rhea, and hub A stops at once'
  await copies([A, B], m5b, s7)
  A.stop()
  await reached('5: a 40 MB file for rhea on both hubs, one of them stopped as she was told of it: one wake, whole', m5b, [s7])
  p.note('5: where the engine read it', rig.sql(`SELECT i.hub, i.state FROM ot.net_incoming i JOIN ot.org_inbox o ON o.net_id = i.net_id WHERE o.body = '${q(m5b)}'`))
  await A.start()
  await engineOn([A, B]); for (const [d, h] of [[desk, A], [kDesk, A], [kTablet, A], [sDesk, A]]) await deviceOn(d, h)
  await sleep(15000)

  // ---- 6
  const topic = 'with-files', chat = `${org.address}/${topic}`
  const made = await rig.tool('rhea', 'orgtree_thread', { action: 'create', peer: `@net:${pat.address}`, thread: topic, agent: 'rhea' })
  p.check('6: rhea makes a thread with Pat', made.ok, made.ok ? undefined : made)
  await wait('the thread on both devices', 90000, async () => ((await desk.ask('threads')).some(t => t.key === chat) && (await phone.ask('threads')).some(t => t.key === chat)) || null)
  const s8 = make(scratch, 'in the thread.bin', SMALL), s9 = make(own, 'back in the thread.bin', SMALL)
  const m6 = 'SIX: a file in the thread', m6b = 'SIX: a file back in the thread'
  await write(pat, m6, [s8], topic)
  await allWhole('6: a file in a thread: whole on both devices, in the thread', [desk, phone], chat, m6, [s8])
  await send(desk, chat, m6b, [s9])
  await reached('6: and one back in the thread reaches rhea once, whole', m6b, [s9], topic)

  // ---- 7
  const s10 = make(own, 'regret.bin', SMALL), m7 = 'SEVEN: taken back'
  const id7 = await send(kDesk, pat.address, m7, [s10])
  await arrives(desk, kim.address, m7); await arrives(phone, kim.address, m7)
  await wait('Kim\'s message to be on both hubs', 60000, async () => { const d = (await kDesk.ask('message', { id: id7 }))?.delivery; return (d && !d.waiting?.length) || null })
  await kDesk.ask('cancel', { id: id7 })
  const away = await wait('it to be gone from both', 60000, async () => ((await desk.shown(kim.address, m7)).times === 0 && (await phone.shown(kim.address, m7)).times === 0) || null)
  p.check('7: a message with a file, taken back: gone from both devices', !!away)
  B.stop()
  await sleep(8000)
  const m7b = 'SEVEN: taken back while hub B is down', m7c = 'SEVEN: the next one'
  const s11 = make(own, 'regret two.bin', SMALL)
  const id7b = await send(kDesk, pat.address, m7b, [s11])
  await arrives(desk, kim.address, m7b)
  await kDesk.ask('cancel', { id: id7b })
  await B.start()
  await deviceOn(phone, B); await deviceOn(kDesk, B); await engineOn([A, B])
  await send(kDesk, pat.address, m7c, [])
  await arrives(phone, kim.address, m7c)
  await sleep(10000)
  const never = { desk: (await desk.shown(kim.address, m7b)).times, phone: (await phone.shown(kim.address, m7b)).times }
  p.check('7: taken back while the other hub was down: it never shows on the device there', never.desk === 0 && never.phone === 0, never)

  // ---- 8
  await join(kDesk, D)
  await sleep(15000)
  const f8 = make(scratch, 'too big for d.bin', TOO_BIG), f8b = make(own, 'kim too big for d.bin', TOO_BIG)
  const m8 = 'EIGHT: rhea, bigger than hub D takes', m8b = 'EIGHT: Kim, bigger than hub D takes', m8c = 'EIGHT: only words'
  await write(sam, m8, [f8])
  const id8 = await send(kDesk, sam.address, m8b, [f8b])
  await allWhole('8: hub D takes no file this big: Sam\'s desk, on A, has rhea\'s', [sDesk], org.address, m8, [f8])
  await allWhole('8: and Kim\'s', [sDesk], kim.address, m8b, [f8b])
  await write(sam, m8c, [])
  p.check('8: a message without a file still reaches Sam\'s phone, on D', !!await arrives(sPhone, org.address, m8c), row(m8c))
  await sleep(10000)
  const info = (await kDesk.ask('message', { id: id8 }))?.delivery
  p.check('8: Hubchat says that a device may not get it, and nothing is waiting', info?.short === true && !info.waiting?.length, info)
  p.check('8: Orgtree has sent it and nothing is waiting', row(m8)?.state !== 'queued' && legs(m8).every(l => l.state !== 'queued'), { row: row(m8), legs: legs(m8) })
  p.note('8: known limit: Sam\'s phone', { rhea: (await sPhone.shown(org.address, m8)).times, kim: (await sPhone.shown(kim.address, m8b)).times })

  // ---- 9
  const s12 = make(scratch, 'plain.bin', SMALL), s13 = make(own, 'plain back.bin', LARGE)
  const m9 = 'NINE: a file on a hub without it', m9b = 'NINE: and a large one back'
  await write(quinn, m9, [s12])
  await allWhole('9: on hub C a file from rhea arrives once, whole', [q1], org.address, m9, [s12])
  p.check('9: as ordinary mail, without copies', legs(m9).length === 0, legs(m9))
  await send(q1, org.address, m9b, [s13])
  await reached('9: and a 12 MB file from Quinn wakes rhea once, whole', m9b, [s13])

  const left = rig.sql(`SELECT i.body, l.hub, l.state, l.last_err FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE l.state = 'queued'`)
  p.check('at the end Orgtree owes no hub a message', left.length === 0, left)
  return p.summary()
}
