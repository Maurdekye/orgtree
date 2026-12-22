// Proof: a device that is closed when a message is sent gets it when it is opened again,
// also when it shares no Mail hub with the person's other device (found on two real
// hubs, docket try-multi-hub-delivery-on-real-hubs-this-pc-s-hu).
//
//   hubs     A and B with HUB_MULTIHUB=1, up all the time
//   Pat      Hubchat, desk on A alone, phone on B alone; the phone is closed
//   Quinn    Hubchat, one device on A alone: the control
//   Kim      Hubchat, on A and B, writes to Pat; so does Orgtree
//   The message is sent 2, 30 and 150 seconds after the phone was closed.
//
//   node tools/rig/rig.mjs run tools/rig/proofs/multihub-closed.mjs --no-ui //     --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <template>

import crypto from 'node:crypto'

import { Proof } from '../proof.mjs'
import { HubWorld, person } from '../realhubs.mjs'

let world, A, B

export async function setup(flags) {
  world = await new HubWorld(flags['hub-pg'], 'multihub').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true })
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
  const desk = world.device(flags.device, pat, 'desk')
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
  for (const s of [2, 30, 150]) {
    phone.stop(); q1.stop()
    await sleep(s * 1000)
    const sent = []
    for (const [name, from, send] of senders) for (const who of [pat, quinn]) { const body = `${name} to ${who.id}, ${s} s after closing`; await send(who, body); sent.push([name, from, who, body]) }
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
  return p.summary()
}

const sleep = ms => new Promise(r => setTimeout(r, ms))
