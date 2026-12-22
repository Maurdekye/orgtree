// Proof: a device that is closed when a message is sent gets it when it is opened again,
// also when it shares no Mail hub with the person's other device (found on two real
// hubs, docket try-multi-hub-delivery-on-real-hubs-this-pc-s-hu).
//
//   hubs     A and B with HUB_MULTIHUB=1, up all the time
//   Pat      Hubchat, desk on A alone, phone on B alone; the phone is closed
//   Quinn    Hubchat, one device on A alone: the control
//   Kim      Hubchat, on A and B, writes to Pat; so does Orgtree
//   Lee      Hubchat, on A and B, new: has never seen Pat's phone open
//   1  a message 2, 30 and 150 seconds after the phone was closed
//   2  hub B restarts while the phone is closed; then a message, one in a thread, one
//      with a small and one with a 9 MB file, and Lee's first message
//   3  the desk is closed too: both get the message when they are opened
//   4  one device on both hubs: a message still goes through one hub only
// The phone is registered for app push at an address that never answers: its hub must
// queue a wake for each message. Whether a push service delivers it isn't covered.
// --short: only the 30 seconds of part 1.
//
//   node tools/rig/rig.mjs run tools/rig/proofs/multihub-closed.mjs --no-ui //     --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <template>

import crypto from 'node:crypto'

import fs from 'node:fs'
import path from 'node:path'

import { Proof } from '../proof.mjs'
import { HubWorld, person, sha256 } from '../realhubs.mjs'

let world, A, B

export async function setup(flags) {
  world = await new HubWorld(flags['hub-pg'], 'multihub').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true, env: { HUB_PUSH_ALLOW: '127.0.0.1' } })
  return { hub: flags.hub, reachHubs: [A.url, B.url],
    fixture: { org: { name: 'Two hubs' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-closed')
  try { return await proof(rig, p, flags) } finally { world.stop() }
}

async function proof(rig, p, flags) {
  const q = s => String(s).replace(/'/g, "''")
  const wait = async (what, timeout, fn) => { try { return await rig.waitFor(fn, { what, timeout }) } catch (e) { p.note(e.message); return null } }
  await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: [A, B].map(h => ({ address: h.url, enabled: true })) })
  const up = await wait('the org to connect', 120000, async () => {
    const t = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    return [A, B].every(h => t.some(x => x.address === h.url && x.connected)) || null
  })
  const identity = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(rig.org)}' AND state = 'active'`).i
  const org = (typeof identity === 'string' ? JSON.parse(identity) : identity).slug
  const pat = person('pat'), quinn = person('quinn'), kim = person('kim')
  let desk = world.device(flags.device, pat, 'desk')
  let phone = world.device(flags.device, pat, 'phone')
  let q1 = world.device(flags.device, quinn, 'quinn')
  const k = world.device(flags.device, kim, 'kim')
  const join = async (d, h) => { await d.ask('add_hub', { address: h.url }); return !!await wait(`${d.name} to connect to ${h.name}`, 60000, async () => (await d.connected()).includes(h.url) || null) }
  const joined = [await join(desk, A), await join(phone, B), await join(q1, A), await join(k, A), await join(k, B)]
  if (!p.check('everyone is connected', !!up && joined.every(Boolean), joined)) return p.summary()

  const legs = body => rig.sql(`SELECT l.hub, l.state FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE i.body = '${q(body)}'`).length
  const on = body => [A, B].filter(h => world.sql(h, `SELECT 1 FROM mailhub.messages WHERE body = '${q(body)}'`)).map(h => h.name)
  const write = async (who, body) => { const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${who.address}`, body }); if (!r.ok) p.check(`rhea can send "${body}"`, false, r) }
  const say = (who, body) => k.ask('send', { id: crypto.randomUUID(), peer: who.address, body })
  const senders = [['Orgtree', org, write], ['Hubchat', kim.address, say]]
  const ec = crypto.createECDH('prime256v1'); ec.generateKeys()
  const reg = await B.call('POST', '/api/push', pat, { device_id: 'phone', endpoint: 'https://127.0.0.1:9/wake', p256dh: ec.getPublicKey().toString('base64url'), auth: crypto.randomBytes(16).toString('base64url') })
  p.check('the phone is registered for push on hub B', reg.status === 200, reg.json)
  const owedWakes = () => Number(world.sql(B, `SELECT pending FROM mailhub.device_push WHERE slug = '${pat.address}' AND device_id = 'phone'`) || -1)
  let n = 0
  // both senders know both of Pat's devices once a message goes through both hubs
  for (const [name, from, send] of senders) {
    let ok = false
    for (let i = 0; i < 8 && !ok; i++) {
      const body = `ready ${++n}`
      await send(pat, body)
      await wait('it to show', 60000, async () => (await desk.shown(from, body)).times || null)
      ok = on(body).length === 2
      if (!ok) await sleep(5000)
    }
    p.check(`${name}: with both devices open, a message goes through both hubs`, ok)
  }
  for (const s of flags.short ? [30] : [2, 30, 150]) {
    phone.stop(); q1.stop()
    await sleep(s * 1000)
    const sent = []
    for (const [name, from, send] of senders) for (const who of [pat, quinn]) {
      const body = `${name} to ${who.id}, ${s} s after closing`, before = owedWakes()
      await send(who, body)
      sent.push([name, from, who, body])
      if (who !== pat) continue
      const more = await wait('a wake for the phone', 15000, () => owedWakes() > before || null)
      p.check(`${name}, ${s} s after phone was closed: hub B queues one wake for it`, !!more && owedWakes() === before + 1, { before, after: owedWakes() })
    }
    await sleep(15000)
    const where = Object.fromEntries(sent.map(([, , , b]) => [b, on(b)]))
    phone = world.device(flags.device, pat, 'phone'); q1 = world.device(flags.device, quinn, 'quinn')
    for (const [name, from, who, body] of sent) {
      const d = who === pat ? phone : q1
      await wait(`${d.name} to show "${body}"`, 60000, async () => (await d.shown(from, body)).times || null)
      const v = await d.shown(from, body)
      p.check(`${name}, ${s} s after ${d.name} was closed: it shows the message once when it is opened again`, v.times === 1, { times: v.times, alerts: v.alerts, on_hubs: where[body], legs: name === 'Orgtree' ? legs(body) : undefined })
      if (who === pat) p.check(`${name}, ${s} s: and the desk shows it once`, (await desk.shown(from, body)).times === 1)
    }
    // both senders see both devices again before the next one
    await sleep(20000)
  }

  if (flags.short) return p.summary()

  // ---- 2
  const scratch = path.join(rig.data, 'scratch', rig.org, 'rhea'), own = path.join(world.dir, 'files')
  fs.mkdirSync(scratch, { recursive: true }); fs.mkdirSync(own, { recursive: true })
  const make = (dir, name, bytes) => { const b = crypto.randomBytes(bytes), at = path.join(dir, name); fs.writeFileSync(at, b); return { name, path: at, sha: sha256(b) } }
  const r = await rig.tool('rhea', 'orgtree_thread', { action: 'create', peer: `@net:${pat.address}`, thread: 'plans', agent: 'rhea' })
  p.check('2: rhea makes a thread', r.ok, r.ok ? undefined : r)
  await k.ask('create_thread', { peer: pat.address, thread: 'kims' })
  await wait('the phone to have both threads', 60000, async () => (await phone.ask('threads')).length >= 2 || null)
  phone.stop()
  await sleep(100000)
  B.stop(); await sleep(3000); await B.start()
  await wait('both senders to be back on hub B', 120000, async () => ((await k.connected()).includes(B.url)
    && ((await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []).some(x => x.address === B.url && x.connected)) || null)
  // well past the time a restarted hub is given
  await sleep(330000)
  const lee = person('lee'), l = world.device(flags.device, lee, 'lee')
  await join(l, A); await join(l, B)
  await sleep(20000)
  const orgSends = async (body, files, thread) => { const x = await rig.tool('rhea', 'orgtree_message', { to: `@net:${pat.address}`, body, ...(files ? { attachments: files.map(f => f.name) } : {}), ...(thread ? { thread } : {}) }); if (!x.ok) p.check(`rhea can send "${body}"`, false, x) }
  const kimSends = (body, files, thread) => k.ask('send', { id: crypto.randomUUID(), peer: pat.address + (thread ? `/${thread}` : ''), body, ...(files ? { files: files.map(f => f.path) } : {}) })
  const cases = []
  for (const [name, from, send, dir, thread] of [['Orgtree', org, orgSends, scratch, 'plans'], ['Hubchat', kim.address, kimSends, own, 'kims']]) {
    const small = make(dir, `${name} small.bin`, 40000), large = make(dir, `${name} large.bin`, 9000000)
    for (const [what, files, th] of [['a message'], ['a message in a thread', null, thread], ['a small file', [small]], ['a 9 MB file', [large]]]) {
      const body = `${name}: ${what}, hub B restarted`
      await send(body, files, th)
      cases.push([body, th ? `${from}/${th}` : from, files])
    }
  }
  const first = 'Lee: the first message'
  await l.ask('send', { id: crypto.randomUUID(), peer: pat.address, body: first })
  cases.push([first, lee.address])
  await sleep(60000)
  phone = world.device(flags.device, pat, 'phone')
  for (const [body, chat, files] of cases) {
    await wait(`the phone to show "${body}"`, 90000, async () => (await phone.shown(chat, body)).times || null)
    const v = await phone.shown(chat, body)
    let whole
    if (files && v.id) {
      const atts = async () => (await phone.ask('message', { id: v.id }))?.attachments ?? []
      for (const a of await atts()) await phone.ask('download', { id: v.id, file: a.local_id }).catch(e => p.note(e.message))
      await wait('the file', 120000, async () => (await atts()).every(a => a.state === 'done') || null)
      const a = await atts()
      whole = a.length === files.length && a.every(x => x.state === 'done' && !!x.local_path && sha256(fs.readFileSync(x.local_path)) === files[0].sha)
    }
    p.check(`2: ${body}: the phone has it once when it is opened again`, v.times === 1 && (!files || whole), { times: v.times, alerts: v.alerts, whole, on_hubs: on(body) })
    p.check(`2: ${body}: and the desk once`, (await desk.shown(chat, body)).times === 1)
  }

  // ---- 3
  await sleep(20000)
  phone.stop(); desk.stop()
  await sleep(150000)
  const last = []
  for (const [name, from, send] of senders) { const body = `${name}: everything is closed`; await send(pat, body); last.push([name, from, body]) }
  await sleep(15000)
  phone = world.device(flags.device, pat, 'phone'); desk = world.device(flags.device, pat, 'desk')
  for (const [name, from, body] of last) for (const d of [desk, phone]) {
    await wait(`${d.name} to show "${body}"`, 60000, async () => (await d.shown(from, body)).times || null)
    p.check(`3: ${name}, with both devices closed: ${d.name} has it once when it is opened again`, (await d.shown(from, body)).times === 1, { on_hubs: on(body) })
  }

  // ---- 4
  await join(q1, B)
  await sleep(20000)
  for (const [name, from, send] of senders) {
    const body = `${name}: one device on both hubs`
    await send(quinn, body)
    await wait('it to show', 60000, async () => (await q1.shown(from, body)).times || null)
    await sleep(10000)
    p.check(`4: ${name}: one open device on both hubs: once, through one hub`, (await q1.shown(from, body)).times === 1 && on(body).length === 1, on(body))
  }
  return p.summary()
}

const sleep = ms => new Promise(r => setTimeout(r, ms))
