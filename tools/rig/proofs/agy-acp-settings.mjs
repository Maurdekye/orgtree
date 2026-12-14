// Proof: Antigravity per-agent transport override op, validation, tree
// projection, undo/redo gesture integration, and clearing the 3-failure ACP
// fallback latch on setting toggle without an intermediate turn.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-settings.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP settings proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-settings')
  rig.scenario({
    agents: {
      worker: {
        turns: [
          { name: 't1', match: 'SET-T1', once: true, steps: [{ text: 'Worker turn 1.' }] },
          { name: 't2', match: 'SET-T2', once: true, steps: [{ text: 'Worker turn 2.' }] },
        ],
      },
      peer: {
        turns: [{ name: 't1', match: 'SET-PEER', steps: [{ text: 'Peer turn 1.' }] }],
      },
      latch: {
        turns: [
          { name: 't1', match: 'LATCH-1', once: true, steps: [{ text: 'Latch 1.' }] },
          { name: 't2', match: 'LATCH-2', once: true, steps: [{ text: 'Latch 2.' }] },
          { name: 't3', match: 'LATCH-3', once: true, steps: [{ text: 'Latch 3.' }] },
          { name: 't4', match: 'LATCH-4', steps: [{ text: 'Latch 4 recovered on ACP.' }] },
        ],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })

  // 1. Default app setting is acp.
  const rt0 = await rig.api('GET', '/api/app-settings/runtime')
  p.check('default runtime setting antigravity_transport is acp',
    rt0?.antigravity_transport === 'acp',
    { rt0: rt0?.antigravity_transport })

  await rig.op({ op: 'hire', name: 'worker', parent: 'boss', tier: 'flash', title: 'ACP override worker' })
  await rig.op({ op: 'hire', name: 'peer', parent: 'boss', tier: 'flash', title: 'ACP inherit peer' })
  await rig.op({ op: 'hire', name: 'latch', parent: 'boss', tier: 'flash', title: 'ACP latch toggle test' })

  const findNode = (nodes, name) => {
    for (const n of nodes ?? []) {
      if (n.id === name) return n
      const kid = findNode(n.children, name)
      if (kid) return kid
    }
    return null
  }
  const nodeOf = async name => findNode((await rig.api('GET', `/api/orgs/${rig.org}`))?.roots, name)
  const waitTransport = async (name, want) => {
    try {
      await rig.waitFor(async () => ((await nodeOf(name))?.antigravity_transport ?? null) === want, {
        what: `${name} antigravity_transport projected as ${want}`,
        timeout: 5000,
      })
    } catch {}
    return await nodeOf(name)
  }
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)

  // 2. Per-agent override via op: worker -> stream-json while app default stays acp.
  const setRes = await rig.op({ op: 'antigravity_transport', node: 'worker', transport: 'stream-json' })
  const wNodeSet = await waitTransport('worker', 'stream-json')
  const pNodeSet = await nodeOf('peer')
  p.check('op antigravity_transport sets per-agent extra and projects on tree node without changing sibling',
    setRes?.transport === 'stream-json' && setRes?.was === null
    && wNodeSet?.antigravity_transport === 'stream-json'
    && (pNodeSet?.antigravity_transport == null),
    { setRes, worker: wNodeSet?.antigravity_transport ?? null, peer: pNodeSet?.antigravity_transport ?? null })

  await Promise.all([
    rig.userMail('worker', 'SET-T1: run on per-agent stream-json override.'),
    rig.userMail('peer', 'SET-PEER: run on inherited ACP default.'),
  ])
  const [[w1], [p1]] = await Promise.all([
    rig.waitTurns('worker', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('peer', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])
  const wLive = await nodeOf('worker')
  const pLive = await nodeOf('peer')
  p.check('worker runs stream-json override while sibling peer inherits ACP default and desk fields reflect active transports',
    !w1.error && !p1.error
    && log('worker', 'start').every(s => s.mode === 'agy')
    && log('peer', 'start').some(s => s.mode === 'agy_acp')
    && wLive?.agy_transport === 'stream-json' && wLive?.agy_transport_fallback_reason === null
    && pLive?.agy_transport === 'acp' && pLive?.agy_transport_fallback_reason === null,
    { wModes: log('worker', 'start').map(s => s.mode), pModes: log('peer', 'start').map(s => s.mode), wLive: wLive?.agy_transport, pLive: pLive?.agy_transport })

  // 3. Clearing override via null restores inherit (acp) at next turn boundary.
  const clrRes = await rig.op({ op: 'antigravity_transport', node: 'worker', transport: null })
  const wNodeClr = await waitTransport('worker', null)
  await rig.userMail('worker', 'SET-T2: back to inherited ACP.')
  const [, w2] = await rig.waitTurns('worker', 2, { timeout: 25000 })
  const wLive2 = await nodeOf('worker')
  p.check('clearing per-agent override returns seat to inherited ACP on next turn',
    !w2.error && clrRes?.transport === null && clrRes?.was === 'stream-json'
    && (wNodeClr?.antigravity_transport == null)
    && log('worker', 'start').some(s => s.mode === 'agy_acp')
    && wLive2?.agy_transport === 'acp',
    { clrRes, treeAfterClear: wNodeClr?.antigravity_transport ?? null, live2: wLive2?.agy_transport })

  // 4. Validation refusals: invalid value, non-Google tier, Claude-on-Antigravity acp.
  const expectErr = async (fn) => {
    try { await fn(); return null } catch (e) { return String(e?.message ?? e) }
  }
  const badVal = await expectErr(() => rig.op({ op: 'antigravity_transport', node: 'worker', transport: 'websocket' }))
  const badTier = await expectErr(() => rig.op({ op: 'antigravity_transport', node: 'boss', transport: 'acp' }))
  const badTierNull = await expectErr(() => rig.op({ op: 'antigravity_transport', node: 'boss', transport: null }))
  // Enable antigravity_claude_enabled temporarily to test agy-sonnet refusal.
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_claude_enabled: true })
  await rig.op({ op: 'hire', name: 'claudebot', parent: 'boss', tier: 'flash', title: 'Agy claude check' })
  const claudeId = rig.agentRow('claudebot').id
  rig.exec(`UPDATE ot.agents SET tier = 'agy-sonnet' WHERE id = ${claudeId}`)
  const badClaude = await expectErr(() => rig.op({ op: 'antigravity_transport', node: 'claudebot', transport: 'acp' }))
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_claude_enabled: false })
  p.check('validation rejects invalid values, non-Google seats (set and clear), and ACP on Claude-on-Antigravity seats',
    Boolean(badVal && /stream-json|acp/i.test(badVal))
    && Boolean(badTier && /Antigravity/i.test(badTier))
    && Boolean(badTierNull && /Antigravity/i.test(badTierNull))
    && Boolean(badClaude && /Claude|stream-json/i.test(badClaude)),
    { badVal, badTier, badTierNull, badClaude })

  // 5. Undo / redo gesture round-trip for antigravity_transport.
  const gRes = await rig.api('POST', `/api/orgs/${rig.org}/gesture`, {
    label: 'Settings: peer',
    steps: [
      { op: 'antigravity_transport', node: 'peer', transport: 'stream-json' },
      { op: 'scope', node: 'peer', effort: 'medium' },
    ],
  })
  const entryId = gRes?.history_entry?.id
  const peerAfterGesture = (await waitTransport('peer', 'stream-json'))?.antigravity_transport ?? null
  await rig.api('POST', `/api/orgs/${rig.org}/undo-history/undo`, { id: entryId })
  const peerAfterUndo = (await waitTransport('peer', null))?.antigravity_transport ?? null
  await rig.api('POST', `/api/orgs/${rig.org}/undo-history/redo`, { id: entryId })
  const peerAfterRedo = (await waitTransport('peer', 'stream-json'))?.antigravity_transport ?? null
  p.check('gesture + undo + redo cleanly round-trips per-agent antigravity_transport',
    Boolean(entryId) && peerAfterGesture === 'stream-json' && peerAfterUndo === null && peerAfterRedo === 'stream-json',
    { entryId, peerAfterGesture, peerAfterUndo, peerAfterRedo })

  // 5b. Cross-provider Settings gesture (non-Google opus -> Google flash + stream-json override):
  //     undo must restore prior tier AND clear extra.antigravity_transport while keeping
  //     public non-Google validation strict; redo must restore both tier and override.
  await rig.op({ op: 'hire', name: 'cross', parent: 'boss', tier: 'opus', title: 'Cross-provider undo test' })
  const crossId = rig.agentRow('cross').id
  const waitTierAndTransport = async (name, wantTier, wantTr) => {
    try {
      await rig.waitFor(async () => {
        const n = await nodeOf(name)
        return n?.tier === wantTier && (n?.antigravity_transport ?? null) === wantTr
      }, { what: `${name} tier=${wantTier} antigravity_transport=${wantTr}`, timeout: 5000 })
    } catch {}
    return await nodeOf(name)
  }
  const crossSql = () => rig.one(`SELECT tier, extra->>'antigravity_transport' AS tr FROM ot.agents WHERE id = ${crossId}`)
  const cgRes = await rig.api('POST', `/api/orgs/${rig.org}/gesture`, {
    label: 'Settings: cross',
    steps: [
      { op: 'switch_model', node: 'cross', tier: 'flash' },
      { op: 'antigravity_transport', node: 'cross', transport: 'stream-json' },
      { op: 'scope', node: 'cross', effort: 'medium' },
    ],
  })
  const cgEntryId = cgRes?.history_entry?.id
  const crossAfterGesture = await waitTierAndTransport('cross', 'flash', 'stream-json')
  const crossSqlGesture = crossSql()
  let crossUndoErr = null
  try {
    await rig.api('POST', `/api/orgs/${rig.org}/undo-history/undo`, { id: cgEntryId })
  } catch (e) {
    crossUndoErr = String(e?.message ?? e)
  }
  const crossAfterUndo = crossUndoErr ? await nodeOf('cross') : await waitTierAndTransport('cross', 'opus', null)
  const crossSqlUndo = crossSql()
  const crossPublicClearAfterUndo = await expectErr(() => rig.op({ op: 'antigravity_transport', node: 'cross', transport: null }))
  let crossRedoErr = null
  if (!crossUndoErr) {
    try {
      await rig.api('POST', `/api/orgs/${rig.org}/undo-history/redo`, { id: cgEntryId })
    } catch (e) {
      crossRedoErr = String(e?.message ?? e)
    }
  }
  const crossAfterRedo = (crossUndoErr || crossRedoErr) ? await nodeOf('cross') : await waitTierAndTransport('cross', 'flash', 'stream-json')
  const crossSqlRedo = crossSql()
  p.check('cross-provider Settings gesture (opus -> flash + stream-json) undoes tier and override cleanly, keeps public validation, and redoes both',
    Boolean(cgEntryId)
    && crossAfterGesture?.tier === 'flash' && crossAfterGesture?.antigravity_transport === 'stream-json'
    && crossSqlGesture?.tier === 'flash' && crossSqlGesture?.tr === 'stream-json'
    && crossUndoErr === null
    && crossAfterUndo?.tier === 'opus' && (crossAfterUndo?.antigravity_transport == null)
    && crossSqlUndo?.tier === 'opus' && (crossSqlUndo?.tr == null)
    && Boolean(crossPublicClearAfterUndo && /Antigravity/i.test(crossPublicClearAfterUndo))
    && crossRedoErr === null
    && crossAfterRedo?.tier === 'flash' && crossAfterRedo?.antigravity_transport === 'stream-json'
    && crossSqlRedo?.tier === 'flash' && crossSqlRedo?.tr === 'stream-json',
    {
      cgEntryId,
      gesture: { tier: crossAfterGesture?.tier, tr: crossAfterGesture?.antigravity_transport ?? null, sql: crossSqlGesture },
      crossUndoErr,
      undo: { tier: crossAfterUndo?.tier, tr: crossAfterUndo?.antigravity_transport ?? null, sql: crossSqlUndo },
      crossPublicClearAfterUndo,
      crossRedoErr,
      redo: { tier: crossAfterRedo?.tier, tr: crossAfterRedo?.antigravity_transport ?? null, sql: crossSqlRedo },
    })

  // 6. Toggling global antigravity_transport (default acp -> stream-json -> acp) clears the 3-failure latch
  //    immediately without needing an intermediate stream-json turn.
  const latchId = rig.agentRow('latch').id
  const latchDir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${latchId}`).scratch_dir
  fs.mkdirSync(latchDir, { recursive: true })
  const latchFixture = path.join(latchDir, 'agy-acp-fixture.json')
  fs.writeFileSync(latchFixture, JSON.stringify({ initError: { code: -32603, message: 'ACP init boom' } }))

  for (let i = 1; i <= 3; i++) {
    await rig.userMail('latch', `LATCH-${i}: trip failure ${i}.`)
    await rig.waitTurns('latch', i, { timeout: i === 1 ? SEED_SETTLE_TIMEOUT : 25000 })
    if (i < 3) {
      await rig.api('POST', `/api/orgs/${rig.org}/nodes/latch/process`, { action: 'stop' })
      await rig.waitFor(async () => (await nodeOf('latch'))?.proc_live === false, { what: `latch stop ${i}`, timeout: 10000 })
    }
  }
  const latchedReason = (await nodeOf('latch'))?.agy_transport_fallback_reason ?? ''
  // Fix the CLI fixture, then toggle global setting acp -> stream-json -> acp with NO turn in between.
  fs.rmSync(latchFixture, { force: true })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'stream-json' })
  await rig.waitFor(async () => (await nodeOf('latch'))?.agy_transport_fallback_reason == null, {
    what: 'fallback reason cleared on global toggle off',
    timeout: 10000,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })
  await rig.userMail('latch', 'LATCH-4: should launch on ACP now.')
  const t4 = (await rig.waitTurns('latch', 4, { timeout: 25000 }))[3]
  const latchAfter = await nodeOf('latch')
  const latchAcpStarts = log('latch', 'start').filter(s => s.mode === 'agy_acp').length
  p.check('toggling global antigravity_transport clears 3-failure latch and fallback badge without an intermediate turn',
    /latched on stream-json after 3 failed ACP starts/i.test(latchedReason)
    && !t4.error && latchAcpStarts === 4
    && latchAfter?.agy_transport === 'acp' && latchAfter?.agy_transport_fallback_reason === null,
    { latchedReason, latchAcpStarts, afterTransport: latchAfter?.agy_transport, afterReason: latchAfter?.agy_transport_fallback_reason })

  p.keep(rig, { agents: ['worker', 'peer', 'latch', 'cross'], grep: /antigravity_transport|agy_acp|fallback|latch|switch_model|undo/ })
  return p.summary()
}
