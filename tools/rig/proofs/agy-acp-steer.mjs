// Proof: Antigravity ACP mid-turn steering custody, serialization, DND/urgent,
// passive notices, 32-carrier cap, refusal, crash/cancel ambiguity (Q6), and
// cancel-after-receipt non-duplication.
//   takeuse:  steer during tool after a model call (takeover WITH older usage) -> 1 turn, delivered.
//   takenous: steer before first call finishes (takeover WITHOUT older usage) -> 1 turn, delivered.
//   refuse:   steer refused by RPC error (Rule 3) -> returns cleanly to pending WITHOUT uncertain banner.
//   crash:    process exits on steer before receipt (Rule 4 / Q6) -> pending WITH agy_acp_ambiguous -> next turn shows recovery warning.
//   cancaft:  steer accepted by takeover, THEN turn cancelled -> stays delivered (NOT redelivered as ambiguous).
//   seq2:     two mid-turn mail batches during one turn -> strictly serialized in order B1 then B2.
//   dnd:      DND turn holds non-urgent mail, lets urgent mail steer immediately, delivers held mail after turn.
//   notice:   passive notice steers into running turn without waking an idle turn.
//   cap32:    40 pending mails mid-turn capped at <= 32 in one steer batch; remainder follows cleanly.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-steer.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['takeuse', 'takenous', 'refuse', 'crash', 'cancaft', 'seq2', 'dnd', 'notice', 'cap32']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP steer proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 40, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-steer')
  rig.scenario({
    agents: {
      takeuse: {
        turns: [
          {
            name: 'start',
            match: 'TU-START',
            once: true,
            steps: [
              { usage: { input: 1000, cached: 500, output: 20, used: 1520 } },
              { text: 'Working on TU.' },
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'steered',
            match: 'TU-STEER',
            steps: [
              { usage: { input: 600, cached: 1200, output: 30, used: 3350 } },
              { text: 'Got TU-STEER.' },
            ],
          },
        ],
      },
      takenous: {
        turns: [
          {
            name: 'start',
            match: 'TN-START',
            once: true,
            steps: [
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'steered',
            match: 'TN-STEER',
            steps: [
              { usage: { input: 900, cached: 300, output: 25, used: 1225 } },
              { text: 'Got TN-STEER without prior usage.' },
            ],
          },
        ],
      },
      refuse: {
        turns: [
          {
            name: 'start',
            match: 'REF-START',
            once: true,
            steps: [
              { text: 'Busy in refuse.' },
              { sleep_ms: 2500 },
              { text: 'First turn done.' },
            ],
          },
          {
            name: 'followup',
            match: 'REF-STEER',
            steps: [{ text: 'Handled REF-STEER in next turn.' }],
          },
        ],
      },
      crash: {
        turns: [
          {
            name: 'start',
            match: 'CR-START',
            once: true,
            steps: [
              { text: 'Busy in crash.' },
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'followup',
            match: 'CR-STEER',
            steps: [{ text: 'Recovered CR-STEER.' }],
          },
        ],
      },
      cancaft: {
        turns: [
          {
            name: 'start',
            match: 'CA-START',
            once: true,
            steps: [
              { text: 'Busy in cancaft.' },
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'steered',
            match: 'CA-STEER',
            steps: [
              { text: 'Received CA-STEER, sleeping.' },
              { sleep_ms: 30000 },
              { text: 'NEVER-SAID' },
            ],
          },
          {
            name: 'next',
            match: 'CA-NEXT',
            steps: [{ text: 'Next turn after cancel.' }],
          },
        ],
      },
      seq2: {
        turns: [
          {
            name: 'start',
            match: 'SEQ-START',
            once: true,
            steps: [
              { text: 'Working seq2.' },
              { wait_steer_ms: 15000 },
              { wait_steer_ms: 15000, wait_more: true },
            ],
          },
          {
            name: 'b1',
            match: 'SEQ-B1',
            steps: [{ text: 'Saw B1.' }],
          },
          {
            name: 'b2',
            match: 'SEQ-B2',
            steps: [{ text: 'Saw B2.' }],
          },
        ],
      },
      dnd: {
        turns: [
          {
            name: 'start',
            match: 'DND-START',
            once: true,
            steps: [
              { text: 'In DND turn.' },
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'urgent',
            match: 'DND-URGENT',
            steps: [{ text: 'Got urgent during DND.' }],
          },
          {
            name: 'held',
            match: 'DND-NORMAL',
            steps: [{ text: 'Got held mail after DND turn.' }],
          },
        ],
      },
      notice: {
        turns: [
          {
            name: 'start',
            match: 'NOT-START',
            once: true,
            steps: [
              { text: 'Working notice.' },
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'passive',
            match: 'NOT-PASSIVE',
            steps: [{ text: 'Got passive notice mid-turn.' }],
          },
        ],
      },
      cap32: {
        turns: [
          {
            name: 'start',
            match: 'CAP-START',
            once: true,
            steps: [
              { text: 'Working cap32.' },
              { wait_steer_ms: 15000 },
              { wait_steer_ms: 15000, min_steers: 2 },
            ],
          },
          {
            name: 'capbatch',
            match: 'CAP-ITEM-',
            steps: [{ text: 'Handled cap batch.' }],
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
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP steer ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const setFixture = (name, obj) => {
    const dir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids[name]}`).scratch_dir
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  setFixture('refuse', { steerMode: 'refuse' })
  setFixture('crash', { steerMode: 'crash_on_steer' })

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const mailByBody = (agent, prefix) =>
    rig.one(`SELECT id, state, turn_id, extra FROM ot.mail WHERE recipient_agent_id = ${ids[agent]} AND body LIKE '${prefix}%' ORDER BY id DESC LIMIT 1`)

  // ---- 1. takeuse: takeover WITH usage ----
  await rig.userMail('takeuse', 'TU-START: begin.')
  await rig.waitFor(() => log('takeuse', 'step').some(l => l.step?.wait_steer_ms), { what: 'takeuse waiting for steer', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('takeuse', 'TU-STEER: extra note.')
  const [tu1] = await rig.waitTurns('takeuse', 1)
  const tuRow = rig.one(`SELECT * FROM ot.turns WHERE id = ${tu1.id}`)
  const tuMail = mailByBody('takeuse', 'TU-STEER')
  p.check('takeuse: takeover with usage settles in 1 turn with combined usage (1600 in, 1700 cached, 50 out)',
    !tuRow.error && rig.turns('takeuse').length === 1 && tuMail?.state === 'delivered' && tuMail.turn_id === tu1.id
    && tuRow.input_tokens === 1600 && tuRow.cache_read === 1700 && tuRow.toks === 50,
    { turn: tuRow, mail: tuMail })

  // ---- 2. takenous: takeover WITHOUT older usage ----
  await rig.userMail('takenous', 'TN-START: begin.')
  await rig.waitFor(() => log('takenous', 'step').some(l => l.step?.wait_steer_ms), { what: 'takenous waiting for steer', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('takenous', 'TN-STEER: immediate steer.')
  const [tn1] = await rig.waitTurns('takenous', 1)
  const tnRow = rig.one(`SELECT * FROM ot.turns WHERE id = ${tn1.id}`)
  const tnMail = mailByBody('takenous', 'TN-STEER')
  p.check('takenous: takeover without prior usage settles in 1 turn with steering usage (900 in, 300 cached, 25 out)',
    !tnRow.error && rig.turns('takenous').length === 1 && tnMail?.state === 'delivered' && tnMail.turn_id === tn1.id
    && tnRow.input_tokens === 900 && tnRow.cache_read === 300 && tnRow.toks === 25,
    { turn: tnRow, mail: tnMail })

  // ---- 3. refuse: Rule 3 clean return without uncertain_mid_turn ----
  await rig.userMail('refuse', 'REF-START: begin.')
  await rig.waitFor(() => log('refuse', 'step').some(l => l.step?.sleep_ms), { what: 'refuse mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('refuse', 'REF-STEER: should be refused then run next turn.')
  const refTurns = await rig.waitTurns('refuse', 2, { timeout: 30000 })
  const refMail = mailByBody('refuse', 'REF-STEER')
  const refPrompt2 = log('refuse', 'prompt_received').find(l => !l.active_turn && /REF-STEER/.test(l.text ?? ''))
  p.check('refuse: RPC-refused steer returns cleanly to next turn WITHOUT agy_acp_ambiguous or uncertain warning',
    !refTurns[0].error && !refTurns[1].error && refMail?.state === 'delivered' && refMail.turn_id === refTurns[1].id
    && refMail.extra?.agy_acp_ambiguous !== true && !/may already have been delivered/i.test(refPrompt2?.text ?? ''),
    { turns: refTurns.length, mail: refMail, prompt2: refPrompt2?.text?.slice(0, 200) })

  // ---- 4. crash: Rule 4 / Q6 ambiguous redelivery ----
  await rig.userMail('crash', 'CR-START: begin.')
  await rig.waitFor(() => log('crash', 'step').some(l => l.step?.wait_steer_ms), { what: 'crash waiting for steer', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('crash', 'CR-STEER: process dies before receipt.')
  await rig.waitFor(() => rig.turns('crash').length >= 1 && rig.turns('crash')[0].ended_at, { what: 'crash turn 1 to end', timeout: 25000 })
  // Remove crash_on_steer so the next turn completes cleanly after thaw/wake.
  setFixture('crash', {})
  const crMailMid = mailByBody('crash', 'CR-STEER')
  p.check('crash: unacked steer returns to pending marked agy_acp_ambiguous=true (Q6)',
    crMailMid?.state === 'pending' && crMailMid?.extra?.agy_acp_ambiguous === true, crMailMid)
  // If connection-frozen by P34, thaw immediately to inspect the redelivered prompt cleanly.
  if (rig.agentRow('crash')?.frozen) {
    await rig.tool('boss', 'orgtree_thaw', { node: 'crash' })
  }
  const crTurns = await rig.waitTurns('crash', 2, { timeout: 35000 })
  const crPrompt2 = log('crash', 'prompt_received').find(l => !l.active_turn && /CR-STEER/.test(l.text ?? ''))
  p.check('crash: redelivered prompt carries uncertain_mid_turn delivery-recovery warning',
    !crTurns[1].error && /may already have been delivered/i.test(crPrompt2?.text ?? ''),
    { error: crTurns[1].error, prompt2: crPrompt2?.text?.slice(0, 240) })

  // ---- 5. cancaft: cancel AFTER takeover receipt does NOT mark ambiguous ----
  await rig.userMail('cancaft', 'CA-START: begin.')
  await rig.waitFor(() => log('cancaft', 'step').some(l => l.step?.wait_steer_ms), { what: 'cancaft waiting for steer', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('cancaft', 'CA-STEER: accepted before cancel.')
  await rig.waitFor(() => log('cancaft', 'steer_apply').some(l => /CA-STEER/.test(l.text ?? '')), { what: 'cancaft steer applied' })
  await rig.tool('boss', 'orgtree_interrupt', { node: 'cancaft' })
  const [ca1] = await rig.waitTurns('cancaft', 1, { timeout: 20000 })
  const caMail = mailByBody('cancaft', 'CA-STEER')
  p.check('cancaft: cancel after takeover receipt keeps CA-STEER delivered (never redelivered as ambiguous)',
    !ca1.error && caMail?.state === 'delivered' && caMail.turn_id === ca1.id && caMail.extra?.agy_acp_ambiguous !== true,
    { turn: ca1, mail: caMail })

  // ---- 6. seq2: strictly serialized 2 batches in order ----
  await rig.userMail('seq2', 'SEQ-START: begin.')
  await rig.waitFor(() => log('seq2', 'step').some(l => l.step?.wait_steer_ms), { what: 'seq2 waiting 1', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('seq2', 'SEQ-B1: first batch.')
  await rig.waitFor(() => log('seq2', 'steer_apply').some(l => /SEQ-B1/.test(l.text ?? '')), { what: 'seq2 B1 applied' })
  await rig.userMail('seq2', 'SEQ-B2: second batch.')
  const [s1] = await rig.waitTurns('seq2', 1, { timeout: 25000 })
  const applied = log('seq2', 'steer_apply').map(l => l.text)
  p.check('seq2: two mid-turn batches delivered strictly in order B1 then B2 in 1 turn',
    !s1.error && rig.turns('seq2').length === 1 && applied.length === 2
    && /SEQ-B1/.test(applied[0]) && /SEQ-B2/.test(applied[1]),
    { turns: rig.turns('seq2').length, applied })

  // ---- 7. dnd: holds non-urgent, steers urgent immediately, delivers held next turn ----
  rig.exec(`UPDATE ot.agents SET dnd_next_turn = true WHERE id = ${ids.dnd}`)
  await rig.userMail('dnd', 'DND-START: quiet turn.')
  await rig.waitFor(() => log('dnd', 'step').some(l => l.step?.wait_steer_ms), { what: 'dnd waiting', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('dnd', 'DND-NORMAL: should wait until after turn.')
  await new Promise(r => setTimeout(r, 800))
  const normalDuring = mailByBody('dnd', 'DND-NORMAL')
  p.check('dnd: non-urgent mail stays pending during DND turn', normalDuring?.state === 'pending', normalDuring)
  await rig.api('POST', `/api/orgs/${rig.org}/nodes/dnd/message`, {
    text: 'DND-URGENT: breaks through DND.',
    urgent: true,
    urgent_reason: 'ACP steer DND proof',
  })
  const dndTurns = await rig.waitTurns('dnd', 2, { timeout: 30000 })
  const urgentRow = mailByBody('dnd', 'DND-URGENT')
  const normalAfter = mailByBody('dnd', 'DND-NORMAL')
  p.check('dnd: urgent mail steered into turn 1; held normal mail delivered in turn 2',
    !dndTurns[0].error && !dndTurns[1].error
    && urgentRow?.state === 'delivered' && urgentRow.turn_id === dndTurns[0].id
    && normalAfter?.state === 'delivered' && normalAfter.turn_id === dndTurns[1].id,
    { urgentRow, normalAfter, turns: dndTurns.map(t => t.id) })

  // ---- 8. notice: passive notice steers mid-turn, does not wake idle ----
  await rig.userMail('notice', 'NOT-IDLE: should not wake idle.', { notice: true })
  await new Promise(r => setTimeout(r, 800))
  p.check('notice: passive notice does not wake an idle ACP seat', rig.turns('notice').length === 0, rig.turns('notice'))
  await rig.userMail('notice', 'NOT-START: wake now.')
  await rig.waitFor(() => log('notice', 'step').some(l => l.step?.wait_steer_ms), { what: 'notice waiting', timeout: SEED_SETTLE_TIMEOUT })
  await rig.userMail('notice', 'NOT-PASSIVE: rides running turn.', { notice: true })
  const [n1] = await rig.waitTurns('notice', 1, { timeout: 25000 })
  const passiveRow = mailByBody('notice', 'NOT-PASSIVE')
  p.check('notice: passive notice steered into running turn',
    !n1.error && passiveRow?.state === 'delivered' && passiveRow.turn_id === n1.id,
    { turn: n1, passiveRow })

  // ---- 9. cap32: 37 pending mails mid-turn capped at <= 32 per batch ----
  await rig.userMail('cap32', 'CAP-START: start before burst.')
  await rig.waitFor(() => log('cap32', 'step').some(l => l.step?.wait_steer_ms), { what: 'cap32 waiting', timeout: SEED_SETTLE_TIMEOUT })
  // Insert 36 pending mails directly in one batch so all 36 wait together when wake fires.
  const values = Array.from({ length: 36 }, (_, i) =>
    `('cap-uid-${i + 1}', (SELECT org_id FROM ot.agents WHERE id = ${ids.cap32}), '@user', 'agent', ${ids.cap32}, 'cap32', 'message', false, 'CAP-ITEM-${String(i + 1).padStart(2, '0')}: payload', '[]'::jsonb, '{}'::jsonb, 'pending', '{}'::jsonb)`
  ).join(',\n')
  rig.exec(`INSERT INTO ot.mail (uid, org_id, sender, recipient_kind, recipient_agent_id, recipient_name, kind, notice, body, attachments, ev, state, extra) VALUES ${values}`)
  await rig.userMail('cap32', 'CAP-ITEM-37: wake burst.')
  const capTurns = await rig.waitFor(() => {
    const rem = rig.one(`SELECT count(*)::int AS n FROM ot.mail WHERE recipient_agent_id = ${ids.cap32} AND state = 'pending'`).n
    const ts = rig.turns('cap32')
    return rem === 0 && ts.length >= 1 && ts.every(t => t.ended_at) ? ts : null
  }, { what: 'cap32 burst to settle', timeout: 35000 })
  const steerPrompts = log('cap32', 'prompt_received').filter(l => l.active_turn)
  const firstCount = (steerPrompts[0]?.text?.match(/CAP-ITEM-/g) ?? []).length
  const totalCount = steerPrompts.reduce((n, l) => n + (l.text?.match(/CAP-ITEM-/g) ?? []).length, 0)
  p.check('cap32: 37-mail mid-turn burst capped at <= 32 in first steer batch and all 37 settle',
    steerPrompts.length >= 2 && firstCount > 0 && firstCount <= 32 && totalCount === 37 && capTurns.every(t => !t.error),
    { steerBatches: steerPrompts.length, firstCount, totalCount, turns: capTurns.length })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|ACP|steer|ambiguous/ })
  return p.summary()
}
