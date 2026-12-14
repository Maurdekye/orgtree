// Proof: Antigravity ACP native /compact (Q5 / P13) vs stream-json refusal.
//   acp: GET /compact -> supported=true; POST /compact sends /compact over ACP on the same
//        warm PID, closes compaction row 'done', delivers compacted notice, marks
//        occupancy_est/compacted_unrun=true until the next turn re-measures occupancy (4100).
//   sj:  per-seat stream-json still refuses normal compaction (supported=false, started=false).
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-compact.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['acp', 'sj']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP compact proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-compact')
  rig.scenario({
    agents: {
      acp: {
        turns: [
          {
            name: 'seed',
            match: 'CMP-1',
            once: true,
            steps: [
              { usage: { input: 2000, cached: 18000, output: 200, used: 20200, size: 1048576 } },
              { text: 'Context built up.' },
            ],
          },
          {
            name: 'after',
            match: 'CMP-AFTER',
            steps: [
              { usage: { input: 1000, cached: 3000, output: 100, used: 4100, size: 1048576 } },
              { text: 'Post-compaction turn done.' },
            ],
          },
        ],
      },
      sj: {
        turns: [
          { name: 'seed', match: 'CMP-SJ', steps: [{ text: 'Stream-json seed.' }] },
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

  await rig.op({ op: 'hire', name: 'acp', parent: 'boss', tier: 'flash', title: 'ACP compact seat' })
  await rig.op({ op: 'hire', name: 'sj', parent: 'boss', tier: 'flash', title: 'Stream-json compact refusal' })

  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const acpDir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids.acp}`).scratch_dir
  fs.mkdirSync(acpDir, { recursive: true })
  fs.writeFileSync(path.join(acpDir, 'agy-acp-fixture.json'), JSON.stringify({ compactPostUsed: 4000 }))
  rig.exec(`UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || '{"antigravity_transport":"stream-json"}'::jsonb WHERE id = ${ids.sj}`)

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)

  await Promise.all([
    rig.userMail('acp', 'CMP-1: build context.'),
    rig.userMail('sj', 'CMP-SJ: build stream-json context.'),
  ])
  const [[a1], [s1]] = await Promise.all([
    rig.waitTurns('acp', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('sj', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])
  const sid1 = rig.agentRow('acp').session_id
  const pid1 = log('acp', 'prompt_received')[0]?.pid

  // ---- 1. Capability gate: ACP supported=true, stream-json supported=false ----
  const capAcp = await rig.api('GET', `/api/orgs/${rig.org}/nodes/acp/compact`)
  const capSj = await rig.api('GET', `/api/orgs/${rig.org}/nodes/sj/compact`)
  p.check('capability: normal compaction is supported on Antigravity ACP and refused on stream-json',
    !a1.error && !s1.error && capAcp?.supported === true && capSj?.supported === false,
    { capAcp, capSj })

  const sjPost = await rig.api('POST', `/api/orgs/${rig.org}/nodes/sj/compact`)
  p.check('sj: POST /compact refuses stream-json seat (started=false)',
    sjPost?.started === false, sjPost)

  // ---- 2. Run native /compact over ACP ----
  const acpPost = await rig.api('POST', `/api/orgs/${rig.org}/nodes/acp/compact`)
  const [, a2] = await rig.waitTurns('acp', 2, { timeout: 25000 })
  const compactLog = log('acp', 'compact')
  const a2Row = rig.one(`SELECT * FROM ot.turns WHERE id = ${a2.id}`)
  const afterCmpAgent = rig.one(`SELECT session_id, occupancy, occupancy_est, compacted_unrun FROM ot.agents WHERE id = ${ids.acp}`)
  const cmpRows = rig.sql(`SELECT body FROM ot.convo WHERE agent_id = ${ids.acp} AND body->>'kind' = 'compact' ORDER BY seq`)
  p.check('acp: POST /compact executes /compact over ACP on same warm PID, records usage, and sets compacted_unrun',
    acpPost?.started === true && !a2Row.error && compactLog.length === 1 && compactLog[0].sessionId === sid1
    && log('acp', 'start').length === 1 && a2Row.input_tokens > 0
    && afterCmpAgent.session_id === sid1 && afterCmpAgent.occupancy_est === true && afterCmpAgent.compacted_unrun === true
    && cmpRows.some(r => r.body?.compact_state === 'done'),
    { acpPost, compactLog, a2Row, afterCmpAgent, cmpRows })

  // ---- 3. Next turn re-measures post-compaction occupancy cleanly on same session & PID ----
  await rig.userMail('acp', 'CMP-AFTER: next turn after compaction.')
  const [, , a3] = await rig.waitTurns('acp', 3, { timeout: 25000 })
  const finalAgent = rig.one(`SELECT session_id, occupancy, occupancy_est, compacted_unrun FROM ot.agents WHERE id = ${ids.acp}`)
  const prompts = log('acp', 'prompt_received').filter(l => !l.active_turn)
  p.check('acp: post-compaction turn re-measures occupancy (4100) on exact same session and warm ACP PID',
    !a3.error && log('acp', 'start').length === 1
    && prompts.every(x => x.pid === pid1)
    && finalAgent.session_id === sid1 && finalAgent.occupancy === 4100
    && finalAgent.occupancy_est === false && finalAgent.compacted_unrun === false,
    { starts: log('acp', 'start').length, pids: prompts.map(x => x.pid), finalAgent })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|compact/ })
  return p.summary()
}
