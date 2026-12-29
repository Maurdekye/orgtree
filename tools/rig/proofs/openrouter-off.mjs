// Proof: Off for OpenRouter agents, which they have only while OpenCode runs them (user 2026-12-28). The real engine, a
// stand-in OpenCode that writes down its launch settings, made-up keys, no network. That OpenRouter itself takes `none`
// was checked once with a real call (docs/rust-engine/opencode-thinking.md).
//   node tools/rig/rig.mjs run tools/rig/proofs/openrouter-off.mjs      (needs the fake CLI built from this checkout)
import fs from 'node:fs'
import path from 'node:path'

import { Proof } from '../proof.mjs'

const TIER = 'or-rig-thinker', PLAIN = 'or-rig-plain'

export async function setup() {
  return { name: 'openrouter-off', prepare: async ({ data }) => {
    const put = (file, doc) => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, JSON.stringify(doc)) }
    const model = (id, tier, reasoning) => ({ id, tier, name: id, vendor: 'rig', prompt: 1, completion: 2, context: 100000, tools: true, reasoning })
    put(path.join(data, 'openrouter', 'state.json'), { key: 'sk-or-rig-not-a-real-key-ONE111', favorites: [model('rig/thinker', TIER, true), model('rig/plain', PLAIN, false)] })
    const key = { status: 200, data: { label: 'rig', limit: 25, limit_remaining: 16, usage: 8, is_free_tier: false, total_credits: 30, total_usage: 11 } }
    for (const file of ['openrouter-key.json', 'openrouter-key@openrouter-2.json']) put(path.join(data, 'rig-home', 'rig-usage', file), key)
  } }
}

export default async function (rig) {
  const p = new Proof('openrouter-off')
  try {
    rig.scenario({ default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] } })
    await rig.waitFor(async () => (await rig.api('GET', '/api/harnesses')).harnesses?.find(h => h.id === 'opencode')?.installed, { what: 'OpenCode discovery' })
    await rig.api('PUT', '/api/openrouter/keys/openrouter-1', { harness: 'opencode' })
    await rig.api('POST', `/api/orgs/${rig.org}/settings`, { default_effort: 'high' })
    const row = name => rig.one(`SELECT id, scratch_dir, scope->>'effort' AS effort, extra->>'harness' AS harness FROM ot.agents WHERE id = ${rig.agentRow(name).id}`)
    const save = (name, effort) => rig.api('POST', `/api/orgs/${rig.org}/nodes/${name}/scope`, { effort }).then(() => ({ ok: true }), e => ({ ok: false, e: String(e) }))
    const turn = async name => { const n = rig.turns(name).filter(t => t.ended_at).length; await rig.userMail(name, 'Go on.'); await rig.waitTurns(name, n + 1) }
    const body = name => { const { max_tokens, ...rest } = JSON.parse(fs.readFileSync(path.join(row(name).scratch_dir, 'acp-observed.jsonl'), 'utf8').trim().split('\n').at(-1)).bodies[0]; return JSON.stringify(rest) }
    const offered = async () => (await rig.api('GET', `/api/orgs/${rig.org}/staffing-options`)).tiers?.find(t => t.tier === TIER)?.efforts?.join()
    const hire = (name, more = {}) => rig.op({ op: 'hire', name, parent: 'boss', tier: TIER, grant: 0, title: 'x', ...more })

    p.check('the hire form offers Off while the key runs on OpenCode', await offered() === 'none,low,medium,high,xhigh,max', await offered())
    await hire('deep')
    await turn('deep')
    p.check('nothing picked: nothing is sent, not the org default', body('deep') === '{}', body('deep'))
    const off = await save('deep', 'none')
    await turn('deep')
    p.check('Off is sent as OpenRouter documents it', off.ok && body('deep') === '{"reasoning":{"effort":"none"}}', { off, body: body('deep') })
    const same = await rig.op({ op: 'switch_model', node: 'deep', tier: TIER, model_version: 'other' }).catch(e => String(e))
    p.check('another version of the same model keeps Off', row('deep').effort === 'none' && !same?.effort_adjusted && typeof same !== 'string', { same, row: row('deep') })
    await rig.op({ op: 'switch_model', node: 'deep', tier: TIER, model_version: 'latest' })
    const hired = await hire('hired', { effort: 'none' }).then(() => true, e => String(e))
    p.check('an agent can be hired with Off', hired === true && row('hired').effort === 'none', hired)
    await hire('flat', { tier: PLAIN, effort: 'none' }).catch(() => {})
    if (row('flat')) { await turn('flat'); p.check('a model without reasoning is sent nothing', body('flat') === '{}', body('flat')) } else p.check('a model without reasoning is sent nothing', false, 'not hired')

    // its own harness changes
    await rig.op({ op: 'harness', node: 'hired', harness: 'claude-code' })
    p.check('a move to Claude Code clears Off', row('hired').effort === null, row('hired'))
    const no = await save('hired', 'none')
    p.check('and Off is refused there, other levels are not', !no.ok && (await save('hired', 'low')).ok, no)
    await rig.op({ op: 'harness', node: 'hired', harness: 'opencode' })
    p.check('a level both have stays', row('hired').effort === 'low', row('hired'))

    // it moves to a key on another harness
    await rig.api('POST', '/api/openrouter/keys', { key: 'sk-or-rig-not-a-real-key-TWO222', label: 'two' })
    await rig.api('PUT', '/api/openrouter/keys/openrouter-2', { harness: 'claude-code' })
    await hire('mover', { effort: 'none', account: 'openrouter-1' }).catch(() => {})
    await rig.op({ op: 'account', node: 'mover', account: 'openrouter-2' })
    p.check('a move to a key on Claude Code clears Off', row('mover').effort === null, row('mover'))

    // the key changes its harness
    await rig.api('PUT', '/api/openrouter/keys/openrouter-1', { harness: 'claude-code' })
    p.check('a key that moves to Claude Code clears Off on its agents', row('deep').effort === null, row('deep'))
    p.check('and the hire form no longer offers it', await offered() === 'low,medium,high,xhigh,max', await offered())
    await turn('deep')
    p.check('the agent goes on there', row('deep').harness === 'claude-code' && !rig.turns('deep').at(-1).error, { row: row('deep'), turn: rig.turns('deep').at(-1) })
    p.keep(rig, { agents: ['deep'], grep: /OpenCode|harness/ })
  } catch (e) { p.check('ran to the end', false, String(e.stack || e).slice(0, 1200)) }
  return p.summary()
}
