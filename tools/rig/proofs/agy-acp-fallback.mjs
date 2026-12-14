// Proof: Antigravity ACP version/capability/MCP gates, automatic fallback to
// stream-json, 3-failure per-seat latch, single fallback notice, desk status
// fields, and per-agent extra.antigravity_transport override.
//   oldver:   CLI version 1.5.29 (< MIN_AGY_ACP_VERSION 1.5.30) -> falls back to stream-json.
//   badcap:   sessionCapabilities missing 'resume' -> falls back to stream-json.
//   nomcp:    MCP bridge never connects/lists tools (5 s wait) -> falls back to stream-json.
//   latch:    initError fails ACP 3 consecutive starts -> falls back on each, writes EXACTLY ONE
//             runtime.agy_acp_fallback notice, latches on stream-json at 3, and Turn 4 does NOT
//             attempt agy acp at all.
//   override: per-agent extra.antigravity_transport='stream-json' stays on stream-json with zero
//             ACP launch attempts and zero fallback notice.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-fallback.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['oldver', 'badcap', 'nomcp', 'latch', 'override']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP fallback proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-fallback')
  rig.scenario({
    agents: {
      oldver: { turns: [{ name: 't1', match: 'FB-OLD', steps: [{ text: 'Fallback from 1.5.29.' }] }] },
      badcap: { turns: [{ name: 't1', match: 'FB-CAP', steps: [{ text: 'Fallback from bad caps.' }] }] },
      nomcp: { turns: [{ name: 't1', match: 'FB-MCP', steps: [{ text: 'Fallback from missing MCP.' }] }] },
      latch: {
        turns: [
          { name: 't1', match: 'FB-LATCH-1', once: true, steps: [{ text: 'Latch fallback 1.' }] },
          { name: 't2', match: 'FB-LATCH-2', once: true, steps: [{ text: 'Latch fallback 2.' }] },
          { name: 't3', match: 'FB-LATCH-3', once: true, steps: [{ text: 'Latch fallback 3.' }] },
          { name: 't4', match: 'FB-LATCH-4', steps: [{ text: 'Latch turn 4 direct stream-json.' }] },
        ],
      },
      override: { turns: [{ name: 't1', match: 'FB-OVR', steps: [{ text: 'Per-agent stream-json override.' }] }] },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP fallback ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const setFixture = (name, obj) => {
    const dir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids[name]}`).scratch_dir
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  setFixture('oldver', { version: '1.5.29' })
  setFixture('badcap', { sessionCapabilities: { close: {} } })
  setFixture('nomcp', { skipMcpConnect: true })
  setFixture('latch', { initError: { code: -32603, message: 'ACP init boom' } })
  rig.exec(`UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || '{"antigravity_transport":"stream-json"}'::jsonb WHERE id = ${ids.override}`)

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
  const fallbackNotices = name =>
    rig.sql(`SELECT id, body, ev FROM ot.mail WHERE ev->>'variant' = 'runtime.agy_acp_fallback' AND ev->>'node' = '${name}'`)

  // Fire oldver, badcap, nomcp, override in parallel.
  await Promise.all([
    rig.userMail('oldver', 'FB-OLD: test 1.5.29 version gate.'),
    rig.userMail('badcap', 'FB-CAP: test missing resume capability.'),
    rig.userMail('nomcp', 'FB-MCP: test unattached MCP fallback.'),
    rig.userMail('override', 'FB-OVR: test per-seat stream-json override.'),
  ])
  const [[o1], [c1], [m1], [v1]] = await Promise.all([
    rig.waitTurns('oldver', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('badcap', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('nomcp', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('override', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  const oNode = await nodeOf('oldver')
  p.check('oldver: CLI 1.5.29 (< 1.5.30) falls back cleanly to stream-json, surfaces desk label, and sends 1 notice',
    !o1.error && log('oldver', 'start').some(s => s.mode === 'agy_acp') && log('oldver', 'start').some(s => s.mode === 'agy')
    && oNode?.agy_transport === 'stream-json' && /1\.5\.29|1\.5\.30/.test(oNode?.agy_transport_fallback_reason ?? '')
    && fallbackNotices('oldver').length === 1,
    { error: o1.error, transport: oNode?.agy_transport, reason: oNode?.agy_transport_fallback_reason, notices: fallbackNotices('oldver').length })

  const cNode = await nodeOf('badcap')
  p.check('badcap: missing resume capability falls back cleanly to stream-json with reason and 1 notice',
    !c1.error && log('badcap', 'start').some(s => s.mode === 'agy_acp') && log('badcap', 'start').some(s => s.mode === 'agy')
    && cNode?.agy_transport === 'stream-json' && /resume/i.test(cNode?.agy_transport_fallback_reason ?? '')
    && fallbackNotices('badcap').length === 1,
    { error: c1.error, transport: cNode?.agy_transport, reason: cNode?.agy_transport_fallback_reason, notices: fallbackNotices('badcap').length })

  const mNode = await nodeOf('nomcp')
  p.check('nomcp: unattached MCP bridge falls back cleanly to stream-json with reason and 1 notice',
    !m1.error && log('nomcp', 'start').some(s => s.mode === 'agy_acp') && log('nomcp', 'start').some(s => s.mode === 'agy')
    && mNode?.agy_transport === 'stream-json' && /MCP bridge/i.test(mNode?.agy_transport_fallback_reason ?? '')
    && fallbackNotices('nomcp').length === 1,
    { error: m1.error, transport: mNode?.agy_transport, reason: mNode?.agy_transport_fallback_reason, notices: fallbackNotices('nomcp').length })

  const vNode = await nodeOf('override')
  p.check('override: per-seat extra.antigravity_transport=stream-json never attempts ACP and writes zero fallback notice',
    !v1.error && log('override', 'start').every(s => s.mode === 'agy')
    && vNode?.agy_transport === 'stream-json' && vNode?.agy_transport_fallback_reason === null
    && fallbackNotices('override').length === 0,
    { modes: log('override', 'start').map(s => s.mode), transport: vNode?.agy_transport, reason: vNode?.agy_transport_fallback_reason, notices: fallbackNotices('override').length })

  // ---- latch: 3 consecutive ACP failures -> latch on stream-json, 1 notice total, Turn 4 skips ACP ----
  for (let i = 1; i <= 4; i++) {
    await rig.userMail('latch', `FB-LATCH-${i}: attempt ${i}.`)
    await rig.waitTurns('latch', i, { timeout: i === 1 ? SEED_SETTLE_TIMEOUT : 25000 })
    if (i < 4) {
      // Stop the warm stream-json process between turns so each turn exercises ensure_agy spawn gating.
      await rig.api('POST', `/api/orgs/${rig.org}/nodes/latch/process`, { action: 'stop' })
      await rig.waitFor(async () => (await nodeOf('latch'))?.proc_live === false, { what: `latch proc stop after turn ${i}`, timeout: 10000 })
    }
  }
  const latchTurns = rig.turns('latch')
  const latchAcpStarts = log('latch', 'start').filter(s => s.mode === 'agy_acp').length
  const latchSjStarts = log('latch', 'start').filter(s => s.mode === 'agy').length
  const latchNode = await nodeOf('latch')
  const latchNotices = fallbackNotices('latch')
  p.check('latch: 3 consecutive ACP failures latch on stream-json (Turn 4 skips ACP), writing EXACTLY ONE fallback notice',
    latchTurns.length === 4 && latchTurns.every(t => !t.error)
    && latchAcpStarts === 3 && latchSjStarts === 4
    && latchNotices.length === 1
    && latchNode?.agy_transport === 'stream-json'
    && /latched on stream-json after 3 failed ACP starts/i.test(latchNode?.agy_transport_fallback_reason ?? ''),
    { acpStarts: latchAcpStarts, sjStarts: latchSjStarts, notices: latchNotices.length, reason: latchNode?.agy_transport_fallback_reason })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|fallback|latch|MCP bridge/ })
  return p.summary()
}
