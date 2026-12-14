// Proof: Antigravity ACP live thinking, ordering, verbose-log secrecy canary,
// large available_commands_update drop, and 512-chunk burst backpressure.
//   think: two interleaved thought + answer blocks keyed by messageId, plus 3x15KB
//          available_commands_update and _meta.antigravity.tier canary.
//          Asserts collated 1-row-per-block thinking, strict thinking-before-answer
//          sequence order, and ZERO canary leaks in verbose engine logs.
//   burst: 512 agent_message_chunk updates in one tight burst complete without
//          tripping the transport QUEUE stall guard.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-thinking.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['think', 'burst']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP thinking proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}
const CANARIES = {
  thought1: 'THOUGHT_CANARY_9911_PRIVATE',
  thought2: 'THOUGHT_CANARY_9922_PRIVATE',
  answer1: 'ANSWER_CANARY_7722_PRIVATE',
  tier: 'TIER_CANARY_8812_SECRET',
  cmd: 'USER_SKILL_DESC_DO_NOT_LOG',
}

export default async function (rig) {
  const p = new Proof('agy-acp-thinking')
  rig.scenario({
    agents: {
      think: {
        turns: [{
          name: 'interleaved',
          match: 'THK-START',
          steps: [
            { thought: `First block ${CANARIES.thought1} reasoning.`, message_id: 'step-thk-1', chunk: 12 },
            { text: `First reply ${CANARIES.answer1}.`, message_id: 'step-ans-1', chunk: 10 },
            { thought: `Second block ${CANARIES.thought2} reasoning.`, message_id: 'step-thk-2', chunk: 12 },
            { text: 'Second final reply.', message_id: 'step-ans-2' },
          ],
        }],
      },
      burst: {
        turns: [{
          name: 'burst512',
          match: 'THK-BURST',
          steps: [
            { burst: 512, prefix: 'b-', message_id: 'step-burst-1' },
            { text: 'Burst completed cleanly.', message_id: 'step-burst-2' },
          ],
        }],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP thinking ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const thinkDir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids.think}`).scratch_dir
  fs.mkdirSync(thinkDir, { recursive: true })
  fs.writeFileSync(path.join(thinkDir, 'agy-acp-fixture.json'), JSON.stringify({
    tierCanary: CANARIES.tier,
    largeCommands: true,
  }))

  await Promise.all([
    rig.userMail('think', 'THK-START: think then answer twice.'),
    rig.userMail('burst', 'THK-BURST: emit 512 chunks.'),
  ])
  const [[t1], [b1]] = await Promise.all([
    rig.waitTurns('think', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('burst', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  // ---- 1. think: collated rows & strict ordering ----
  const rows = rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${ids.think} ORDER BY seq`)
  const thkRows = rows.filter(r => r.body?.role === 'assistant' && typeof r.body?.thinking === 'string' && r.body.thinking.length > 0)
  const ansRows = rows.filter(r => r.body?.role === 'assistant' && typeof r.body?.text === 'string' && r.body.text.length > 0)
  p.check('think: turn completes cleanly with 3x15KB available_commands_update and produces 2 collated thinking rows + 2 assistant rows',
    !t1.error && thkRows.length === 2 && ansRows.length === 2
    && thkRows[0].body.thinking.includes(CANARIES.thought1) && thkRows[1].body.thinking.includes(CANARIES.thought2)
    && ansRows[0].body.text.includes(CANARIES.answer1) && ansRows[1].body.text.includes('Second final reply.'),
    { error: t1.error, thk: thkRows.map(r => ({ seq: r.seq, len: r.body.thinking?.length })), ans: ansRows.map(r => ({ seq: r.seq, text: r.body.text })) })

  p.check('think: strict transcript ordering thinking-1 < answer-1 < thinking-2 < answer-2',
    thkRows.length === 2 && ansRows.length === 2
    && thkRows[0].seq < ansRows[0].seq && ansRows[0].seq < thkRows[1].seq && thkRows[1].seq < ansRows[1].seq,
    { seqs: [thkRows[0]?.seq, ansRows[0]?.seq, thkRows[1]?.seq, ansRows[1]?.seq] })

  // ---- 2. verbose-log secrecy canary ----
  const logFiles = rig.engineLogFiles()
  const logText = logFiles.map(f => fs.readFileSync(f, 'utf8')).join('\n')
  const leaks = Object.entries(CANARIES).filter(([, needle]) => logText.includes(needle)).map(([k]) => k)
  p.check('think: verbose engine logs contain ZERO thought, answer, tier, or command-description canaries',
    logFiles.length > 0 && leaks.length === 0,
    { logFiles: logFiles.length, logBytes: logText.length, leaks })

  // ---- 3. 512-chunk burst backpressure ----
  const bRows = rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${ids.burst} ORDER BY seq`)
  const bText = bRows.filter(r => r.body?.role === 'assistant').map(r => r.body.text ?? '').join('\n')
  p.check('burst: 512-chunk agent_message_chunk burst completes without error or consumer stall',
    !b1.error && bText.includes('b-0 ') && bText.includes('b-511 ') && bText.includes('Burst completed cleanly.'),
    { error: b1.error, rows: bRows.length, len: bText.length })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|thought|burst|stall|QUEUE/ })
  return p.summary()
}
