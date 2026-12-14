// Proof: Antigravity ACP in-session effort switching (Result 6 / P7).
//   idle:     idle effort change applied in place via session/set_config_option with delivery="sent"
//             and NO PID change on the next turn.
//   mid:      mid-turn effort change sent immediately via session/set_config_option with
//             delivery="next_turn"; running turn stays at old level and next turn runs at the new
//             level on the exact same warm ACP PID.
//   unlisted: saving a level omitted from configOptions returns delivery="next_turn" with the reason,
//             never invents the unlisted level, and falls back to stream-json on the next turn.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-effort.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['idle', 'mid', 'unlisted']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP effort proof' },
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
  const p = new Proof('agy-acp-effort')
  rig.scenario({
    agents: {
      idle: {
        turns: [
          { name: 't1', match: 'EFF-IDLE-1', once: true, steps: [{ text: 'Idle turn 1.' }] },
          { name: 't2', match: 'EFF-IDLE-2', steps: [{ text: 'Idle turn 2.' }] },
        ],
      },
      mid: {
        turns: [
          {
            name: 't1',
            match: 'EFF-MID-1',
            once: true,
            steps: [
              { text: 'Working at low.' },
              { sleep_ms: 2500 },
              { text: 'Turn 1 done at low.' },
            ],
          },
          { name: 't2', match: 'EFF-MID-2', steps: [{ text: 'Turn 2 at high.' }] },
        ],
      },
      unlisted: {
        turns: [
          { name: 't1', match: 'EFF-UNL-1', once: true, steps: [{ text: 'Unlisted turn 1 on ACP.' }] },
          { name: 't2', match: 'EFF-UNL-2', steps: [{ text: 'Unlisted turn 2 on stream-json.' }] },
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
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'neon', effort: 'low', title: `ACP effort ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const scratchOf = name => rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids[name]}`).scratch_dir
  const setFixture = (name, obj) => {
    const dir = scratchOf(name)
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  // Omit xhigh from neon's offered thought_level options for the unlisted-level fallback test.
  setFixture('unlisted', { offeredLevels: { 'gemini-4-neon': ['low', 'medium', 'high'] } })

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

  // ---- 1. idle: in-place effort switch with zero PID change ----
  await rig.userMail('idle', 'EFF-IDLE-1: start warm ACP at low.')
  const [i1] = await rig.waitTurns('idle', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const iPid1 = log('idle', 'prompt_received')[0]?.pid
  const iSave = await rig.api('POST', `/api/orgs/${rig.org}/nodes/idle/scope`, { effort: 'medium' })
  p.check('idle: saving medium on idle ACP returns delivery=sent and sends set_config_option',
    !i1.error && iSave?.effort_delivery?.delivery === 'sent' && iSave?.effort_delivery?.effort === 'medium'
    && log('idle', 'config_option').some(c => c.configId === 'thought_level' && c.value === 'medium' && c.turn_running === false),
    { iSave, configs: log('idle', 'config_option') })

  await rig.userMail('idle', 'EFF-IDLE-2: run at medium on same PID.')
  const [, i2] = await rig.waitTurns('idle', 2, { timeout: 25000 })
  const iPrompts = log('idle', 'prompt_received').filter(l => !l.active_turn)
  p.check('idle: next turn runs at medium on the EXACT SAME warm ACP PID',
    !i2.error && log('idle', 'start').length === 1 && iPrompts.length === 2
    && iPrompts[0].effort === 'low' && iPrompts[1].effort === 'medium' && iPrompts[1].pid === iPid1,
    { starts: log('idle', 'start').length, prompts: iPrompts.map(x => ({ pid: x.pid, effort: x.effort })) })

  // ---- 2. mid: effort change during a running turn ----
  await rig.userMail('mid', 'EFF-MID-1: start long turn at low.')
  await rig.waitFor(() => log('mid', 'step').some(l => l.step?.sleep_ms), { what: 'mid sleeping mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  const mSave = await rig.api('POST', `/api/orgs/${rig.org}/nodes/mid/scope`, { effort: 'high' })
  const mCfg = log('mid', 'config_option').find(c => c.configId === 'thought_level' && c.value === 'high')
  p.check('mid: mid-turn effort change returns delivery=next_turn, is sent at once, and keeps running turn at low',
    mSave?.effort_delivery?.delivery === 'next_turn' && mSave?.effort_delivery?.effort === 'high'
    && mCfg?.turn_running === true && mCfg?.active_effort === 'low' && mCfg?.configured_effort === 'high',
    { mSave, mCfg })

  const [m1] = await rig.waitTurns('mid', 1, { timeout: 25000 })
  await rig.userMail('mid', 'EFF-MID-2: next turn picks up high on same PID.')
  const [, m2] = await rig.waitTurns('mid', 2, { timeout: 25000 })
  const mPrompts = log('mid', 'prompt_received').filter(l => !l.active_turn)
  p.check('mid: next turn runs at high on the EXACT SAME warm ACP PID (zero respawn)',
    !m1.error && !m2.error && log('mid', 'start').length === 1 && mPrompts.length === 2
    && mPrompts[0].effort === 'low' && mPrompts[1].effort === 'high' && mPrompts[1].pid === mPrompts[0].pid,
    { starts: log('mid', 'start').length, prompts: mPrompts.map(x => ({ pid: x.pid, effort: x.effort })) })

  // ---- 3. unlisted: omitted effort level falls back to stream-json with reason ----
  await rig.userMail('unlisted', 'EFF-UNL-1: warm ACP at low.')
  const [u1] = await rig.waitTurns('unlisted', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const uSave = await rig.api('POST', `/api/orgs/${rig.org}/nodes/unlisted/scope`, { effort: 'xhigh' })
  const invented = log('unlisted', 'config_option').some(c => c.configId === 'thought_level' && c.value === 'xhigh')
  p.check('unlisted: saving unlisted xhigh reports delivery=next_turn with reason and never invents xhigh over RPC',
    !u1.error && uSave?.effort_delivery?.delivery === 'next_turn'
    && /does not offer effort level 'xhigh'/i.test(uSave?.effort_delivery?.reason ?? '') && !invented,
    { uSave, invented })

  await rig.userMail('unlisted', 'EFF-UNL-2: next turn falls back to stream-json.')
  const [, u2] = await rig.waitTurns('unlisted', 2, { timeout: 30000 })
  const uNode = await nodeOf('unlisted')
  const uStarts = log('unlisted', 'start')
  p.check('unlisted: next turn falls back to stream-json cleanly and surfaces fallback reason on desk',
    !u2.error && uStarts.some(s => s.mode === 'agy_acp') && uStarts.some(s => s.mode === 'agy')
    && uNode?.agy_transport === 'stream-json'
    && /xhigh/i.test(uNode?.agy_transport_fallback_reason ?? ''),
    { error: u2.error, modes: uStarts.map(s => s.mode), transport: uNode?.agy_transport, reason: uNode?.agy_transport_fallback_reason })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|effort|thought_level|fallback/ })
  return p.summary()
}
