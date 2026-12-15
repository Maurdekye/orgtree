// Proof: every notice class reaches a running turn promptly on every harness
// unless the agent is on DND, and never starts a turn for an idle agent
// (USER 2026-12-15 m6f3c687247a9; @ticket:orgtree/antigravity-acp-seats-audience-change-notice-not).
//   acp:       Antigravity ACP default — explicit audience revoke (exact user repro),
//              unsolicited explicit audience grant, settings/scope change, docket participant,
//              and passive reaction notice (ot.mail_reaction_notices) all steer mid-turn.
//   acpmem:    Antigravity ACP member under project `proj` — inherited audience revoke
//              steers mid-turn when the project's audience is rescinded.
//   acpdnd:    Antigravity ACP with DND on — audience revoke + passive reaction notice stay
//              held during DND, then steer immediately when DND turns off mid-turn.
//   codex:     Codex (sol) — explicit audience revoke + passive reaction notice steer mid-turn.
//   agysj:     Antigravity stream-json override — explicit audience revoke + passive reaction
//              notice steer mid-turn through the PostInvocation hook.
//   claude:    Claude Code (opus) — explicit audience revoke + passive reaction notice arrive
//              at the next PostToolUse tool boundary (and stay held during DND).
//   acpidle:   Idle ACP seat — audience revoke + passive reaction notice never start a turn.
//   codexidle: Idle Codex seat — audience revoke + passive reaction notice never start a turn.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/midturn-notices.mjs

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['boss', 'acp', 'acpmem', 'acpdnd', 'codex', 'agysj', 'claude', 'acpidle', 'codexidle']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Mid-turn notices proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 60, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('midturn-notices')
  rig.scenario({
    agents: {
      acp: {
        turns: [
          {
            name: 'start',
            match: 'ACP-NOTICE-START',
            once: true,
            steps: [
              { text: 'ACP working.' },
              { wait_steer_ms: 15000, min_steers: 1 },
              { wait_steer_ms: 15000, min_steers: 2 },
              { wait_steer_ms: 15000, min_steers: 3 },
              { wait_steer_ms: 15000, min_steers: 4 },
              { wait_steer_ms: 15000, min_steers: 5 },
              { text: 'ACP all five mid-turn notices received.' },
            ],
          },
          { name: 'steered', match: 'rescinded|USER AUDIENCE|configuration|settings|PARTICIPANT|participant|Reaction updates', steps: [{ text: 'ACP ack notice.' }] },
        ],
      },
      acpmem: {
        turns: [
          {
            name: 'start',
            match: 'ACPMEM-START',
            once: true,
            steps: [
              { text: 'ACPMEM working.' },
              { wait_steer_ms: 15000 },
              { text: 'ACPMEM done.' },
            ],
          },
          { name: 'steered', match: 'inherited audience|has ended', steps: [{ text: 'ACPMEM saw inherited revoke.' }] },
        ],
      },
      acpdnd: {
        turns: [
          {
            name: 'start',
            match: 'ACPDND-START',
            once: true,
            steps: [
              { text: 'ACPDND quiet turn.' },
              { wait_steer_ms: 15000 },
              { text: 'ACPDND released.' },
            ],
          },
          { name: 'steered', match: 'rescinded|Reaction updates', steps: [{ text: 'ACPDND saw released notices.' }] },
        ],
      },
      codex: {
        turns: [
          {
            name: 'start',
            match: 'CODEX-START',
            once: true,
            steps: [
              { text: 'Codex working.' },
              { poll_mail: { every_ms: 200, timeout_ms: 15000 } },
              { poll_mail: { every_ms: 200, timeout_ms: 15000 } },
              { text: 'Codex done.' },
            ],
          },
        ],
      },
      agysj: {
        turns: [
          {
            name: 'start',
            match: 'AGYSJ-START',
            once: true,
            steps: [
              { text: 'AGYSJ working.' },
              { poll_mail: { every_ms: 200, timeout_ms: 15000 } },
              { poll_mail: { every_ms: 200, timeout_ms: 15000 } },
              { text: 'AGYSJ done.' },
            ],
          },
        ],
      },
      claude: {
        turns: [
          {
            name: 'start',
            match: 'CLAUDE-START',
            once: true,
            steps: [
              { text: 'Claude working.' },
              { poll_mail: { every_ms: 200, timeout_ms: 15000 } },
              { poll_mail: { every_ms: 200, timeout_ms: 15000 } },
              { text: 'Claude done.' },
            ],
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

  // Hire test seats across all harnesses plus one project (`proj`) with member `acpmem`.
  await rig.op({ op: 'create_project', name: 'proj', parent: 'boss', description: 'Inherited notice project' })
  for (const [name, tier, parent] of [
    ['acp', 'flash', undefined],
    ['acpmem', 'flash', 'proj'],
    ['acpdnd', 'flash', undefined],
    ['codex', 'sol', undefined],
    ['agysj', 'flash', undefined],
    ['claude', 'opus', undefined],
    ['acpidle', 'flash', undefined],
    ['codexidle', 'sol', undefined],
  ]) {
    await rig.op({ op: 'hire', name, parent: parent ?? 'boss', tier, title: `${name} seat` })
  }

  const ids = Object.fromEntries(
    AGENTS.map(n => [n, rig.one(`SELECT id FROM ot.agents WHERE name = '${n}' AND state = 'live'`).id]),
  )
  const orgId = rig.one(`SELECT id FROM ot.orgs WHERE slug = '${rig.org}'`).id

  // Pin `agysj` explicitly to stream-json so both Antigravity transports are proved.
  rig.exec(`UPDATE ot.agents SET extra = coalesce(extra, '{}'::jsonb) || '{"antigravity_transport":"stream-json"}'::jsonb WHERE id = ${ids.agysj}`)

  // Set reaction_wake = 'never' so user reactions deterministically produce passive
  // ot.mail_reaction_notices rows without starting a waking reaction mail.
  await rig.api('POST', `/api/orgs/${rig.org}/settings`, { reaction_wake: 'never' })

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)

  const seedSentMail = (agentName, uid) => {
    rig.exec(`
      INSERT INTO ot.mail (uid, org_id, sender, sender_agent_id, sender_generation, recipient_kind, recipient_name, kind, notice, body, state)
      VALUES ('${uid}', ${orgId}, '${agentName}', ${ids[agentName]}, 1, 'user', '@user', 'message', false, 'Sent by ${agentName} for reaction notice proof.', 'delivered')
    `)
    return uid
  }

  const mailMatching = (agentName, pattern) =>
    rig.sql(`SELECT id, uid, state, notice, turn_id, body, ev->>'variant' AS variant FROM ot.mail WHERE recipient_agent_id = ${ids[agentName]} ORDER BY id`)
      .filter(m => pattern.test(m.body || ''))

  const reactionNoticesFor = (agentName) =>
    rig.sql(`SELECT id, target_uid, emoji, delta, claimed_turn, delivered_turn FROM ot.mail_reaction_notices WHERE recipient_id = ${ids[agentName]} ORDER BY id`)

  const convoRows = (agentName) =>
    rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${ids[agentName]} ORDER BY seq`).map(r => r.body)

  // Pre-grant explicit user audiences (so we can rescind them mid-turn).
  // Mark those pre-setup grant notices as read so turns only see the mid-turn notices under test.
  for (const name of ['acp', 'acpdnd', 'codex', 'agysj', 'claude', 'acpidle', 'codexidle']) {
    await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'grant', node: name, target: 'user', reason: 'pre-setup' })
  }
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'grant', node: 'proj', target: 'user', reason: 'pre-setup project' })
  rig.exec(`UPDATE ot.mail SET state = 'delivered' WHERE org_id = ${orgId} AND notice = true AND state = 'pending'`)

  const rxMail = {}
  for (const name of ['acp', 'acpdnd', 'codex', 'agysj', 'claude', 'acpidle', 'codexidle']) {
    rxMail[name] = seedSentMail(name, `m-rx-${name}`)
  }

  // ---- 0. Idle controls: passive notices must NEVER start a turn ----
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'acpidle', target: 'user' })
  await rig.api('POST', `/api/orgs/${rig.org}/mail/${rxMail.acpidle}/reactions`, { emoji: '👍', op: 'add' })
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'codexidle', target: 'user' })
  await rig.api('POST', `/api/orgs/${rig.org}/mail/${rxMail.codexidle}/reactions`, { emoji: '👍', op: 'add' })
  await new Promise(r => setTimeout(r, 1200))
  p.check('idle controls: audience revoke and passive reaction notice never wake idle ACP or Codex seats',
    rig.turns('acpidle').length === 0 && rig.turns('codexidle').length === 0
    && mailMatching('acpidle', /rescinded/i).some(m => m.state === 'pending')
    && reactionNoticesFor('acpidle').some(r => r.delivered_turn === null),
    { acpTurns: rig.turns('acpidle').length, codexTurns: rig.turns('codexidle').length })

  // ---- 1. Antigravity ACP: 5 distinct notice classes delivered mid-turn ----
  await rig.userMail('acp', 'ACP-NOTICE-START: wait for five mid-turn notices.')
  await rig.waitFor(() => log('acp', 'step').some(l => l.step?.wait_steer_ms), { what: 'acp mid-turn', timeout: SEED_SETTLE_TIMEOUT })

  // 1a. Explicit audience revoke (exact user report!)
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'acp', target: 'user' })
  await rig.waitFor(() => log('acp', 'steer_apply').some(l => /rescinded/i.test(l.text ?? '')), { what: 'acp audience revoke steered', timeout: 10000 })

  // 1b. Unsolicited explicit audience grant
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'grant', node: 'acp', target: 'user', reason: 'mid-turn re-grant' })
  await rig.waitFor(() => log('acp', 'steer_apply').some(l => /USER AUDIENCE|audience with the user|granted you an audience/i.test(l.text ?? '')), { what: 'acp audience grant steered', timeout: 10000 })

  // 1c. Settings/scope change (http/nodes apply_scope_effects -> lifecycle::record)
  await rig.api('POST', `/api/orgs/${rig.org}/nodes/acp/scope`, { tools: { web: false } })
  await rig.waitFor(() => log('acp', 'steer_apply').some(l => /configuration|settings|web/i.test(l.text ?? '')), { what: 'acp scope change steered', timeout: 10000 })

  // 1d. Docket participant added (domain/docket AfterCommit passive notice)
  const createdWork = await rig.tool('boss', 'orgtree_work', {
    action: 'create',
    kind: 'non-code',
    title: 'Mid-turn participant notice test',
    objective: 'Problem: verify docket participant notices steer mid-turn. Solution: add acp as participant.',
    owner: 'boss',
    participants: ['acp'],
  })
  if (!createdWork.ok) throw Error(`orgtree_work create failed: ${createdWork.text}`)
  await rig.waitFor(() => log('acp', 'steer_apply').some(l => /PARTICIPANT on this docket item|added you as a participant/i.test(l.text ?? '')), { what: 'acp docket participant steered', timeout: 10000 })

  // 1e. Passive reaction notice (ot.mail_reaction_notices)
  await rig.api('POST', `/api/orgs/${rig.org}/mail/${rxMail.acp}/reactions`, { emoji: '👍', op: 'add' })
  await rig.waitFor(() => log('acp', 'steer_apply').some(l => /Reaction updates/i.test(l.text ?? '')), { what: 'acp passive reaction steered', timeout: 10000 })

  const [acpTurn] = await rig.waitTurns('acp', 1, { timeout: 20000 })
  const acpRevoke = mailMatching('acp', /rescinded/i).at(-1)
  const acpGrant = mailMatching('acp', /hold an audience with the user/i).at(-1)
  const acpScope = rig.sql(`SELECT id, state, turn_id, ev->>'variant' AS variant FROM ot.mail WHERE recipient_agent_id = ${ids.acp} AND ev->>'variant' = 'access.scope_changed' ORDER BY id`).at(-1)
  const acpDocket = mailMatching('acp', /added you as a participant/i).at(-1)
  const acpRx = reactionNoticesFor('acp').at(-1)
  const acpHasRxCard = convoRows('acp').some(r => r.steered === true && (r.segments || []).some(s => (s.rows || []).some(row => row.kind === 'reaction')))

  p.check('acp: explicit audience revoke delivered mid-turn into running turn 1',
    !acpTurn.error && rig.turns('acp').length === 1 && acpRevoke?.state === 'delivered' && acpRevoke.turn_id === acpTurn.id,
    { turn: acpTurn, acpRevoke })
  p.check('acp: unsolicited audience grant delivered mid-turn into running turn 1',
    acpGrant?.state === 'delivered' && acpGrant.turn_id === acpTurn.id,
    { acpGrant, turnId: acpTurn.id })
  p.check('acp: settings/scope change notice delivered mid-turn into running turn 1',
    acpScope?.state === 'delivered' && acpScope.turn_id === acpTurn.id,
    { acpScope, turnId: acpTurn.id })
  p.check('acp: docket participant passive notice delivered mid-turn into running turn 1',
    acpDocket?.state === 'delivered' && acpDocket.turn_id === acpTurn.id,
    { acpDocket, turnId: acpTurn.id })
  p.check('acp: passive reaction notice delivered mid-turn into running turn 1 with transcript card',
    acpRx?.delivered_turn === acpTurn.id && acpHasRxCard,
    { acpRx, acpHasRxCard, turnId: acpTurn.id })

  // ---- 2. Antigravity ACP: inherited audience delta notice (project revoke) ----
  await rig.userMail('acpmem', 'ACPMEM-START: wait for inherited audience revoke.')
  await rig.waitFor(() => log('acpmem', 'step').some(l => l.step?.wait_steer_ms), { what: 'acpmem mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'proj', target: 'user' })
  const [memTurn] = await rig.waitTurns('acpmem', 1, { timeout: 20000 })
  const memNotice = mailMatching('acpmem', /inherited audience.*ended/i).at(-1)
  p.check('acpmem: inherited project audience revoke delivered mid-turn into running ACP turn',
    !memTurn.error && rig.turns('acpmem').length === 1 && memNotice?.state === 'delivered' && memNotice.turn_id === memTurn.id,
    { memTurn, memNotice })

  // ---- 3. Antigravity ACP DND hold + mid-turn release ----
  rig.exec(`UPDATE ot.agents SET dnd_next_turn = true WHERE id = ${ids.acpdnd}`)
  await rig.userMail('acpdnd', 'ACPDND-START: quiet turn under DND.')
  await rig.waitFor(() => log('acpdnd', 'step').some(l => l.step?.wait_steer_ms), { what: 'acpdnd waiting under DND', timeout: SEED_SETTLE_TIMEOUT })
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'acpdnd', target: 'user' })
  await rig.api('POST', `/api/orgs/${rig.org}/mail/${rxMail.acpdnd}/reactions`, { emoji: '🔥', op: 'add' })
  await new Promise(r => setTimeout(r, 900))
  const dndRevokeHeld = mailMatching('acpdnd', /rescinded/i).at(-1)
  const dndRxHeld = reactionNoticesFor('acpdnd').at(-1)
  p.check('acpdnd: audience revoke and passive reaction notice stay held while DND is on',
    dndRevokeHeld?.state === 'pending' && dndRxHeld?.claimed_turn === null && dndRxHeld?.delivered_turn === null,
    { dndRevokeHeld, dndRxHeld })
  await rig.api('POST', `/api/orgs/${rig.org}/nodes/acpdnd/dnd`, { dnd: false })
  const [dndTurn] = await rig.waitTurns('acpdnd', 1, { timeout: 20000 })
  const dndRevokeAfter = mailMatching('acpdnd', /rescinded/i).at(-1)
  const dndRxAfter = reactionNoticesFor('acpdnd').at(-1)
  p.check('acpdnd: turning DND off mid-turn releases both held audience revoke and reaction notice into turn 1',
    !dndTurn.error && rig.turns('acpdnd').length === 1
    && dndRevokeAfter?.state === 'delivered' && dndRevokeAfter.turn_id === dndTurn.id
    && dndRxAfter?.delivered_turn === dndTurn.id,
    { dndTurn, dndRevokeAfter, dndRxAfter })

  // ---- 4. Codex (sol): audience revoke + passive reaction notice mid-turn ----
  await rig.userMail('codex', 'CODEX-START: wait for mid-turn notices.')
  await rig.waitFor(() => log('codex', 'step').some(l => l.step?.poll_mail), { what: 'codex polling mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'codex', target: 'user' })
  await rig.waitFor(() => log('codex', 'poll_mail').length >= 1 && mailMatching('codex', /rescinded/i).some(m => m.state === 'delivered'), { what: 'codex audience revoke delivered', timeout: 10000 })
  await rig.api('POST', `/api/orgs/${rig.org}/mail/${rxMail.codex}/reactions`, { emoji: '👍', op: 'add' })
  const [codexTurn] = await rig.waitTurns('codex', 1, { timeout: 20000 })
  const codexRevoke = mailMatching('codex', /rescinded/i).at(-1)
  const codexRx = reactionNoticesFor('codex').at(-1)
  p.check('codex: audience revoke and passive reaction notice delivered mid-turn into running turn 1',
    !codexTurn.error && rig.turns('codex').length === 1
    && codexRevoke?.state === 'delivered' && codexRevoke.turn_id === codexTurn.id
    && codexRx?.delivered_turn === codexTurn.id,
    { codexTurn, codexRevoke, codexRx })

  // ---- 5. Antigravity stream-json: audience revoke + passive reaction notice mid-turn ----
  await rig.userMail('agysj', 'AGYSJ-START: wait for mid-turn notices.')
  await rig.waitFor(() => log('agysj', 'step').some(l => l.step?.poll_mail), { what: 'agysj polling mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'agysj', target: 'user' })
  await rig.waitFor(() => log('agysj', 'poll_mail').length >= 1 && mailMatching('agysj', /rescinded/i).some(m => m.state === 'delivered'), { what: 'agysj audience revoke delivered', timeout: 10000 })
  await rig.api('POST', `/api/orgs/${rig.org}/mail/${rxMail.agysj}/reactions`, { emoji: '👍', op: 'add' })
  const [agysjTurn] = await rig.waitTurns('agysj', 1, { timeout: 20000 })
  const agysjRevoke = mailMatching('agysj', /rescinded/i).at(-1)
  const agysjRx = reactionNoticesFor('agysj').at(-1)
  p.check('agysj: audience revoke and passive reaction notice delivered mid-turn via stream-json steer hook',
    !agysjTurn.error && rig.turns('agysj').length === 1
    && agysjRevoke?.state === 'delivered' && agysjRevoke.turn_id === agysjTurn.id
    && agysjRx?.delivered_turn === agysjTurn.id,
    { agysjTurn, agysjRevoke, agysjRx })

  // ---- 6. Claude Code (opus): audience revoke + passive reaction notice mid-turn ----
  await rig.userMail('claude', 'CLAUDE-START: wait for mid-turn notices.')
  await rig.waitFor(() => log('claude', 'step').some(l => l.step?.poll_mail), { what: 'claude polling mid-turn', timeout: SEED_SETTLE_TIMEOUT })
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'revoke', node: 'claude', target: 'user' })
  await rig.waitFor(() => log('claude', 'poll_mail').length >= 1 && mailMatching('claude', /rescinded/i).some(m => m.state === 'delivered'), { what: 'claude audience revoke delivered', timeout: 10000 })
  await rig.api('POST', `/api/orgs/${rig.org}/mail/${rxMail.claude}/reactions`, { emoji: '👍', op: 'add' })
  const [claudeTurn] = await rig.waitTurns('claude', 1, { timeout: 20000 })
  const claudeRevoke = mailMatching('claude', /rescinded/i).at(-1)
  const claudeRx = reactionNoticesFor('claude').at(-1)
  p.check('claude: audience revoke and passive reaction notice delivered mid-turn via PostToolUse hook',
    !claudeTurn.error && rig.turns('claude').length === 1
    && claudeRevoke?.state === 'delivered' && claudeRevoke.turn_id === claudeTurn.id
    && claudeRx?.delivered_turn === claudeTurn.id,
    { claudeTurn, claudeRevoke, claudeRx })

  p.keep(rig, { agents: AGENTS, grep: /audience|notice|steer|reaction|dnd/i })
  return p.summary()
}
