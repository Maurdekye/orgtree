// Proof: Antigravity ACP token accounting, cache write, long-context (>200k)
// per-call pricing bands, steering non-double-count, and 230,000 occupancy reset.
//   band:     2 calls on neon (50k low band w/ cached_write=5000 + 210k high band) ->
//             exact per-call band cost ($0.046 + $0.138 = $0.184), cache_write=5000,
//             occupancy=210000 (measured).
//   steer:    steering takeover resets turnUsage on the new prompt -> exact sum across
//             prompts with zero double-counting.
//   reset230: usage_update.used=235500 (> 230,000) triggers size_reset after turn 1,
//             closing the session ('context size (after turn)') and starting turn 2
//             in a fresh ACP session with summary/handoff.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-usage.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['band', 'steer', 'reset230']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP usage proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
    prepare: ({ dir }) => {
      const fake = path.join(dir, 'fakecli')
      fs.mkdirSync(fake, { recursive: true })
      fs.writeFileSync(path.join(fake, 'agy-models.txt'), [
        'gemini-3.8-flash-high\tGemini 3.8 Flash (High)',
        'gemini-3.8-flash-low\tGemini 3.8 Flash (Low)',
        'gemini-4-neon-high\tGemini 4 Neon (High)',
      ].join('\n') + '\n')
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-usage')
  rig.scenario({
    agents: {
      band: {
        turns: [{
          name: 'two-bands',
          match: 'USG-BAND',
          steps: [
            // Low band (<=200k) on gemini-4-neon (2.00 / 0.20 / 12.00):
            // ((10000+5000)*2.00 + 20000*0.20 + 1000*12.00)/1e6 = 0.046
            { usage: { input: 10000, cached: 20000, cached_write: 5000, output: 1000, used: 50000, size: 1048576 } },
            { text: 'Low band reply.' },
            { sleep_ms: 2000 },
            // High band (>200k) on gemini-4-neon (4.00 / 0.40 / 18.00):
            // (10000*4.00 + 200000*0.40 + 1000*18.00)/1e6 = 0.138
            { usage: { input: 10000, cached: 200000, cached_write: 0, output: 1000, used: 210000, size: 1048576 } },
            { text: 'High band reply.' },
          ],
        }],
      },
      steer: {
        turns: [
          {
            name: 'start',
            match: 'USG-STEER-1',
            once: true,
            steps: [
              { usage: { input: 1500, cached: 3000, cached_write: 200, output: 40, used: 4740, size: 1048576 } },
              { text: 'Pre-steer call.' },
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'steered',
            match: 'USG-STEER-2',
            steps: [
              { usage: { input: 800, cached: 4500, cached_write: 0, output: 60, used: 5360, size: 1048576 } },
              { text: 'Post-steer call.' },
            ],
          },
        ],
      },
      reset230: {
        turns: [
          {
            name: 'over230',
            match: 'USG-230K',
            once: true,
            steps: [
              { usage: { input: 5000, cached: 230000, cached_write: 0, output: 500, used: 235500, size: 1048576 } },
              { text: 'Over 230k context.' },
            ],
          },
          {
            name: 'fresh',
            match: 'USG-AFTER-230K',
            steps: [
              { usage: { input: 1000, cached: 0, cached_write: 0, output: 50, used: 1050, size: 1048576 } },
              { text: 'Fresh session after 230k reset.' },
            ],
          },
        ],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })
  await rig.api('POST', '/api/providers/agy-models/refresh')
  await rig.waitFor(
    async () => ((await rig.api('GET', '/api/providers')).providers ?? []).find(pr => pr.id === 'google')?.tiers?.some(t => t.tier === 'neon'),
    { what: 'synthetic conditional neon discovery', timeout: 30000 }
  )

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'neon', effort: 'low', title: `ACP usage ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const findNode = (nodes, name) => {
    for (const n of nodes ?? []) {
      if (n.id === name) return n
      const kid = findNode(n.children, name)
      if (kid) return kid
    }
    return null
  }
  const nodeOf = async name => findNode((await rig.api('GET', `/api/orgs/${rig.org}`))?.roots, name)

  // ---- 1. band: live mid-turn occupancy + per-call >200k long-context pricing + cache_write ----
  await rig.userMail('band', 'USG-BAND: two calls across 200k band.')
  let liveSnap = null
  await rig.waitFor(
    async () => {
      const n = await nodeOf('band')
      if (n?.context_live === true && n?.occupancy === 50000) {
        liveSnap = n
        return true
      }
      return rig.turns('band').some(t => t.ended_at)
    },
    { what: 'band mid-turn live occupancy (50000) or turn 1 end', timeout: SEED_SETTLE_TIMEOUT, interval: 150 }
  )
  const [b1] = await rig.waitTurns('band', 1, { timeout: SEED_SETTLE_TIMEOUT })
  p.check('band: mid-turn usage_update publishes live occupancy (50000, context_live=true) while turn is running',
    liveSnap?.context_live === true && liveSnap?.occupancy === 50000 && liveSnap?.occupancy_est === false,
    { liveSnap: liveSnap ? { occupancy: liveSnap.occupancy, est: liveSnap.occupancy_est, live: liveSnap.context_live } : null })
  const bTurn = rig.one(`SELECT * FROM ot.turns WHERE id = ${b1.id}`)
  const bAgent = rig.one(`SELECT occupancy, occupancy_est, context_window FROM ot.agents WHERE id = ${ids.band}`)
  p.check('band: exact token totals (20k in, 220k cache_read, 5k cache_write, 2k out) and per-call >200k band cost ($0.184)',
    !bTurn.error && bTurn.input_tokens === 20000 && bTurn.cache_read === 220000
    && bTurn.cache_write === 5000 && bTurn.toks === 2000
    && bTurn.cost_source === 'priced' && Math.abs(Number(bTurn.cost_usd) - 0.184) < 0.0005,
    { turn: bTurn })
  p.check('band: measured occupancy recorded from usage_update.used (210000)',
    bAgent.occupancy === 210000 && bAgent.occupancy_est === false && bAgent.context_window >= 1000000,
    bAgent)

  // ---- 2. steer: no double count across takeover ----
  await rig.userMail('steer', 'USG-STEER-1: first prompt.')
  await rig.waitFor(() => log('steer', 'step').some(l => l.step?.wait_steer_ms), { what: 'steer waiting', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('steer', 'USG-STEER-2: steered prompt.')
  const [s1] = await rig.waitTurns('steer', 1, { timeout: 25000 })
  const sTurn = rig.one(`SELECT * FROM ot.turns WHERE id = ${s1.id}`)
  const sAgent = rig.one(`SELECT occupancy, occupancy_est FROM ot.agents WHERE id = ${ids.steer}`)
  p.check('steer: steering takeover sums both prompts with zero double counting (2300 in, 7500 cr, 200 cw, 100 out, occ 5360)',
    !sTurn.error && rig.turns('steer').length === 1
    && sTurn.input_tokens === 2300 && sTurn.cache_read === 7500
    && sTurn.cache_write === 200 && sTurn.toks === 100
    && sAgent.occupancy === 5360 && sAgent.occupancy_est === false,
    { turn: sTurn, agent: sAgent })

  // ---- 3. reset230: usage_update.used >= 230,000 triggers size_reset ----
  await rig.userMail('reset230', 'USG-230K: exceed 230,000 tokens.')
  const [r1] = await rig.waitTurns('reset230', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const endedSess = await rig.waitFor(
    () => rig.sql(`SELECT session_id, end_reason FROM ot.agent_sessions WHERE agent_id = ${ids.reset230} AND end_reason = 'context size (after turn)'`)[0] ?? null,
    { what: '230k size_reset to close session', timeout: 15000 }
  )
  const rAgentMid = rig.one(`SELECT session_id, occupancy_est, extra FROM ot.agents WHERE id = ${ids.reset230}`)
  p.check('reset230: usage_update.used=235500 triggers 230,000 context size reset after turn 1',
    !r1.error && endedSess?.end_reason === 'context size (after turn)' && rAgentMid.session_id === null,
    { endedSess, rAgentMid })

  await rig.userMail('reset230', 'USG-AFTER-230K: continue in fresh session.')
  const [, r2] = await rig.waitTurns('reset230', 2, { timeout: 25000 })
  const rSid2 = rig.agentRow('reset230').session_id
  const rPrompt2 = log('reset230', 'prompt_received').find(l => /USG-AFTER-230K/.test(l.text ?? ''))
  p.check('reset230: next turn opens a fresh ACP session with compaction handoff note',
    !r2.error && rSid2 && rSid2 !== endedSess.session_id
    && /compaction threshold/i.test(rPrompt2?.text ?? ''),
    { oldSid: endedSess?.session_id, newSid: rSid2, prompt2: rPrompt2?.text?.slice(0, 260) })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|usage|size_reset|230/ })
  return p.summary()
}
