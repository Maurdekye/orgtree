// Proof: Antigravity ACP non-destructive cancel, grace escalation with durable stop
// record, queued Boundary::Async interrupt, and interrupt+restart on the same PID.
//   soft:   immediate interrupt sends session/cancel, ends turn cleanly, KEEPS SAME PID;
//           next turn runs on that exact PID.
//   stuck:  fixture ignoreCancel=true -> after shortened cancel grace (1.2 s), stops
//           process via stop_gracefully with durable codex-kills.log record; next turn respawns cleanly.
//   queued: orgtree_interrupt(queued:true) during an active tool waits for tool completion
//           under Boundary::Async, then cancels cleanly; same PID kept.
//   reborn: orgtree_interrupt(restart:true) cancels turn and wakes a fresh turn on the SAME PID.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-cancel.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['soft', 'stuck', 'queued', 'reborn']

export async function setup() {
  return {
    agyAcpCancelGraceMs: 1200,
    fixture: {
      org: { name: 'Antigravity ACP cancel proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 20, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-cancel')
  rig.scenario({
    agents: {
      soft: {
        turns: [
          {
            name: 'long',
            match: 'SOFT-1',
            once: true,
            steps: [{ text: 'Starting soft job.' }, { sleep_ms: 60000 }, { text: 'NEVER-SAID' }],
          },
          { name: 'after', match: 'SOFT-2', steps: [{ text: 'Still on the same warm PID.' }] },
        ],
      },
      stuck: {
        turns: [
          {
            name: 'ignore',
            match: 'STUCK-1',
            once: true,
            steps: [{ text: 'Ignoring cancel.' }, { sleep_ms: 60000 }, { text: 'NEVER-SAID' }],
          },
          { name: 'after', match: 'STUCK-2', steps: [{ text: 'Fresh process after escalation.' }] },
        ],
      },
      queued: {
        turns: [
          {
            name: 'tool-then-long',
            match: 'QUEUED-1',
            once: true,
            steps: [
              { text: 'Running active tool.' },
              { tool: 'run_command', id: 'q-tool-1', args: { CommandLine: 'echo working' }, run_ms: 2500, result: 'tool finished cleanly' },
              { sleep_ms: 60000 },
              { text: 'NEVER-AFTER-BOUNDARY' },
            ],
          },
        ],
      },
      reborn: {
        turns: [
          {
            name: 'first',
            match: 'REBORN-1',
            once: true,
            steps: [{ text: 'Working before restart.' }, { sleep_ms: 60000 }, { text: 'NEVER-SAID' }],
          },
          {
            name: 'restarted',
            match: 'orgtree_interrupt',
            steps: [{ text: 'Restarted turn ran cleanly.' }],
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

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP cancel ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const stuckDir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids.stuck}`).scratch_dir
  fs.mkdirSync(stuckDir, { recursive: true })
  fs.writeFileSync(path.join(stuckDir, 'agy-acp-fixture.json'), JSON.stringify({ ignoreCancel: true }))

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const convo = agent => rig.sql(`SELECT body FROM ot.convo WHERE agent_id = ${ids[agent]} ORDER BY seq`).map(r => r.body)
  const killLogText = () => {
    const f = path.join(rig.data, 'diagnostics', 'logs', 'codex-kills.log')
    return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
  }

  // ---- 1. soft: non-destructive session/cancel keeps PID ----
  await rig.userMail('soft', 'SOFT-1: run long job.')
  await rig.waitFor(() => log('soft', 'step').some(l => l.step?.sleep_ms), { what: 'soft mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  const softPid1 = log('soft', 'start')[0]?.pid
  const t0 = Date.now()
  const it = await rig.tool('boss', 'orgtree_interrupt', { node: 'soft' })
  const [st1] = await rig.waitTurns('soft', 1, { timeout: 15000 })
  p.check('soft: session/cancel ends turn quickly without error and emits no NEVER-SAID',
    it.ok && !st1.error && !st1.killed && Date.parse(st1.ended_at) - t0 < 5000
    && log('soft', 'cancel').length >= 1
    && !convo('soft').some(b => /NEVER-SAID/.test(b.text ?? '')),
    { ms: Date.parse(st1.ended_at) - t0, turn: st1, cancels: log('soft', 'cancel').length })

  await rig.userMail('soft', 'SOFT-2: next turn.')
  const st2 = await rig.waitTurns('soft', 2, { timeout: 20000 })
  p.check('soft: next turn runs on the EXACT SAME warm ACP PID (zero respawn)',
    !st2[1].error && log('soft', 'start').length === 1 && log('soft', 'prompt_received').at(-1)?.pid === softPid1,
    { starts: log('soft', 'start').length, pid1: softPid1, promptPids: log('soft', 'prompt_received').map(l => l.pid) })

  // ---- 2. stuck: ignored cancel escalates after grace with durable stop record ----
  await rig.userMail('stuck', 'STUCK-1: ignore cancel.')
  await rig.waitFor(() => log('stuck', 'step').some(l => l.step?.sleep_ms), { what: 'stuck mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  const stuckPid1 = log('stuck', 'start')[0]?.pid
  const itStuck = await rig.tool('boss', 'orgtree_interrupt', { node: 'stuck' })
  const [sk1] = await rig.waitTurns('stuck', 1, { timeout: 20000 })
  const kills = killLogText()
  p.check('stuck: ignored cancel escalates after grace to stop_gracefully with durable codex-kills record',
    itStuck.ok && sk1.killed === true && !sk1.error
    && /codex-(graceful-exit|force-kill).*agent stuck.*cancel grace elapsed/i.test(kills),
    { turn: sk1, killsMatched: /codex-(graceful-exit|force-kill).*stuck/i.test(kills) })

  fs.writeFileSync(path.join(stuckDir, 'agy-acp-fixture.json'), JSON.stringify({}))
  await rig.userMail('stuck', 'STUCK-2: fresh process.')
  const sk2 = await rig.waitTurns('stuck', 2, { timeout: 25000 })
  const stuckPid2 = log('stuck', 'start').at(-1)?.pid
  p.check('stuck: next turn spawns a fresh ACP process cleanly',
    !sk2[1].error && log('stuck', 'start').length === 2 && stuckPid2 !== stuckPid1,
    { error: sk2[1].error, pid1: stuckPid1, pid2: stuckPid2 })

  // ---- 3. queued: Boundary::Async waits for active tool to finish, then cancels ----
  await rig.userMail('queued', 'QUEUED-1: run tool then sleep.')
  await rig.waitFor(() => log('queued', 'step').some(l => l.step?.tool === 'run_command'), { what: 'queued active tool started', timeout: SEED_SETTLE_TIMEOUT })
  const qRes = await rig.tool('boss', 'orgtree_interrupt', { node: 'queued', queued: true })
  const [qt1] = await rig.waitTurns('queued', 1, { timeout: 20000 })
  const qTool = log('queued', 'tool_result').find(l => l.toolCallId === 'q-tool-1')
  p.check('queued: Boundary::Async lets active tool complete before cancelling turn',
    qRes.ok && !qt1.error && qTool?.is_error === false && qTool?.text === 'tool finished cleanly'
    && log('queued', 'cancel').length >= 1
    && !convo('queued').some(b => /NEVER-AFTER-BOUNDARY/.test(b.text ?? '')),
    { qRes: qRes.ok, turn: qt1, qTool, cancels: log('queued', 'cancel').length })

  // ---- 4. reborn: interrupt with restart=true runs new turn on SAME PID ----
  await rig.userMail('reborn', 'REBORN-1: start before restart.')
  await rig.waitFor(() => log('reborn', 'step').some(l => l.step?.sleep_ms), { what: 'reborn mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  const rebornPid1 = log('reborn', 'start')[0]?.pid
  const rRes = await rig.tool('boss', 'orgtree_interrupt', { node: 'reborn', restart: true })
  const rt = await rig.waitTurns('reborn', 2, { timeout: 25000 })
  p.check('reborn: interrupt(restart:true) cancels and runs fresh turn on SAME warm ACP PID',
    rRes.ok && !rt[0].error && !rt[1].error
    && log('reborn', 'start').length === 1 && log('reborn', 'prompt_received').at(-1)?.pid === rebornPid1,
    { starts: log('reborn', 'start').length, pid1: rebornPid1, turns: rt.map(t => ({ id: t.id, err: t.error })) })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|cancel|interrupt|grace/ })
  return p.summary()
}
