// Proof: Antigravity ACP recovery — hung-tool ceiling (1 auto-resume, repeat stops
// with stall report), INVALID_ARGUMENT 400 (1 auto-resume), soft trailing end,
// background work holding prompt open (Result 8), and unsolicited post-turn updates.
//   hang1:   read_file hangs past 4 s ceiling -> stops with "stuck in tool read_file",
//            auto-resumes ONCE -> Turn 2 succeeds with ZERO stall report to boss.
//   hang2:   read_file hangs -> auto-resumes -> write_file ALSO hangs -> stops after 2nd
//            hang (no 3rd turn) and reports stall to boss naming write_file.
//   err400:  INVALID_ARGUMENT (400) error -> auto-resumes ONCE -> Turn 2 succeeds cleanly.
//   softend: orgtree_status(done) + final text + trailing stream interruption -> soft-ends
//            with error=null and ZERO stall report to boss.
//   bgwork:  background_ms holds prompt open until final_text finishes cleanly; then late
//            unsolicited_after_ms update emits a single runtime.agy_acp_unsolicited notice.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-recovery.mjs

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['hang1', 'hang2', 'err400', 'softend', 'bgwork']

export async function setup() {
  return {
    agyToolCeilingS: 4,
    fixture: {
      org: { name: 'Antigravity ACP recovery proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-recovery')
  rig.scenario({
    agents: {
      hang1: {
        turns: [
          {
            name: 'stuck',
            match: 'REC-HANG1',
            once: true,
            steps: [
              { text: 'Reading file.' },
              { tool: 'read_file', args: { Path: 'stuck.txt' }, hang: true },
            ],
          },
          {
            name: 'resumed',
            match: 'stuck in tool',
            steps: [{ text: 'Recovered cleanly from read_file hang.' }],
          },
        ],
      },
      hang2: {
        turns: [
          {
            name: 'stuck1',
            match: 'REC-HANG2',
            once: true,
            steps: [
              { tool: 'read_file', args: { Path: 'a.txt' }, hang: true },
            ],
          },
          {
            name: 'stuck2',
            match: 'stuck in tool',
            once: true,
            steps: [
              { tool: 'write_file', args: { Path: 'b.txt', Content: 'x' }, hang: true },
            ],
          },
          { name: 'never', steps: [{ text: 'NEVER-3RD-ATTEMPT' }] },
        ],
      },
      err400: {
        turns: [
          {
            name: 'boom400',
            match: 'REC-400',
            once: true,
            steps: [
              { text: 'Working before 400.' },
              { error: 'API error 400 INVALID_ARGUMENT: malformed turn payload' },
            ],
          },
          {
            name: 'resumed400',
            match: 'INVALID_ARGUMENT',
            steps: [{ text: 'Recovered cleanly after 400.' }],
          },
        ],
      },
      softend: {
        turns: [{
          name: 'soft',
          match: 'REC-SOFT',
          steps: [
            { tool: 'call_mcp_tool', args: { ServerName: 'orgtree', ToolName: 'orgtree_status', Arguments: { status: 'done', summary: 'All finished.' } } },
            { text: 'All finished cleanly before stream blip.' },
            { error: 'The stream was interrupted. Please continue the task you were working on.' },
          ],
        }],
      },
      bgwork: {
        turns: [{
          name: 'bg',
          match: 'REC-BG',
          steps: [
            { background_ms: 800, command: 'echo bg-acp', initial_text: 'Launched background work.', final_text: 'Background work completed cleanly.' },
            { unsolicited_after_ms: 400, unsolicited_text: 'Late post-turn unsolicited chunk.' },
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
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP recovery ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const bossId = rig.agentRow('boss').id
  const stallReportsFor = name =>
    rig.sql(`SELECT id, body, ev FROM ot.mail WHERE recipient_agent_id = ${bossId} AND ev->>'variant' = 'runtime.report_stalled' AND ev->>'report' = '${name}'`)
  const convo = agent => rig.sql(`SELECT body FROM ot.convo WHERE agent_id = ${ids[agent]} ORDER BY seq`).map(r => r.body)

  // Fire all 5 cases in parallel so 4 s hang ceilings overlap.
  await Promise.all([
    rig.userMail('hang1', 'REC-HANG1: trigger single read_file hang.'),
    rig.userMail('hang2', 'REC-HANG2: trigger double hang.'),
    rig.userMail('err400', 'REC-400: trigger INVALID_ARGUMENT 400.'),
    rig.userMail('softend', 'REC-SOFT: finish cleanly then stream blip.'),
    rig.userMail('bgwork', 'REC-BG: background work + late unsolicited update.'),
  ])

  const [h1Turns, h2Turns, e4Turns, [s1], [bg1]] = await Promise.all([
    rig.waitTurns('hang1', 2, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('hang2', 2, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('err400', 2, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('softend', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('bgwork', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  // Wait briefly to confirm hang2 does NOT spawn a 3rd turn and bgwork's late unsolicited notice lands.
  const unsolicited = await rig.waitFor(
    () => rig.sql(`SELECT id, body, ev FROM ot.mail WHERE ev->>'variant' = 'runtime.agy_acp_unsolicited' AND ev->>'node' = 'bgwork'`)[0] ?? null,
    { what: 'bgwork unsolicited update notice', timeout: 10000 }
  )
  await new Promise(r => setTimeout(r, 1200))

  // ---- 1. hang1 ----
  p.check('hang1: read_file hang past 4 s ceiling stops naming read_file and auto-resumes ONCE cleanly with zero stall report',
    /stuck in tool read_file since /i.test(h1Turns[0].error ?? '') && !h1Turns[1].error
    && stallReportsFor('hang1').length === 0
    && convo('hang1').some(b => b.role === 'assistant' && /Recovered cleanly from read_file hang/.test(b.text ?? '')),
    { t0Err: h1Turns[0].error, t1Err: h1Turns[1].error, stalls: stallReportsFor('hang1').length })

  // ---- 2. hang2 ----
  const h2Stalls = stallReportsFor('hang2')
  p.check('hang2: repeat hang stops after 2 turns (no 3rd attempt) and reports stall to boss naming write_file',
    rig.turns('hang2').length === 2 && /stuck in tool write_file since /i.test(h2Turns[1].error ?? '')
    && h2Stalls.length >= 1 && /stuck in tool write_file/i.test(JSON.stringify(h2Stalls[0])),
    { turns: rig.turns('hang2').length, t1Err: h2Turns[1].error, stalls: h2Stalls })

  // ---- 3. err400 ----
  p.check('err400: INVALID_ARGUMENT (400) auto-resumes ONCE cleanly on ACP',
    /INVALID_ARGUMENT/i.test(e4Turns[0].error ?? '') && !e4Turns[1].error
    && stallReportsFor('err400').length === 0
    && convo('err400').some(b => b.role === 'assistant' && /Recovered cleanly after 400/.test(b.text ?? '')),
    { t0Err: e4Turns[0].error, t1Err: e4Turns[1].error, stalls: stallReportsFor('err400').length })

  // ---- 4. softend ----
  p.check('softend: trailing stream error after orgtree_status(done) + final text soft-ends without error or stall report',
    !s1.error && stallReportsFor('softend').length === 0
    && convo('softend').some(b => b.role === 'assistant' && /All finished cleanly/.test(b.text ?? ''))
    && convo('softend').some(b => b.role === 'system' && /stream was interrupted|soft|already finished/i.test(b.text ?? '')),
    { error: s1.error, stalls: stallReportsFor('softend').length, sysRows: convo('softend').filter(b => b.role === 'system') })

  // ---- 5. bgwork ----
  p.check('bgwork: prompt stays open through background work (Result 8) and late unsolicited post-turn update emits notice',
    !bg1.error && convo('bgwork').some(b => b.role === 'assistant' && /Background command finished/.test(b.text ?? ''))
    && unsolicited?.ev?.variant === 'runtime.agy_acp_unsolicited',
    { error: bg1.error, unsolicited })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|stuck|400|soft|unsolicited/ })
  return p.summary()
}
