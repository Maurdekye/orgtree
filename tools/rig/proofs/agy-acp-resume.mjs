// Proof: Antigravity ACP session resume, session/load fallback (replay suppressed),
// lost-session handoff note, bidirectional stream-json <-> ACP continuity (Result 7),
// and strict session/list + authenticate non-invocation.
//   res:   session/resume keeps same session_id, suppresses resumeReplayCanary, re-selects model & effort.
//   load:  session/resume fails -> falls back to session/load keeping same session_id, suppresses
//          LOAD_REPLAY_MUST_NOT_APPEAR, re-selects model & effort.
//   lost:  both session/resume and session/load fail -> opens fresh session/new WITH handoff note.
//   cross: stream-json creates conversation -> switch to ACP resumes same ID via session/resume ->
//          switch back to stream-json resumes same ID via --conversation.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-resume.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['res', 'load', 'lost', 'cross']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP resume proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-resume')
  rig.scenario({
    agents: {
      res: {
        turns: [
          { name: 't1', match: 'RES-1', once: true, steps: [{ text: 'Res turn 1.' }] },
          { name: 't2', match: 'RES-2', steps: [{ text: 'Res turn 2.' }] },
        ],
      },
      load: {
        turns: [
          { name: 't1', match: 'LOAD-1', once: true, steps: [{ text: 'Load turn 1.' }] },
          { name: 't2', match: 'LOAD-2', steps: [{ text: 'Load turn 2.' }] },
        ],
      },
      lost: {
        turns: [
          { name: 't1', match: 'LOST-1', once: true, steps: [{ text: 'Lost turn 1.' }] },
          { name: 't2', match: 'LOST-2', steps: [{ text: 'Lost turn 2.' }] },
        ],
      },
      cross: {
        turns: [
          { name: 't1', match: 'CROSS-1', once: true, steps: [{ text: 'Cross print turn 1.' }] },
          { name: 't2', match: 'CROSS-2', once: true, steps: [{ text: 'Cross ACP turn 2.' }] },
          { name: 't3', match: 'CROSS-3', steps: [{ text: 'Cross print turn 3.' }] },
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

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', effort: 'low', title: `ACP resume ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const setFixture = (name, obj) => {
    const dir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids[name]}`).scratch_dir
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const convoText = agent =>
    rig.sql(`SELECT body FROM ot.convo WHERE agent_id = ${ids[agent]} ORDER BY seq`)
      .map(r => r.body?.text ?? '').join('\n')

  // Keep cross on stream-json for Turn 1.
  rig.exec(`UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || '{"antigravity_transport":"stream-json"}'::jsonb WHERE id = ${ids.cross}`)

  // ---- Turn 1 for all four seats ----
  await Promise.all([
    rig.userMail('res', 'RES-1: seed session.'),
    rig.userMail('load', 'LOAD-1: seed session.'),
    rig.userMail('lost', 'LOST-1: seed session.'),
    rig.userMail('cross', 'CROSS-1: seed stream-json session.'),
  ])
  const [[r1], [l1], [x1], [c1]] = await Promise.all([
    rig.waitTurns('res', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('load', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('lost', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('cross', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])
  const sidRes1 = rig.agentRow('res').session_id
  const sidLoad1 = rig.agentRow('load').session_id
  const sidLost1 = rig.agentRow('lost').session_id
  const sidCross1 = rig.agentRow('cross').session_id

  // Configure per-seat fixtures for the restart round.
  setFixture('res', { resumeReplayCanary: true })
  setFixture('load', { resumeFail: true })
  setFixture('lost', { resumeFail: true, loadFail: true })
  // Switch cross to ACP for Turn 2 (resuming the stream-json conversation ID).
  rig.exec(`UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || '{"antigravity_transport":"acp"}'::jsonb WHERE id = ${ids.cross}`)

  await rig.restart()

  await Promise.all([
    rig.userMail('res', 'RES-2: resume with replay canary.'),
    rig.userMail('load', 'LOAD-2: fallback to session/load.'),
    rig.userMail('lost', 'LOST-2: lost session -> new + handoff.'),
    rig.userMail('cross', 'CROSS-2: ACP resumes stream-json conversation.'),
  ])
  const [rTurns, lTurns, xTurns, cTurns2] = await Promise.all([
    rig.waitTurns('res', 2, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('load', 2, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('lost', 2, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('cross', 2, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  // ---- 1. res: session/resume keeps ID, suppresses replay canary, re-selects model & effort ----
  const resRevs = log('res', 'recv').map(l => l.line?.method)
  const resPrompt2 = log('res', 'prompt_received').find(l => /RES-2/.test(l.text ?? ''))
  p.check('res: session/resume keeps session_id, re-selects flash/low, and suppresses replay canary',
    !r1.error && !rTurns[1].error && rig.agentRow('res').session_id === sidRes1
    && resRevs.includes('session/resume') && !resRevs.includes('session/load')
    && resPrompt2?.model === 'gemini-3.8-flash' && resPrompt2?.effort === 'low'
    && !convoText('res').includes('RESUME_REPLAY_MUST_NOT_APPEAR'),
    { sid1: sidRes1, sid2: rig.agentRow('res').session_id, methods: resRevs.filter(m => m?.startsWith('session/')), prompt2: { model: resPrompt2?.model, effort: resPrompt2?.effort } })

  // ---- 2. load: session/resume fails -> session/load keeps ID and suppresses replay ----
  const loadRevs = log('load', 'recv').map(l => l.line?.method)
  const loadPrompt2 = log('load', 'prompt_received').find(l => /LOAD-2/.test(l.text ?? ''))
  p.check('load: session/resume failure falls back to session/load keeping session_id, suppresses replay, and re-selects flash/low',
    !l1.error && !lTurns[1].error && rig.agentRow('load').session_id === sidLoad1
    && loadRevs.includes('session/resume') && loadRevs.includes('session/load')
    && loadPrompt2?.model === 'gemini-3.8-flash' && loadPrompt2?.effort === 'low'
    && !convoText('load').includes('LOAD_REPLAY_MUST_NOT_APPEAR'),
    { sid1: sidLoad1, sid2: rig.agentRow('load').session_id, methods: loadRevs.filter(m => m?.startsWith('session/')) })

  // ---- 3. lost: resume + load fail -> fresh session/new WITH handoff note ----
  const lostRevs = log('lost', 'recv').map(l => l.line?.method)
  const lostPrompt2 = log('lost', 'prompt_received').find(l => /LOST-2/.test(l.text ?? ''))
  const sidLost2 = rig.agentRow('lost').session_id
  p.check('lost: when both resume and load fail, opens fresh session/new with handoff note',
    !x1.error && !xTurns[1].error && sidLost2 && sidLost2 !== sidLost1
    && lostRevs.includes('session/resume') && lostRevs.includes('session/load')
    && /could not be resumed/i.test(lostPrompt2?.text ?? ''),
    { sid1: sidLost1, sid2: sidLost2, prompt2: lostPrompt2?.text?.slice(0, 260) })

  // ---- 4. cross: stream-json -> ACP -> stream-json preserves exact conversation ID ----
  const sidCross2 = rig.agentRow('cross').session_id
  const crossResumeCall = log('cross', 'recv').find(l => l.line?.method === 'session/resume')
  p.check('cross: switching stream-json -> ACP resumes the exact stream-json conversation via session/resume',
    !c1.error && !cTurns2[1].error && sidCross1 && sidCross2 === sidCross1
    && crossResumeCall?.line?.params?.sessionId === sidCross1,
    { sid1: sidCross1, sid2: sidCross2, resumeSid: crossResumeCall?.line?.params?.sessionId })

  // Switch cross back to stream-json and verify Turn 3 resumes the same ID via --conversation.
  await rig.api('POST', `/api/orgs/${rig.org}/nodes/cross/process`, { action: 'stop' })
  rig.exec(`UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || '{"antigravity_transport":"stream-json"}'::jsonb WHERE id = ${ids.cross}`)
  await rig.userMail('cross', 'CROSS-3: stream-json resumes ACP session.')
  const cTurns3 = await rig.waitTurns('cross', 3, { timeout: 30000 })
  const crossSjResume = log('cross', 'start').find(s => s.mode === 'agy' && s.resumed === true)
  p.check('cross: switching ACP -> stream-json resumes the exact same conversation via --conversation',
    !cTurns3[2].error && rig.agentRow('cross').session_id === sidCross1
    && crossSjResume?.conversation === sidCross1,
    { sid1: sidCross1, sid3: rig.agentRow('cross').session_id, sjResume: crossSjResume })

  // ---- 5. Global invariant: session/list and authenticate NEVER called ----
  const listCalls = AGENTS.flatMap(a => log(a, 'session_list_called'))
  const authCalls = AGENTS.flatMap(a => log(a, 'authenticate_called'))
  p.check('session/list and authenticate are NEVER called on any agent',
    listCalls.length === 0 && authCalls.length === 0,
    { listCalls: listCalls.length, authCalls: authCalls.length })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|resume|load|handoff/ })
  return p.summary()
}
