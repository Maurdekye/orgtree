// Proof: a text doesn't wait when its only chosen Mail hub goes silent just as it is
// handed over, with Orgtree's and Hubchat's own code (docket
// multi-hub-a-message-waits-when-its-only-chosen-h; @coordinator-opus m04b9d5b974fe).
//   hubs     A and B with HUB_MULTIHUB=1. The org and Kim each reach them through
//            their own relays (realhubs.mjs Way), so one side can lose a hub alone
//   Pat      desk and phone, both on A and B: one hub reaches him
//   cases    never  the hub doesn't get the message
//            lost   the hub takes it, its answer is lost
//            down   the hub is stopped as it is handed the message
//   each from rhea and from Kim's Hubchat to Pat, from Kim to rhea, and once in a thread:
//   there within 20 s (the apps wait 10), once, one alert, also after the silent hub got
//   its copy. Kim's are then taken back (one on another device of hers): gone from Pat's
//   devices and from both hubs. Orgtree can't take a hub message back.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-silent.mjs
//   --hub <orgtree-mailhub.exe built with multihub> --device <e2e_device.exe> --hub-pg <HUB_TEST_PG folder>

import crypto from 'node:crypto'

import { Proof } from '../proof.mjs'
import { HubWorld, person } from '../realhubs.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
let world, A, B, orgWays, kimWays

export async function setup(flags) {
  for (const k of ['hub', 'device', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'mhsilent').start()
  A = await world.hub(flags.hub, 'a', { multihub: true })
  B = await world.hub(flags.hub, 'b', { multihub: true })
  orgWays = [await world.way(A), await world.way(B)]
  kimWays = [await world.way(A), await world.way(B)]
  return { hub: flags.hub, reachHubs: orgWays.map(w => w.url),
    fixture: { org: { name: 'Two hubs' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-silent')
  try { return await proof(rig, p, flags) } finally {
    for (const h of world.hubs) p.file(`hub-${h.name}.json`, h.health)
    p.keep(rig, { agents: ['rhea'], grep: /net\.|hub|route|copy|copies/i })
    world.stop()
  }
}

async function proof(rig, p, flags) {
  const q = s => String(s).replace(/'/g, "''")
  const wait = async (what, timeout, fn, every = 250) => { try { return await rig.waitFor(fn, { what, timeout, every }) } catch (e) { p.note(e.message); return null } }
  const engineOn = () => wait('the org to be connected to both hubs', 120000, async () => {
    const t = (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []
    return orgWays.every(w => t.some(x => x.address === w.url && x.connected)) || null
  })
  const deviceOn = (d, at) => wait(`${d.name} to be connected to ${at.hub?.name ?? at.name}`, 120000, async () => (await d.connected()).includes(at.url) || null)
  const join = async (d, at) => { await d.ask('add_hub', { address: at.url }); return !!await deviceOn(d, at) }

  await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: orgWays.map(w => ({ address: w.url, enabled: true })) })
  if (!p.check('the engine connects to both hubs', !!await engineOn())) return p.summary()
  const identity = rig.one(`SELECT net->'identity' AS i FROM ot.orgs WHERE slug = '${q(rig.org)}' AND state = 'active'`).i
  const org = { address: (typeof identity === 'string' ? JSON.parse(identity) : identity).slug }
  const pat = person('pat'), kim = person('kim')
  const desk = world.device(flags.device, pat, 'pat-desk'), phone = world.device(flags.device, pat, 'pat-phone')
  const kDesk = world.device(flags.device, kim, 'kim-desk'), kLaptop = world.device(flags.device, kim, 'kim-laptop')
  const joined = [await join(desk, A), await join(desk, B), await join(phone, A), await join(phone, B), await join(kLaptop, A), await join(kLaptop, B), await join(kDesk, kimWays[0]), await join(kDesk, kimWays[1])]
  if (!p.check('Pat\'s and Kim\'s devices are on both hubs', joined.every(Boolean), joined)) return p.summary()
  const everyone = async () => {
    await engineOn()
    for (const h of [A, B]) for (const d of [desk, phone, kLaptop]) await deviceOn(d, h)
    for (const w of kimWays) await deviceOn(kDesk, w)
    await sleep(15000)
  }
  await everyone()

  const topic = 'plan', inThread = who => `${who}/${topic}`
  await kDesk.ask('create_thread', { peer: pat.address, thread: topic })
  const made = await rig.tool('rhea', 'orgtree_thread', { action: 'create', peer: `@net:${pat.address}`, thread: topic, agent: 'rhea' })
  p.check('rhea makes a thread with Pat', made.ok, made.ok ? undefined : made)
  await wait('both threads on both hubs', 90000, async () => (await desk.ask('threads')).filter(t => t.thread === topic && t.hubs.length === 2).length === 2 || null)

  const fromRhea = async (body, thread) => {
    const r = await rig.tool('rhea', 'orgtree_message', { to: `@net:${pat.address}`, body, ...(thread ? { thread } : {}) })
    if (!r.ok) p.check(`rhea can send "${body}"`, false, r)
  }
  const ids = {}
  const fromKim = to => async (body, thread) => { ids[body] = crypto.randomUUID(); await kDesk.ask('send', { id: ids[body], peer: thread ? `${to}/${thread}` : to, body }) }
  const wakes = body => rig.fakeLog('rhea').filter(l => l.kind === 'turn' && JSON.stringify(l.prompt ?? '').includes(body)).length
  const onHub = async (h, who, other, body, thread) => (await h.ok('GET', `/api/history?with=${other}&limit=200${thread ? `&thread=${thread}` : ''}`, who)).messages.some(m => m.body === body)
  /** On which hubs the message is, as Pat's devices know it. */
  const pats = async (chat, body) => { const s = {}; for (const d of [desk, phone]) s[d.name] = await d.shown(chat, body); return s }

  /** One message as the way to its hub goes quiet. */
  const gone = async (what, how, ways, send, chat, thread) => {
    // which hub it takes now
    const probe = `${what} ${how}: the one before`
    await send(probe, thread)
    await wait(`"${probe}"`, 60000, async () => Object.values(await pats(chat, probe)).every(s => s.times === 1) || null)
    await sleep(4000)
    const took = (await desk.shown(chat, probe)).hubs
    if (!p.check(`${what}, ${how}: with both hubs up one of them is enough`, took.length === 1, took)) return
    const way = ways.find(w => took[0].startsWith(w.hub.url))
    const body = `${what} ${how}: the hub goes silent`
    way.quiet(how)
    const t0 = Date.now()
    await send(body, thread)
    await wait(`"${body}"`, 90000, async () => Object.values(await pats(chat, body)).every(s => s.times > 0) || null, 200)
    const after = Date.now() - t0
    const first = await pats(chat, body)
    // `lost`: the silent hub has the message and delivers it itself, so Pat has it at once
    p.check(`${what}, ${how}: the message is there within 20 s, once, with one alert on each device`, !!way.since && after < 20000 && Object.values(first).every(s => s.times === 1 && s.alerts === 1), { after_ms: after, handed_to: way.hub.name, reached_the_moment: !!way.since, first })
    // the sender's own view, and the other hub
    const other = ways.find(w => w !== way).hub
    const stood = await wait(`hub ${other.name} to have "${body}"`, 40000, async () => (await desk.shown(chat, body)).hubs.some(u => u.startsWith(other.url)) || null)
    p.check(`${what}, ${how}: it went through the other hub while the first was silent`, !!stood, { after_ms: Date.now() - t0, hubs: (await desk.shown(chat, body)).hubs })
    await sleep(3000)
    if (how === 'down') { way.go(); await way.hub.start() } else way.go()
    const t1 = Date.now()
    const both = await wait(`both hubs to have "${body}"`, 330000, async () => Object.values(await pats(chat, body)).every(s => s.hubs.length === 2) || null, 1000)
    const late = Date.now() - t1
    await everyone()
    const end = await pats(chat, body)
    p.check(`${what}, ${how}: the hub that was silent has its copy too, and nobody notices: still once, one alert`, !!both && Object.values(end).every(s => s.times === 1 && s.alerts === 1), { copy_after_ms: late, end })
    return body
  }

  const kims = []
  for (const how of ['never', 'lost', 'down']) await gone('rhea to Pat', how, orgWays, fromRhea, org.address)
  await gone('rhea to Pat in a thread', 'never', orgWays, fromRhea, inThread(org.address), topic)
  for (const how of ['never', 'lost', 'down']) kims.push([await gone('Kim to Pat', how, kimWays, fromKim(pat.address), kim.address), kim.address])
  kims.push([await gone('Kim to Pat in a thread', 'never', kimWays, fromKim(pat.address), inThread(kim.address), topic), inThread(kim.address)])

  // ---- Kim to rhea: the org is still on both hubs
  for (const how of ['never', 'lost', 'down']) {
    const probe = `Kim to rhea ${how}: the one before`
    await fromKim(org.address)(probe)
    await wait(`rhea's turn with "${probe}"`, 60000, () => wakes(probe) || null)
    const at = rig.one(`SELECT hub FROM ot.org_inbox WHERE dir = 'in' AND body = '${q(probe)}'`).hub
    const net = (await rig.api('GET', `/api/orgs/${rig.org}`)).net.hubs.find(h => h.id === at)
    const way = kimWays[orgWays.findIndex(w => w.url === net?.address)]
    if (!p.check(`Kim to rhea, ${how}: the hub it takes is known`, !!way, { at, net })) continue
    const body = `Kim to rhea ${how}: the hub goes silent`
    way.quiet(how)
    const t0 = Date.now()
    await fromKim(org.address)(body)
    await wait(`rhea's turn with "${body}"`, 90000, () => wakes(body) || null, 200)
    const after = Date.now() - t0
    p.check(`Kim to rhea, ${how}: she is woken within 20 s`, !!way.since && after < 20000 && wakes(body) === 1, { after_ms: after, reached_the_moment: !!way.since })
    await sleep(15000)
    if (how === 'down') { way.go(); await way.hub.start() } else way.go()
    const both = await wait('both hubs to have it', 330000, async () => (await onHub(A, kim, org.address, body) && await onHub(B, kim, org.address, body)) || null, 1000)
    await everyone()
    const rows = rig.sql(`SELECT id FROM ot.org_inbox WHERE dir = 'in' AND body = '${q(body)}'`).length
    p.check(`Kim to rhea, ${how}: both hubs have it in the end, and she was woken once`, !!both && wakes(body) === 1 && rows === 1, { turns: wakes(body), rows })
  }

  // ---- taken back
  for (const [body, chat] of kims.filter(k => k[0])) {
    const by = body.includes(' lost') ? kLaptop : kDesk
    if (by === kLaptop) await wait('Kim\'s laptop to have it', 30000, async () => (await kLaptop.shown(pat.address, body)).times || null)
    const thread = chat.includes('/') ? topic : undefined
    const before = [await onHub(A, pat, kim.address, body, thread), await onHub(B, pat, kim.address, body, thread)]
    const why = await by.ask('cancel', { id: ids[body] }).then(() => null, e => e.message)
    await wait(`"${body}" to be gone`, 60000, async () => Object.values(await pats(chat, body)).every(s => s.times === 0) || null)
    await sleep(3000)
    const left = { pat: Object.values(await pats(chat, body)).map(s => s.times), before, a: await onHub(A, pat, kim.address, body, thread), b: await onHub(B, pat, kim.address, body, thread) }
    p.check(`taken back on ${by.name}: "${body}" is gone from Pat's devices and from both hubs`, !why && before.every(Boolean) && left.pat.every(n => n === 0) && !left.a && !left.b, { why, ...left })
  }

  const left = rig.sql(`SELECT i.body, l.hub, l.state, l.last_err FROM ot.net_sent_legs l JOIN ot.org_inbox i ON i.id = l.inbox_id WHERE l.state = 'queued'`)
  p.check('at the end Orgtree owes no hub a message', left.length === 0, left)
  return p.summary()
}
