// Proof: Antigravity ACP in-place model switch (Q5 / Handoff §6.3) and Claude-family pinning.
//   idle:   flash -> neon while idle switches in place via session/set_config_option on the EXACT
//           SAME warm ACP PID and session_id, clears proc_relaunch immediately, and prices Turn 2
//           as gemini-4-neon.
//   clamp:  neon (xhigh) -> carbon while idle switches in place on the SAME PID and clamps effort
//           to high (Carbon offers low/medium/high).
//   mid:    flash -> neon while Turn 1 is running queues pending_switch until turn end, then runs
//           Turn 2 as gemini-4-neon on the EXACT SAME warm ACP PID.
//   claude: agy-opus (Claude-family Antigravity seat) stays pinned to stream-json even when
//           antigravity_transport=acp (coordinator ruling m2a3ea7cfc5d2 2b).
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-model-switch.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['idle', 'clamp', 'mid', 'claude']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP model switch proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 32, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
    prepare: ({ dir }) => {
      const fake = path.join(dir, 'fakecli')
      fs.mkdirSync(fake, { recursive: true })
      fs.writeFileSync(path.join(fake, 'agy-models.txt'), [
        'gemini-3.8-flash-high\tGemini 3.8 Flash (High)',
        'gemini-3.8-flash-low\tGemini 3.8 Flash (Low)',
        'gemini-3.1-pro-high\tGemini 3.1 Pro (High)',
        'gemini-4-neon-high\tGemini 4 Neon (High)',
        'gemini-4-carbon-high\tGemini 4 Carbon (High)',
        'claude-opus-5-5-high\tClaude Opus 5.5 (High)',
      ].join('\n') + '\n')
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-model-switch')
  rig.scenario({
    agents: {
      idle: {
        turns: [
          {
            name: 't1',
            match: 'MS-IDLE-1',
            once: true,
            steps: [
              { usage: { input: 1000, cached: 500, output: 100, used: 1600 } },
              { text: 'On flash.' },
            ],
          },
          {
            name: 't2',
            match: 'MS-IDLE-2',
            steps: [
              { usage: { input: 1000, cached: 0, output: 100, used: 2700 } },
              { text: 'Now on neon.' },
            ],
          },
        ],
      },
      clamp: {
        turns: [
          { name: 't1', match: 'MS-CLAMP-1', once: true, steps: [{ text: 'On neon xhigh.' }] },
          { name: 't2', match: 'MS-CLAMP-2', steps: [{ text: 'Now on carbon high.' }] },
        ],
      },
      mid: {
        turns: [
          {
            name: 't1',
            match: 'MS-MID-1',
            once: true,
            steps: [
              { text: 'Running on flash.' },
              { sleep_ms: 2500 },
              { text: 'Finished on flash.' },
            ],
          },
          { name: 't2', match: 'MS-MID-2', steps: [{ text: 'Now running on neon.' }] },
        ],
      },
      claude: {
        turns: [
          { name: 't1', match: 'MS-CLAUDE-1', steps: [{ text: 'Claude on AGY stream-json.' }] },
        ],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', {
    antigravity_transport: 'acp',
    antigravity_claude_enabled: true,
  })
  await rig.api('POST', '/api/providers/agy-models/refresh')
  await rig.waitFor(
    async () => {
      const tiers = ((await rig.api('GET', '/api/providers')).providers ?? []).find(pr => pr.id === 'google')?.tiers ?? []
      return tiers.some(t => t.tier === 'neon') && tiers.some(t => t.tier === 'carbon')
    },
    { what: 'synthetic conditional neon & carbon discovery', timeout: 30000 }
  )

  await rig.op({ op: 'hire', name: 'idle', parent: 'boss', tier: 'flash', effort: 'low', title: 'ACP switch idle' })
  await rig.op({ op: 'hire', name: 'clamp', parent: 'boss', tier: 'neon', effort: 'xhigh', title: 'ACP switch clamp' })
  await rig.op({ op: 'hire', name: 'mid', parent: 'boss', tier: 'flash', effort: 'low', title: 'ACP switch mid' })
  await rig.op({ op: 'hire', name: 'claude', parent: 'boss', tier: 'agy-opus', effort: 'low', title: 'AGY Claude pinned' })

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

  // ---- 1. idle: flash -> neon in place on same warm PID & session ----
  await rig.userMail('idle', 'MS-IDLE-1: warm up flash.')
  const [i1] = await rig.waitTurns('idle', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const iSid1 = rig.agentRow('idle').session_id
  const iPid1 = log('idle', 'prompt_received')[0]?.pid

  await rig.op({ op: 'switch_model', node: 'idle', tier: 'neon' })
  await rig.waitFor(
    () => log('idle', 'config_option').some(c => c.configId === 'model' && c.value === 'gemini-4-neon'),
    { what: 'idle in-place model set_config_option', timeout: 15000 }
  )
  const iNodeAfterSwitch = await nodeOf('idle')
  p.check('idle: switch_model(flash -> neon) applies in place while idle with zero relaunch pending',
    !i1.error && log('idle', 'start').length === 1 && iNodeAfterSwitch?.proc_relaunch === false
    && iNodeAfterSwitch?.agy_transport === 'acp',
    { starts: log('idle', 'start').length, relaunch: iNodeAfterSwitch?.proc_relaunch, transport: iNodeAfterSwitch?.agy_transport })

  await rig.userMail('idle', 'MS-IDLE-2: turn after switch.')
  const [, i2] = await rig.waitTurns('idle', 2, { timeout: 25000 })
  const iRow2 = rig.one(`SELECT * FROM ot.turns WHERE id = ${i2.id}`)
  const iPrompts = log('idle', 'prompt_received').filter(l => !l.active_turn)
  // Neon low-band price for (1000 in, 0 cached, 100 out) = (1000*2 + 100*12)/1e6 = 0.0032
  p.check('idle: Turn 2 runs on EXACT SAME warm ACP PID & session as gemini-4-neon with neon pricing',
    !iRow2.error && log('idle', 'start').length === 1 && iPrompts.length === 2
    && iPrompts[0].model === 'gemini-3.8-flash' && iPrompts[1].model === 'gemini-4-neon'
    && iPrompts[1].pid === iPid1 && rig.agentRow('idle').session_id === iSid1
    && Math.abs(Number(iRow2.cost_usd) - 0.0032) < 0.0002,
    { starts: log('idle', 'start').length, prompts: iPrompts.map(x => ({ pid: x.pid, model: x.model })), sid1: iSid1, sid2: rig.agentRow('idle').session_id, cost: iRow2.cost_usd })

  // ---- 2. clamp: neon xhigh -> carbon clamps effort to high in place ----
  await rig.userMail('clamp', 'MS-CLAMP-1: start neon xhigh.')
  const [c1] = await rig.waitTurns('clamp', 1, { timeout: SEED_SETTLE_TIMEOUT })
  await rig.op({ op: 'switch_model', node: 'clamp', tier: 'carbon' })
  await rig.waitFor(
    () => log('clamp', 'config_option').some(c => c.configId === 'model' && c.value === 'gemini-4-carbon'),
    { what: 'clamp in-place carbon switch', timeout: 15000 }
  )
  await rig.userMail('clamp', 'MS-CLAMP-2: run carbon after clamp.')
  const [, c2] = await rig.waitTurns('clamp', 2, { timeout: 25000 })
  const cPrompts = log('clamp', 'prompt_received').filter(l => !l.active_turn)
  p.check('clamp: neon(xhigh) -> carbon switches in place on same PID and clamps effort to high',
    !c1.error && !c2.error && log('clamp', 'start').length === 1 && cPrompts.length === 2
    && cPrompts[0].model === 'gemini-4-neon' && cPrompts[0].effort === 'xhigh'
    && cPrompts[1].model === 'gemini-4-carbon' && cPrompts[1].effort === 'high'
    && cPrompts[1].pid === cPrompts[0].pid,
    { starts: log('clamp', 'start').length, prompts: cPrompts.map(x => ({ pid: x.pid, model: x.model, effort: x.effort })) })

  // ---- 3. mid: flash -> neon while Turn 1 is running ----
  await rig.userMail('mid', 'MS-MID-1: run long turn on flash.')
  await rig.waitFor(() => log('mid', 'step').some(l => l.step?.sleep_ms), { what: 'mid sleeping mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  const queuedRes = await rig.op({ op: 'switch_model', node: 'mid', tier: 'neon' })
  p.check('mid: mid-turn switch_model queues pending_switch without interrupting running turn',
    queuedRes?.queued === true && queuedRes?.pending_switch === 'neon', queuedRes)

  const [m1] = await rig.waitTurns('mid', 1, { timeout: 25000 })
  const midId = rig.agentRow('mid').id
  await rig.waitFor(
    () => rig.one(`SELECT tier FROM ot.agents WHERE id = ${midId}`)?.tier === 'neon',
    { what: 'mid pending_switch to apply at turn end', timeout: 15000 }
  )
  await rig.userMail('mid', 'MS-MID-2: run next turn on neon.')
  const [, m2] = await rig.waitTurns('mid', 2, { timeout: 25000 })
  const mPrompts = log('mid', 'prompt_received').filter(l => !l.active_turn)
  p.check('mid: after turn end, Turn 2 runs as gemini-4-neon on EXACT SAME warm ACP PID',
    !m1.error && !m2.error && log('mid', 'start').length === 1 && mPrompts.length === 2
    && mPrompts[0].model === 'gemini-3.8-flash' && mPrompts[1].model === 'gemini-4-neon'
    && mPrompts[1].pid === mPrompts[0].pid,
    { starts: log('mid', 'start').length, prompts: mPrompts.map(x => ({ pid: x.pid, model: x.model })) })

  // ---- 4. claude: Claude-family Antigravity seat stays pinned to stream-json ----
  await rig.userMail('claude', 'MS-CLAUDE-1: verify stream-json pin.')
  const [cl1] = await rig.waitTurns('claude', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const clStarts = log('claude', 'start')
  p.check('claude: agy-opus stays pinned to stream-json (never spawns agy acp)',
    !cl1.error && clStarts.length >= 1 && clStarts.every(s => s.mode === 'agy') && !clStarts.some(s => s.mode === 'agy_acp'),
    { error: cl1.error, modes: clStarts.map(s => s.mode) })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|switch|model|config_option/ })
  return p.summary()
}
