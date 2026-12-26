// Proof: a debug engine takes an agent's feed calls on the default 2 MiB worker
// stack, with a real Mail hub. At 4.18.0 the org's first `orgtree_feed
// action=subscribe` ended it ("thread 'engine' has overflowed its stack", exit
// 0xC00000FD): tools::feed::run awaited its nine actions inline. The sizes call by
// call are in the engine's own test (tools/feed/stack_tests.rs); this one adds what
// stands above the call: the rig's tool route and an agent's own MCP call. See
// docs/rust-engine/tool-cards.md#stack-safety.
// Run with RUST_MIN_STACK unset, against a debug engine:
//   node tools/rig/rig.mjs run tools/rig/proofs/debug-stack-feeds.mjs
//   --hub <orgtree-mailhub.exe> --hub-pg <HUB_TEST_PG folder>
import { randomUUID } from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

import { Proof } from '../proof.mjs'
import { HubWorld, person } from '../realhubs.mjs'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'

let world, hub

export async function setup(flags) {
  for (const k of ['hub', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'stackfeeds').start()
  hub = await world.hub(flags.hub, 'a', { multihub: true })
  return { reachHubs: [hub.url], fixture: { org: { name: 'Feed stack' }, agents: [
    { name: 'boss', tier: 'haiku', grant: 100 },
    { name: 'cleo', tier: 'haiku', grant: 0, parent: 'boss' },
  ] } }
}

export default async function (rig) {
  const p = new Proof('debug-stack-feeds')
  // the engine's stderr, where a stack overflow is reported, goes to keeper.log
  const stderr = () => { try { return fs.readFileSync(path.join(rig.dir, 'keeper.log'), 'utf8') } catch { return '' } }
  const overflowed = () => /overflowed its stack/.test(stderr())
  try {
    p.check('the engine has the default stack: RUST_MIN_STACK is not set', !process.env.RUST_MIN_STACK, process.env.RUST_MIN_STACK ?? null)
    rig.scenario({ default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] } })
    await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, { what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT })
    await rig.api('POST', `/api/orgs/${rig.org}/settings`, { net_hubs: [{ address: hub.url, enabled: true }] })
    await rig.waitFor(async () => (await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs?.some(h => h.address === hub.url && h.connected), { what: 'the org on the hub', timeout: 60000 })
    const kim = person('kim')
    await hub.call('POST', '/api/register', kim, { slug: kim.address, org_name: 'kim', username: 'kim' })
    const { hub_id } = hub.health
    for (const feed_id of ['builds', 'notes', 'news']) {
      await hub.ok('POST', '/api/feeds/send', kim, { hub_id, feed_id, op: `op${randomUUID().slice(0, 12)}`, body: `First post in ${feed_id}`, create_if_missing: true })
    }
    const at = slug => `@feed:${hub_id.replace(/-/g, '').slice(0, 8)}/${slug}`
    for (const [who, tool, args] of [
      ['boss', 'orgtree_feed', { action: 'subscribe', feed: at('builds') }],
      ['boss', 'orgtree_feed', { action: 'read', feed: at('builds') }],
      ['boss', 'orgtree_message', { to: at('builds'), body: 'Hello from boss.' }],
      ['boss', 'orgtree_feed', { action: 'unsubscribe', feed: at('builds') }],
      ['boss', 'orgtree_thread', { action: 'create', feed: at('notes'), agent: 'cleo' }],
      ['cleo', 'orgtree_feed', { action: 'read', feed: at('notes') }],
      ['boss', 'orgtree_thread', { action: 'close', feed: at('notes'), agent: 'cleo' }],
    ]) {
      const r = overflowed() ? null : await rig.tool(who, tool, args).catch(e => ({ ok: false, text: String(e) }))
      p.check(`${who}: ${tool} ${args.action ?? 'to a feed'} completes`, r?.ok && !overflowed(), String(r?.text ?? 'not run: the engine is gone').slice(0, 300))
    }
    // the same first subscribe from the agent's own CLI
    if (!overflowed()) {
      rig.scenario({ default: { turns: [
        { match: ['follow the news'], steps: [{ tool: 'orgtree_feed', id: 'toolu_stack_feed', args: { action: 'subscribe', feed: at('news') } }, { text: 'Done.' }] },
        { name: 'default', steps: [{ text: 'OK.' }] },
      ] } })
      await rig.userMail('boss', 'follow the news')
      const on = () => rig.one("SELECT o.state FROM ot.hub_feed_org_subs o JOIN ot.hub_feeds f ON f.id = o.feed_id WHERE f.slug = 'news'")?.state
      const seen = await rig.waitFor(() => overflowed() ? 'overflow' : on() === 'on' ? 'on' : null, { what: "boss's own subscribe", timeout: 90000 }).catch(e => String(e))
      p.check("an agent's own MCP call subscribes to a feed", seen === 'on', seen)
    }
    p.check('the engine never overflowed its stack', !overflowed(), stderr().split(/\r?\n/).filter(l => /overflowed|engine exited/.test(l)).slice(-3))
    p.keep(rig, { agents: ['boss', 'cleo'], grep: /overflowed|feeds:/ })
  } catch (e) {
    p.check('ran to the end', false, String(e.stack || e).slice(0, 1500))
  } finally {
    world.stop()
  }
  return p.summary()
}
