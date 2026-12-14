// Proof: Antigravity (Gemini 4) mid-stream INVALID_ARGUMENT (code 400) fixes
// (docket diagnose-antigravity-neon-turns-die-with-invalid):
//   schema_agy:  Antigravity MCP tools/list omits `items` from `orgtree_work`
//                while keeping flat `kind`/`ref`/`note`, and flat evidence succeeds.
//   schema_cl:   Claude MCP tools/list keeps `items` on `orgtree_work`, and
//                server-side batch `items` evidence stays supported.
//   res400:      mid-stream 400 closes the dead agy process gracefully
//                (codex-graceful-exit), holds project ack-queue job + slot lease,
//                wakes the SAME conversation once with a short flat-evidence note,
//                and recovers cleanly (zero REPORT STALLED).
//   stubborn400: mid-stream 400 on a stubborn agy process that ignores stdin EOF
//                waits gracefully then writes a durable codex-force-kill record
//                (graceful_tried=true) and auto-resumes cleanly.
//   rep400:      2nd mid-stream 400 on the resumed turn stops after 2 turns
//                (no 3rd turn), sends REPORT STALLED to boss, and releases
//                held project ack-queue job + slot lease as today.
//   fresh400:    a fresh user assignment after a prior 2x-400 terminal stop gets
//                its own fresh 1-time auto-resume and recovers cleanly.
//   soft400:     trailing 400 after done + final text still soft-ends cleanly
//                (no error, no 400 auto-resume, no REPORT STALLED).
//   len400:      input_length_refusal 400 is excluded from auto-resume (terminal
//                on turn 1, REPORT STALLED, no 2nd turn).
//   failrec400 / failwake400: injected PG write failure on reservation or resume
//                wake fails toward telling boss (REPORT STALLED, no suppression).
//   cl400 / cx400: Claude (sonnet) and Codex (luna) receiving INVALID_ARGUMENT 400
//                stay untouched (terminal on turn 1, REPORT STALLED, no auto-resume).
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-400.mjs

import fs from 'node:fs'
import path from 'node:path'

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const ERR_400 = 'INVALID_ARGUMENT (code 400): Request contains an invalid argument.'
const ERR_LEN_400 = 'API error: INVALID_ARGUMENT (code 400): input exceeds the maximum length'

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity 400 proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 60, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-400')

  await rig.waitFor(() => rig.sql(`SELECT 1 FROM ot.turns WHERE ended_at IS NULL`).length === 0,
    { what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT })

  // Create a docket item so schema_agy and boss can exercise real flat + batch evidence calls.
  const created = await rig.tool('boss', 'orgtree_work', {
    action: 'create',
    title: 'Antigravity 400 evidence schema check',
    kind: 'code',
    objective: 'Verify flat evidence on Antigravity and server-side batch items back-compat.',
  })
  const slug = /@(?:ticket|item):[^/\s]+\/([a-z0-9-]+)/i.exec(created?.text ?? '')?.[1]
    ?? rig.one(`SELECT slug FROM ot.work_items ORDER BY id DESC LIMIT 1`)?.slug

  // Projects with ack-mode queues + 1 slot each for deterministic holding tests.
  for (let i = 0; i < 2; i++) {
    const proj = ['qres', 'qrep'][i]
    const mk = await rig.tool('boss', 'orgtree_project', {
      action: 'create',
      name: proj,
      index: i,
      description: `Holding test project ${proj}.`,
      settings: { mail_queue: 'ack', slots: 1, turn_end_reminder: false },
    })
    if (!mk?.ok) throw new Error(`create project ${proj} failed: ${mk?.text}`)
  }

  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'stream-json' })
  const BOSS_AGY = ['schema_agy', 'stubborn400', 'fresh400', 'soft400', 'len400', 'failrec400', 'failwake400']
  for (const name of BOSS_AGY) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: 'Antigravity 400 proof seat' })
  }
  await rig.op({ op: 'hire', name: 'res400', parent: 'qres', tier: 'flash', title: '400 auto-resume holding seat' })
  await rig.op({ op: 'hire', name: 'rep400', parent: 'qrep', tier: 'flash', title: '400 repeat terminal seat' })
  await rig.op({ op: 'hire', name: 'schema_cl', parent: 'boss', tier: 'sonnet', title: 'Claude schema control' })
  await rig.op({ op: 'hire', name: 'cl400', parent: 'boss', tier: 'sonnet', title: 'Claude 400 control' })
  await rig.op({ op: 'hire', name: 'cx400', parent: 'boss', tier: 'luna', title: 'Codex 400 control' })

  // Add schema_agy as participant on the docket item so it can record evidence.
  if (slug) {
    await rig.tool('boss', 'orgtree_work', { action: 'participants', slug, add: ['schema_agy'] })
  }

  const ALL_AGENTS = [...BOSS_AGY, 'res400', 'rep400', 'schema_cl', 'cl400', 'cx400']
  const ids = Object.fromEntries(ALL_AGENTS.map(a => [a, rig.agentRow(a)?.id]))
  p.check(`all ${ALL_AGENTS.length} proof agents hired and docket item created`,
    ALL_AGENTS.every(a => ids[a]) && !!slug, { ids, slug })

  // Inject real PostgreSQL write failures for failrec400 and failwake400.
  rig.exec(`
    CREATE OR REPLACE FUNCTION ot._test_agy_400_agents_guard() RETURNS trigger AS $$
    BEGIN
      IF NEW.name = 'failrec400'
         AND (NEW.extra ? 'agy_400_retry')
         AND (NEW.extra->'agy_400_retry' IS DISTINCT FROM OLD.extra->'agy_400_retry') THEN
        RAISE EXCEPTION 'injected agy_400_retry reservation write failure';
      END IF;
      RETURN NEW;
    END;
    $$ LANGUAGE plpgsql;
    DROP TRIGGER IF EXISTS _test_agy_400_agents_guard ON ot.agents;
    CREATE TRIGGER _test_agy_400_agents_guard
      BEFORE UPDATE ON ot.agents
      FOR EACH ROW EXECUTE FUNCTION ot._test_agy_400_agents_guard();

    CREATE OR REPLACE FUNCTION ot._test_agy_400_mail_guard() RETURNS trigger AS $$
    BEGIN
      IF NEW.recipient_name = 'failwake400' AND NEW.client_op LIKE 'agy-400-resume:%' THEN
        RAISE EXCEPTION 'injected agy-400-resume wake write failure';
      END IF;
      RETURN NEW;
    END;
    $$ LANGUAGE plpgsql;
    DROP TRIGGER IF EXISTS _test_agy_400_mail_guard ON ot.mail;
    CREATE TRIGGER _test_agy_400_mail_guard
      BEFORE INSERT ON ot.mail
      FOR EACH ROW EXECUTE FUNCTION ot._test_agy_400_mail_guard();
  `)

  rig.scenario({
    agents: {
      schema_agy: {
        turns: [
          {
            name: 'agy-flat-evidence',
            match: 'PROOF-SCHEMA-AGY',
            once: true,
            steps: [
              {
                tool: 'orgtree_work',
                args: { action: 'evidence', slug, kind: 'note', ref: 'flat-proof', note: 'Flat evidence from Antigravity.' },
              },
              { tool: 'orgtree_status', args: { status: 'done', summary: 'Recorded flat evidence.' } },
              { text: 'Flat evidence recorded.' },
            ],
          },
        ],
      },
      schema_cl: {
        turns: [
          {
            name: 'cl-schema',
            match: 'PROOF-SCHEMA-CL',
            once: true,
            steps: [{ text: 'Claude MCP list captured.' }],
          },
        ],
      },
      res400: {
        turns: [
          {
            name: 'res400-resume-ok',
            match: 'INVALID_ARGUMENT',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'done', summary: 'Recovered after mid-turn 400.' } },
              { text: 'Recovered cleanly after mid-turn 400 on same conversation.' },
            ],
          },
          {
            name: 'res400-first-400',
            match: 'PROOF-400-HOLD-JOB',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'working', summary: 'Working on queued job.' } },
              { text: 'Mid-turn step before 400 abort.' },
              { error: ERR_400 },
            ],
          },
        ],
      },
      stubborn400: {
        turns: [
          {
            name: 'stubborn-resume-ok',
            match: 'INVALID_ARGUMENT',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'done', summary: 'Recovered after forced kill.' } },
              { text: 'Recovered after stubborn process forced kill.' },
            ],
          },
          {
            name: 'stubborn-first-400',
            match: 'PROOF-400-STUBBORN',
            once: true,
            steps: [
              { text: 'Emitting 400 then hanging on stdin EOF.' },
              { error: ERR_400, hang_after_result: true },
            ],
          },
        ],
      },
      rep400: {
        turns: [
          {
            name: 'rep400-second-400',
            match: 'INVALID_ARGUMENT',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'working', summary: 'Still working on retry.' } },
              { text: 'Second 400 on resumed turn.' },
              { error: ERR_400 },
            ],
          },
          {
            name: 'rep400-first-400',
            match: 'PROOF-400-REPEAT-JOB',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'working', summary: 'First attempt on queued job.' } },
              { text: 'First 400 abort.' },
              { error: ERR_400 },
            ],
          },
        ],
      },
      fresh400: {
        turns: [
          {
            name: 'fresh-first-repeat-400',
            match: 'INVALID_ARGUMENT',
            once: true,
            steps: [
              { text: 'First assignment 2nd 400.' },
              { error: ERR_400 },
            ],
          },
          {
            name: 'fresh-second-recover',
            match: 'INVALID_ARGUMENT',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'done', summary: 'Recovered fresh assignment.' } },
              { text: 'Recovered second assignment after fresh 400 auto-resume.' },
            ],
          },
          {
            name: 'fresh-second-assign-400',
            match: 'PROOF-400-FRESH-2',
            once: true,
            steps: [
              { text: 'Fresh assignment hitting 400.' },
              { error: ERR_400 },
            ],
          },
          {
            name: 'fresh-first-assign-400',
            match: 'PROOF-400-FRESH-1',
            once: true,
            steps: [
              { text: 'First assignment 1st 400.' },
              { error: ERR_400 },
            ],
          },
        ],
      },
      soft400: {
        turns: [
          {
            name: 'soft-400',
            match: 'PROOF-400-SOFT',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'done', summary: 'Finished cleanly.' } },
              { text: 'All done cleanly before trailing 400.' },
              { error: 'API error: INVALID_ARGUMENT (code 400): trailing call rejected' },
            ],
          },
        ],
      },
      len400: {
        turns: [
          {
            name: 'len-400',
            match: 'PROOF-400-LEN',
            once: true,
            steps: [
              { text: 'Length refusal.' },
              { error: ERR_LEN_400 },
            ],
          },
        ],
      },
      failrec400: {
        turns: [
          {
            name: 'failrec-400',
            match: 'PROOF-400-FAILREC',
            once: true,
            steps: [
              { text: 'Hitting 400 with broken retry write.' },
              { error: ERR_400 },
            ],
          },
        ],
      },
      failwake400: {
        turns: [
          {
            name: 'failwake-400',
            match: 'PROOF-400-FAILWAKE',
            once: true,
            steps: [
              { text: 'Hitting 400 with broken wake write.' },
              { error: ERR_400 },
            ],
          },
        ],
      },
      cl400: {
        turns: [
          {
            name: 'claude-400',
            match: 'PROOF-400-CL',
            once: true,
            steps: [{ result: { is_error: true, text: ERR_400 } }],
          },
        ],
      },
      cx400: {
        turns: [
          {
            name: 'codex-400',
            match: 'PROOF-400-CX',
            once: true,
            steps: [{ result: { status: 'failed', error: { message: ERR_400 } } }],
          },
        ],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'Default fallback turn.' }] }] },
  })

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const stalledFor = name => rig.sql(
    `SELECT id, body, ev FROM ot.mail WHERE recipient_name = 'boss' AND ev->>'variant' = 'runtime.report_stalled' AND ev->>'report' = '${name}' ORDER BY id`
  )
  const killLogText = () => {
    const f = path.join(rig.data, 'diagnostics', 'logs', 'codex-kills.log')
    return fs.existsSync(f) ? fs.readFileSync(f, 'utf8') : ''
  }

  // Arm slot leases (passive notice:true) + fair_queue listeners for res400 and rep400 BEFORE queuing jobs.
  const resLeaseRes = await rig.tool('res400', 'orgtree_watchdog', { action: 'create', kind: 'slot', target: 'qres', name: 'slot-res', notice: true })
  const repLeaseRes = await rig.tool('rep400', 'orgtree_watchdog', { action: 'create', kind: 'slot', target: 'qrep', name: 'slot-rep', notice: true })
  const resLease = resLeaseRes?.json?.lease
  const repLease = repLeaseRes?.json?.lease
  await rig.tool('res400', 'orgtree_watchdog', { action: 'create', kind: 'fair_queue', target: 'qres', name: 'q-res', batch: 1, once: true })
  await rig.tool('rep400', 'orgtree_watchdog', { action: 'create', kind: 'fair_queue', target: 'qrep', name: 'q-rep', batch: 1, once: true })
  p.check('holding setup: res400 and rep400 each hold a live slot lease', !!resLease && !!repLease, { resLease, repLease })

  // Kick off all cases in parallel.
  await Promise.all([
    rig.userMail('schema_agy', 'PROOF-SCHEMA-AGY: record flat evidence.'),
    rig.userMail('schema_cl', 'PROOF-SCHEMA-CL: list tools.'),
    rig.tool('boss', 'orgtree_message', { to: 'qres', body: 'PROOF-400-HOLD-JOB' }),
    rig.tool('boss', 'orgtree_message', { to: 'qrep', body: 'PROOF-400-REPEAT-JOB' }),
    rig.userMail('stubborn400', 'PROOF-400-STUBBORN: emit 400 and hang on EOF.'),
    rig.userMail('fresh400', 'PROOF-400-FRESH-1: first assignment.'),
    rig.userMail('soft400', 'PROOF-400-SOFT: finish then trailing 400.'),
    rig.userMail('len400', 'PROOF-400-LEN: input length refusal.'),
    rig.userMail('failrec400', 'PROOF-400-FAILREC: broken retry reservation.'),
    rig.userMail('failwake400', 'PROOF-400-FAILWAKE: broken wake mail.'),
    rig.userMail('cl400', 'PROOF-400-CL: claude 400 control.'),
    rig.userMail('cx400', 'PROOF-400-CX: codex 400 control.'),
  ])

  // ---------------------------------------------------------------- (1) Schema omission on AGY vs Claude + server back-compat
  const [[sa1], [sc1]] = await Promise.all([
    rig.waitTurns('schema_agy', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('schema_cl', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])
  const agyMcp = log('schema_agy', 'mcp_ready')[0]
  const agyWorkProps = agyMcp?.work_props ?? []
  const agyEvTool = log('schema_agy', 'tool_result').find(r => r.tool === 'orgtree_work')
  p.check('schema_agy: Antigravity MCP tools/list omits `items` from orgtree_work while keeping kind/ref/note and flat evidence works',
    !sa1.error
      && agyWorkProps.length > 0
      && !agyWorkProps.includes('items')
      && agyWorkProps.includes('kind') && agyWorkProps.includes('ref') && agyWorkProps.includes('note')
      && agyEvTool?.is_error === false,
    { agyWorkProps, agyEvTool })

  const clMcp = log('schema_cl', 'mcp_ready')[0]
  const clWorkProps = clMcp?.work_props ?? []
  p.check('schema_cl: Claude MCP tools/list keeps `items` on orgtree_work unchanged',
    !sc1.error && clWorkProps.includes('items') && clWorkProps.includes('kind'),
    { clWorkProps })

  const batchCompat = await rig.tool('boss', 'orgtree_work', {
    action: 'evidence',
    slug,
    items: [{ kind: 'note', ref: 'batch-compat', note: 'Server-side batch evidence still works.' }],
  })
  p.check('server back-compat: orgtree_work(action="evidence", items=[...]) still succeeds server-side',
    batchCompat?.ok === true, batchCompat)

  // ---------------------------------------------------------------- (2)-(5) Concurrent waits so both GREEN and RED finish fast
  const [resTurns, stubTurns, repPack, freshPack] = await Promise.all([
    rig.waitTurns('res400', 2, { timeout: 25000 }).catch(() => rig.turns('res400')),
    rig.waitTurns('stubborn400', 2, { timeout: 35000 }).catch(() => rig.turns('stubborn400')),
    (async () => {
      const turns = await rig.waitTurns('rep400', 2, { timeout: 25000 }).catch(() => rig.turns('rep400'))
      const stalls = turns.length >= 2
        ? await rig.waitFor(() => {
            const s = stalledFor('rep400')
            return s.length ? s : null
          }, { what: 'rep400 REPORT STALLED after 2nd 400', timeout: 10000 }).catch(() => stalledFor('rep400'))
        : stalledFor('rep400')
      if (turns.length >= 2) await new Promise(r => setTimeout(r, 3000))
      return { turns, stalls, after: rig.turns('rep400') }
    })(),
    (async () => {
      const f1Turns = await rig.waitTurns('fresh400', 2, { timeout: 25000 }).catch(() => rig.turns('fresh400'))
      const f1Stalls = f1Turns.length >= 2
        ? await rig.waitFor(() => {
            const s = stalledFor('fresh400')
            return s.length ? s : null
          }, { what: 'fresh400 first assignment REPORT STALLED', timeout: 10000 }).catch(() => stalledFor('fresh400'))
        : stalledFor('fresh400')
      let fAllTurns = f1Turns
      if (f1Turns.length >= 2) {
        await rig.userMail('fresh400', 'PROOF-400-FRESH-2: fresh user assignment after prior 2x 400 stop.')
        fAllTurns = await rig.waitTurns('fresh400', 4, { timeout: 25000 }).catch(() => rig.turns('fresh400'))
      }
      return { f1Turns, f1Stalls, fAllTurns }
    })(),
  ])

  // ---------------------------------------------------------------- (2) res400: 1x auto-resume, graceful close, holds queue job + slot lease
  const resStarts = log('res400', 'start')
  const resTurnLogs = log('res400', 'turn')
  const resPrompt2 = resTurnLogs[1]?.prompt ?? ''
  const resRow = rig.agentRow('res400')
  const resLeaseRow = rig.one(`SELECT ended_at, end_reason FROM ot.slot_leases WHERE uid = '${resLease}'`)
  const resJobRow = rig.one(`SELECT state, extra FROM ot.mail WHERE recipient_agent_id = (SELECT id FROM ot.agents WHERE name = 'qres') AND body = 'PROOF-400-HOLD-JOB'`)
  const resTakenNotices = rig.sql(`SELECT id, body FROM ot.mail WHERE recipient_agent_id = ${ids.res400} AND body LIKE '%took back what you held%'`)
  const resKills = killLogText()
  p.check('res400: mid-stream 400 closes agy gracefully, resumes same conversation with flat-evidence note, and recovers with zero REPORT STALLED',
    resTurns.length === 2
      && !!resTurns[0].error && /queued one automatic resume/i.test(resTurns[0].error ?? '')
      && !resTurns[1].error
      && resStarts.length >= 2 && resStarts[1].resumed === true && resStarts[1].conversation === resStarts[0].conversation
      && /400/.test(resPrompt2) && /before.*tool/i.test(resPrompt2) && /flat/i.test(resPrompt2) && /evidence/i.test(resPrompt2)
      && stalledFor('res400').length === 0
      && !resRow?.extra?.agy_400_retry
      && /codex-graceful-exit.*agent res400.*Antigravity mid-turn INVALID_ARGUMENT \(400\)/.test(resKills),
    {
      turns: resTurns,
      starts: resStarts.map(s => ({ pid: s.pid, resumed: s.resumed, conversation: s.conversation })),
      prompt2: resPrompt2.slice(0, 320),
      stalls: stalledFor('res400').length,
      extra400: resRow?.extra?.agy_400_retry ?? null,
      gracefulMatch: /codex-graceful-exit.*agent res400/.test(resKills),
    })
  p.check('res400: holds project ack-queue job AND concurrency slot lease across the 400 auto-resume (no release_after_death)',
    resLeaseRow?.ended_at == null
      && resJobRow?.extra?.claimed?.by === 'res400'
      && resTakenNotices.length === 0,
    { lease: resLeaseRow, job: resJobRow, takenNotices: resTakenNotices })

  // ---------------------------------------------------------------- (3) stubborn400: durable forced-kill record when agy refuses stdin EOF
  const stubStarts = log('stubborn400', 'start')
  const stubKills = killLogText()
  p.check('stubborn400: stubborn agy after 400 writes durable codex-force-kill (graceful_tried=true) and auto-resumes on same conversation',
    stubTurns.length === 2
      && !!stubTurns[0].error
      && !stubTurns[1].error
      && stubStarts.length >= 2 && stubStarts[1].resumed === true && stubStarts[1].conversation === stubStarts[0].conversation
      && stalledFor('stubborn400').length === 0
      && /codex-force-kill.*agent stubborn400.*Antigravity mid-turn INVALID_ARGUMENT \(400\).*graceful_tried=true/.test(stubKills),
    {
      turns: stubTurns,
      starts: stubStarts.map(s => ({ pid: s.pid, resumed: s.resumed, conversation: s.conversation })),
      stalls: stalledFor('stubborn400').length,
      forceKillMatch: /codex-force-kill.*agent stubborn400/.test(stubKills),
    })

  // ---------------------------------------------------------------- (4) rep400: 2nd 400 escalates terminally and releases holdings
  const { turns: repTurns, stalls: repStalls, after: repAfter } = repPack
  const repDoor = repStalls[0]?.ev?.door ?? ''
  const repLeaseRow = rig.one(`SELECT ended_at, end_reason FROM ot.slot_leases WHERE uid = '${repLease}'`)
  const repJobRow = rig.one(`SELECT state, extra FROM ot.mail WHERE recipient_agent_id = (SELECT id FROM ot.agents WHERE name = 'qrep') AND body = 'PROOF-400-REPEAT-JOB'`)
  const repTakenNotices = rig.sql(`SELECT id, body FROM ot.mail WHERE recipient_agent_id = ${ids.rep400} AND body LIKE '%took back what you held%'`)
  p.check('rep400: 2nd 400 on resumed turn stops at exactly 2 turns, reports REPORT STALLED, and releases held slot + queue job',
    repTurns.length === 2
      && repAfter.length === 2
      && repStalls.length === 1
      && /last status: working at /i.test(repDoor)
      && repLeaseRow?.ended_at != null && repLeaseRow?.end_reason === 'turn ended abnormally'
      && !repJobRow?.extra?.claimed
      && repTakenNotices.length >= 1,
    { turns: repAfter, stalls: repStalls.length, door: repDoor, lease: repLeaseRow, job: repJobRow, takenNotices: repTakenNotices.length })

  // ---------------------------------------------------------------- (5) fresh400: fresh user assignment gets its own 1x allowance
  const { f1Turns, f1Stalls, fAllTurns } = freshPack
  p.check('fresh400: fresh user assignment after prior 2x-400 stop gets its own 1x auto-resume and recovers cleanly',
    f1Turns.length === 2
      && f1Stalls.length === 1
      && fAllTurns.length === 4
      && !!fAllTurns[2].error && /queued one automatic resume/i.test(fAllTurns[2].error ?? '')
      && !fAllTurns[3].error
      && stalledFor('fresh400').length === 1,
    { firstStalls: f1Stalls.length, finalStalls: stalledFor('fresh400').length, turns: fAllTurns })

  // ---------------------------------------------------------------- (6) soft400 & len400 exclusions
  const [[sf1], [ln1]] = await Promise.all([
    rig.waitTurns('soft400', 1, { timeout: 30000 }),
    rig.waitTurns('len400', 1, { timeout: 30000 }),
  ])
  const lnStalls = await rig.waitFor(() => {
    const s = stalledFor('len400')
    return s.length ? s : null
  }, { what: 'len400 REPORT STALLED', timeout: 10000 }).catch(() => stalledFor('len400'))
  await new Promise(r => setTimeout(r, 2000))
  const sfWakes = rig.sql(`SELECT id FROM ot.mail WHERE recipient_agent_id = ${ids.soft400} AND client_op LIKE 'agy-400-resume:%'`)
  const lnWakes = rig.sql(`SELECT id FROM ot.mail WHERE recipient_agent_id = ${ids.len400} AND client_op LIKE 'agy-400-resume:%'`)
  p.check('soft400: is_soft_trailing_end 400 still soft-ends with zero error, zero auto-resume, and zero REPORT STALLED',
    !sf1.error && rig.turns('soft400').length === 1 && sfWakes.length === 0 && stalledFor('soft400').length === 0,
    { turn: sf1, turns: rig.turns('soft400').length, wakes: sfWakes.length, stalls: stalledFor('soft400').length })
  p.check('len400: input_length_refusal 400 is excluded from auto-resume and escalates terminally on turn 1',
    !!ln1.error && rig.turns('len400').length === 1 && lnWakes.length === 0 && lnStalls.length === 1,
    { turn: ln1, turns: rig.turns('len400').length, wakes: lnWakes.length, stalls: lnStalls.length })

  // ---------------------------------------------------------------- (7) failrec400 & failwake400: DB failure tells boss
  const [[fr1], [fw1]] = await Promise.all([
    rig.waitTurns('failrec400', 1, { timeout: 30000 }),
    rig.waitTurns('failwake400', 1, { timeout: 30000 }),
  ])
  const [frStalls, fwStalls] = await Promise.all([
    rig.waitFor(() => { const s = stalledFor('failrec400'); return s.length ? s : null },
      { what: 'failrec400 REPORT STALLED', timeout: 10000 }).catch(() => stalledFor('failrec400')),
    rig.waitFor(() => { const s = stalledFor('failwake400'); return s.length ? s : null },
      { what: 'failwake400 REPORT STALLED', timeout: 10000 }).catch(() => stalledFor('failwake400')),
  ])
  await new Promise(r => setTimeout(r, 2000))
  p.check('failrec400 & failwake400: injected reservation/wake write failures escalate to REPORT STALLED with no silent suppression',
    !!fr1.error && /automatic resume failed/i.test(fr1.error ?? '') && rig.turns('failrec400').length === 1 && frStalls.length === 1
      && !!fw1.error && /automatic resume failed/i.test(fw1.error ?? '') && rig.turns('failwake400').length === 1 && fwStalls.length === 1,
    {
      failrec: { error: fr1.error, turns: rig.turns('failrec400').length, stalls: frStalls.length },
      failwake: { error: fw1.error, turns: rig.turns('failwake400').length, stalls: fwStalls.length },
    })

  // ---------------------------------------------------------------- (8) cl400 & cx400: other lanes untouched
  const [[cl1], [cx1]] = await Promise.all([
    rig.waitTurns('cl400', 1, { timeout: 30000 }),
    rig.waitTurns('cx400', 1, { timeout: 30000 }),
  ])
  const [clStalls, cxStalls] = await Promise.all([
    rig.waitFor(() => { const s = stalledFor('cl400'); return s.length ? s : null },
      { what: 'cl400 REPORT STALLED', timeout: 10000 }).catch(() => stalledFor('cl400')),
    rig.waitFor(() => { const s = stalledFor('cx400'); return s.length ? s : null },
      { what: 'cx400 REPORT STALLED', timeout: 10000 }).catch(() => stalledFor('cx400')),
  ])
  await new Promise(r => setTimeout(r, 2000))
  const clWakes = rig.sql(`SELECT id FROM ot.mail WHERE recipient_agent_id = ${ids.cl400} AND client_op LIKE 'agy-400-resume:%'`)
  const cxWakes = rig.sql(`SELECT id FROM ot.mail WHERE recipient_agent_id = ${ids.cx400} AND client_op LIKE 'agy-400-resume:%'`)
  p.check('cl400 & cx400: Claude and Codex lanes stay untouched on INVALID_ARGUMENT 400 (terminal on turn 1, no auto-resume)',
    !!cl1.error && rig.turns('cl400').length === 1 && clWakes.length === 0 && clStalls.length === 1
      && !!cx1.error && rig.turns('cx400').length === 1 && cxWakes.length === 0 && cxStalls.length === 1,
    {
      cl: { error: cl1.error, turns: rig.turns('cl400').length, wakes: clWakes.length, stalls: clStalls.length },
      cx: { error: cx1.error, turns: rig.turns('cx400').length, wakes: cxWakes.length, stalls: cxStalls.length },
    })

  p.keep(rig, { agents: ALL_AGENTS, grep: /agy|Agy|INVALID_ARGUMENT|codex-graceful-exit|codex-force-kill|report_stalled|agy-400-resume/ })
  return p.summary()
}
