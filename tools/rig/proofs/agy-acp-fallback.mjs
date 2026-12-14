// Proof: Antigravity ACP default transport, version/capability/MCP gates,
// Claude-family pinning, automatic fallback to stream-json, 3-failure per-seat
// latch, single fallback notice, desk status fields, per-agent override, and
// live mid-turn stream-json -> ACP transition at next process start.
//   defgem:    Gemini seat under default runtime setting (no PUT!) on CLI >= 1.5.30
//              passing handshake runs ACP directly with zero fallback notices.
//   claudepin: Claude-family Antigravity seat (agy-sonnet) stays pinned to stream-json
//              under the ACP default with zero ACP launch attempts and zero notices.
//   oldver:    CLI version 1.5.29 (< MIN_AGY_ACP_VERSION 1.5.30) -> falls back to stream-json.
//   badcap:    sessionCapabilities missing 'resume' -> falls back to stream-json.
//   nomcp:     MCP bridge never connects/lists tools (5 s wait) -> falls back to stream-json.
//   latch:     initError fails ACP 3 consecutive starts -> falls back on each, writes EXACTLY ONE
//              runtime.agy_acp_fallback notice, latches on stream-json at 3, and Turn 4 does NOT
//              attempt agy acp at all.
//   override:  per-agent extra.antigravity_transport='stream-json' stays on stream-json with zero
//              ACP launch attempts and zero fallback notice.
//   midturn:   live stream-json seat whose override is cleared to inherit ACP mid-turn finishes
//              Turn 1 untouched on the same stream-json PID, detaches at turn end, and switches
//              to ACP at Turn 2's next process start while preserving session_id.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-fallback.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const GEMINI_AGENTS = ['defgem', 'oldver', 'badcap', 'nomcp', 'latch', 'override', 'midturn']
const AGENTS = [...GEMINI_AGENTS, 'claudepin']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP fallback proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 40, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
    prepare: ({ dir }) => {
      const fake = path.join(dir, 'fakecli')
      fs.mkdirSync(fake, { recursive: true })
      fs.writeFileSync(path.join(fake, 'agy-models.txt'), [
        'gemini-3.8-flash-high\tGemini 3.8 Flash (High)',
        'gemini-3.8-flash-low\tGemini 3.8 Flash (Low)',
        'claude-sonnet-5-5-high\tClaude Sonnet 5.5 (High)',
        'claude-sonnet-5-5-low\tClaude Sonnet 5.5 (Low)',
      ].join('\n') + '\n')
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-fallback')
  rig.scenario({
    agents: {
      defgem: { turns: [{ name: 't1', match: 'FB-DEF', steps: [{ text: 'Default ACP on Gemini >= 1.5.30.' }] }] },
      claudepin: { turns: [{ name: 't1', match: 'FB-CLAUDE', steps: [{ text: 'Claude on AGY pinned to stream-json.' }] }] },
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
      midturn: {
        turns: [
          {
            name: 't1',
            match: 'FB-MID-1',
            once: true,
            steps: [
              { text: 'Working on stream-json.' },
              { poll_mail: { every_ms: 100, timeout_ms: 20000 } },
              { text: 'Finished Turn 1 on stream-json.' },
            ],
          },
          { name: 't2', match: 'FB-MID-2', steps: [{ text: 'Turn 2 switched to ACP at next process start.' }] },
        ],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  // Never PUT antigravity_transport here: exercise the real engine default ('acp').
  // Only enable Claude-on-Antigravity tiers so claudepin can be hired.
  const rtDefault = await rig.api('GET', '/api/app-settings/runtime')
  p.check('default runtime antigravity_transport is acp before any runtime PUT',
    rtDefault?.antigravity_transport === 'acp',
    { antigravity_transport: rtDefault?.antigravity_transport })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_claude_enabled: true })
  await rig.api('POST', '/api/providers/agy-models/refresh')
  await rig.waitFor(
    async () => {
      const tiers = ((await rig.api('GET', '/api/providers')).providers ?? []).find(pr => pr.id === 'google')?.tiers ?? []
      return tiers.some(t => t.tier === 'agy-sonnet')
    },
    { what: 'synthetic agy-sonnet catalog discovery', timeout: 30000 }
  )

  for (const name of GEMINI_AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP fallback ${name}` })
  }
  await rig.op({ op: 'hire', name: 'claudepin', parent: 'boss', tier: 'agy-sonnet', title: 'ACP Claude pin' })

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
  rig.exec(`UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || '{"antigravity_transport":"stream-json"}'::jsonb WHERE id = ${ids.midturn}`)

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

  // Fire defgem, claudepin, oldver, badcap, nomcp, override in parallel.
  await Promise.all([
    rig.userMail('defgem', 'FB-DEF: test default ACP on Gemini >= 1.5.30.'),
    rig.userMail('claudepin', 'FB-CLAUDE: test Claude-on-AGY stream-json pin.'),
    rig.userMail('oldver', 'FB-OLD: test 1.5.29 version gate.'),
    rig.userMail('badcap', 'FB-CAP: test missing resume capability.'),
    rig.userMail('nomcp', 'FB-MCP: test unattached MCP fallback.'),
    rig.userMail('override', 'FB-OVR: test per-seat stream-json override.'),
  ])
  const [[d1], [cl1], [o1], [c1], [m1], [v1]] = await Promise.all([
    rig.waitTurns('defgem', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('claudepin', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('oldver', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('badcap', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('nomcp', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('override', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  const dNode = await nodeOf('defgem')
  p.check('defgem: Gemini seat runs ACP by default on CLI >= 1.5.30 with zero stream-json starts and zero notices',
    !d1.error && log('defgem', 'start').length >= 1 && log('defgem', 'start').every(s => s.mode === 'agy_acp')
    && dNode?.agy_transport === 'acp' && dNode?.agy_transport_fallback_reason === null
    && fallbackNotices('defgem').length === 0,
    { error: d1.error, modes: log('defgem', 'start').map(s => s.mode), transport: dNode?.agy_transport, reason: dNode?.agy_transport_fallback_reason, notices: fallbackNotices('defgem').length })

  const clNode = await nodeOf('claudepin')
  p.check('claudepin: Claude-family Antigravity seat stays pinned to stream-json under ACP default with zero ACP attempts',
    !cl1.error && log('claudepin', 'start').length >= 1 && log('claudepin', 'start').every(s => s.mode === 'agy')
    && clNode?.agy_transport === 'stream-json' && clNode?.agy_transport_fallback_reason === null
    && fallbackNotices('claudepin').length === 0,
    { error: cl1.error, modes: log('claudepin', 'start').map(s => s.mode), transport: clNode?.agy_transport, reason: clNode?.agy_transport_fallback_reason, notices: fallbackNotices('claudepin').length })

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

  // ---- midturn: running stream-json seat switched to ACP mid-turn finishes Turn 1 untouched,
  //      detaches at turn end, and switches to ACP at Turn 2's next process start ----
  await rig.userMail('midturn', 'FB-MID-1: hold mid-turn on stream-json.')
  await rig.waitFor(() => log('midturn', 'step').some(l => l.step?.poll_mail), {
    what: 'midturn seat actively mid-turn on stream-json',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  const midStartsBefore = log('midturn', 'start')
  await rig.op({ op: 'antigravity_transport', node: 'midturn', transport: null })
  await new Promise(r => setTimeout(r, 300))
  const midDuring = await nodeOf('midturn')
  const midAcpDuringTurn1 = log('midturn', 'start').some(s => s.mode === 'agy_acp')
  const midTurn1OpenDuringSwitch = rig.turns('midturn').length === 1 && !rig.turns('midturn')[0].ended_at
  // Release Turn 1 via mid-turn hook mail so Turn 1 finishes cleanly on stream-json.
  await rig.userMail('midturn', 'FB-MID-RELEASE: wrap up turn 1.')
  const [mt1] = await rig.waitTurns('midturn', 1, { timeout: 25000 })
  await rig.waitFor(async () => (await nodeOf('midturn'))?.proc_live === false, {
    what: 'midturn stream-json process detaches after Turn 1 ends',
    timeout: 15000,
  })
  const midSid1 = rig.agentRow('midturn').session_id
  const midAcpAfterTurn1 = log('midturn', 'start').some(s => s.mode === 'agy_acp')
  await rig.userMail('midturn', 'FB-MID-2: next turn starts on ACP.')
  const [, mt2] = await rig.waitTurns('midturn', 2, { timeout: 25000 })
  const midNode2 = await nodeOf('midturn')
  const midStartsAfter = log('midturn', 'start')
  const midResumes = log('midturn', 'recv').filter(l => l.line?.method === 'session/resume')
  p.check('midturn: running stream-json seat is never killed or switched mid-turn; finishes Turn 1 on stream-json, detaches at turn end, and switches to ACP on Turn 2 preserving session_id',
    midStartsBefore.length === 1 && midStartsBefore[0].mode === 'agy'
    && midTurn1OpenDuringSwitch && !midAcpDuringTurn1 && midDuring?.agy_transport === 'stream-json'
    && !mt1.error && !mt1.killed && !midAcpAfterTurn1
    && !mt2.error && midStartsAfter.length === 2 && midStartsAfter[1].mode === 'agy_acp'
    && typeof midSid1 === 'string' && midSid1.length > 10
    && rig.agentRow('midturn').session_id === midSid1
    && midResumes.some(l => l.line?.params?.sessionId === midSid1)
    && midNode2?.agy_transport === 'acp' && midNode2?.agy_transport_fallback_reason === null
    && fallbackNotices('midturn').length === 0,
    {
      startsBefore: midStartsBefore.map(s => ({ mode: s.mode, pid: s.pid })),
      midTurn1OpenDuringSwitch,
      midAcpDuringTurn1,
      duringTransport: midDuring?.agy_transport,
      t1Err: mt1?.error,
      t1Killed: mt1?.killed,
      midAcpAfterTurn1,
      t2Err: mt2?.error,
      startsAfter: midStartsAfter.map(s => ({ mode: s.mode, pid: s.pid })),
      sid1: midSid1,
      sid2: rig.agentRow('midturn').session_id,
      resumes: midResumes.length,
      afterTransport: midNode2?.agy_transport,
      notices: fallbackNotices('midturn').length,
    })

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

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|fallback|latch|MCP bridge|reconfigured/ })
  return p.summary()
}
