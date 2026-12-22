// Proof: "Delivered" and "Read" come back for a message that went through several Mail
// hubs, as for one that went through a single hub.
//
//   hubs     A and B with HUB_MULTIHUB=1
//   Pat      Hubchat, desk on A alone, phone on B alone (Orgtree and Kim write to Pat)
//   Quinn    Hubchat, one device on A alone: the control, a single copy
//   Kim      Hubchat, on A and B
//
// The reader is the desk (hub A), then the phone (hub B). Then hub B is down while the
// message is read: on the desk, it is read at once; on the phone, when B is back.
//
//   node tools/rig/rig.mjs run tools/rig/proofs/multihub-receipts.mjs --no-ui \
//     --hub <orgtree-mailhub.exe> --device <e2e_device.exe> --hub-pg <template>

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
  const p = new Proof('multihub-receipts')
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
  const desk = world.device(flags.device, pat, 'desk'), phone = world.device(flags.device, pat, 'phone')
  const q1 = world.device(flags.device, quinn, 'quinn'), k = world.device(flags.device, kim, 'kim')
  const join = async (d, h) => { await d.ask('add_hub', { address: h.url }); return !!await wait(`${d.name} to connect to ${h.name}`, 60000, async () => (await d.connected()).includes(h.url) || null) }
  const joined = [await join(desk, A), await join(phone, B), await join(q1, A), await join(k, A), await join(k, B)]
  if (!p.check('everyone is connected', !!up && joined.every(Boolean), joined)) return p.summary()

  const row = body => rig.one(`SELECT id, state FROM ot.org_inbox WHERE dir = 'out' AND body = '${q(body)}' ORDER BY id DESC LIMIT 1`)
  const legs = body => rig.sql(`SELECT l.hub, l.state FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE i.body = '${q(body)}'`)
  const onHubs = body => Object.fromEntries([A, B].map(h => [h.name, world.sql(h, `SELECT concat_ws(' ', CASE WHEN delivered_at IS NOT NULL THEN 'delivered' END, CASE WHEN read_at IS NOT NULL THEN 'read' END) FROM mailhub.messages WHERE body = '${q(body)}'`) || 'none']))
  const mine = async (d, id) => (await d.ask('message', { id }))
  let count = 0
  const how = down => ({ other: ', with hub B down', reader: ', on hub B while B is down' }[down] ?? '')
  /** Hub B is up and everybody is on it again. */
  const back = async () => {
    if (!B.child) await B.start()
    await wait('everybody to be back on hub B', 120000, async () => ((await phone.connected()).includes(B.url) && (await k.connected()).includes(B.url)
      && ((await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []).some(x => x.address === B.url && x.connected)) || null)
  }
  const org_ = async (who, d, want, down) => {
    let body
    for (let i = 1; i <= 8; i++) {
      body = `ORG to ${who.id} ${++count}`
      const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${who.address}`, body })
      if (!r.ok) return p.check(`rhea can write to ${who.id}`, false, r)
      await wait('it to leave', 30000, () => row(body)?.state !== 'queued' || null)
      if (Math.max(1, legs(body).length) === want) break
      await sleep(5000)
    }
    p.check(`Orgtree to ${who.id}: it goes through ${want} hub${want > 1 ? 's' : ''}`, Math.max(1, legs(body).length) === want, legs(body))
    await wait('it to show', 60000, async () => (await d.shown(org, body)).times || null)
    const got = await wait('delivered', 60000, () => /delivered|read/.test(row(body)?.state) || null)
    p.check(`Orgtree to ${who.id}: it becomes delivered`, !!got, { row: row(body), hubs: onHubs(body) })
    if (down) { B.stop(); await sleep(3000) }
    await d.ask('read', { peer: org })
    if (down === 'reader') { await sleep(3000); await B.start() }
    const read = await wait('read', down ? 120000 : 60000, () => row(body)?.state === 'read' || null)
    p.check(`Orgtree to ${who.id}: and read, once ${d.name} has read it${how(down)}`, !!read, { row: row(body), hubs: onHubs(body) })
    if (down) await back()
  }
  const chat = async (to, d, want, down) => {
    let id, body
    for (let i = 1; i <= 8; i++) {
      id = crypto.randomUUID(); body = `KIM to ${to.id} ${++count}`
      await k.ask('send', { id, peer: to.address, body })
      await wait('it to leave', 30000, async () => !/queued|sending/.test((await mine(k, id)).state) || null)
      if ((await mine(k, id)).hubs.length === want) break
      await sleep(5000)
    }
    p.check(`Hubchat to ${to.id}: it goes through ${want} hub${want > 1 ? 's' : ''}`, (await mine(k, id)).hubs.length === want)
    await wait('it to show', 60000, async () => (await d.shown(kim.address, body)).times || null)
    const got = await wait('delivered', 60000, async () => /delivered|read/.test((await mine(k, id)).state) || null)
    p.check(`Hubchat to ${to.id}: it becomes delivered`, !!got, { state: (await mine(k, id)).state, hubs: onHubs(body) })
    if (down) { B.stop(); await sleep(3000) }
    await d.ask('read', { peer: kim.address })
    if (down === 'reader') { await sleep(3000); await B.start() }
    const read = await wait('read', down ? 120000 : 60000, async () => (await mine(k, id)).state === 'read' || null)
    p.check(`Hubchat to ${to.id}: and read, once ${d.name} has read it${how(down)}`, !!read, { state: (await mine(k, id)).state, hubs: onHubs(body) })
    if (down) await back()
  }
  await org_(quinn, q1, 1)
  await chat(quinn, q1, 1)
  await org_(pat, desk, 2)
  await chat(pat, desk, 2)
  await org_(pat, phone, 2)
  await chat(pat, phone, 2)
  for (const [d, down] of [[desk, 'other'], [phone, 'reader']]) { await org_(pat, d, 2, down); await chat(pat, d, 2, down) }
  return p.summary()
}

const sleep = ms => new Promise(r => setTimeout(r, ms))
