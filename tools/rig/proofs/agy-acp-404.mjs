// Proof: an Antigravity API error that `agy acp` renders as the turn's last
// assistant text, then answers the prompt with a plain `end_turn`, is a turn
// error, never a clean finish (docket antigravity-a-mid-turn-not-found-code-404-shown-a).
// Live 2026-12-18 agy's own log read "transport error (NotFound, HTTP 404) ...
// NOT_FOUND (code 404): Requested entity was not found." and the ACP stream
// carried "⚠ NOT_FOUND (code 404): Requested entity was not found." as text;
// Orgtree ended the turn with no error and no retry.
//   nf404:    the 404 text ends turn 1 as an error with one automatic resume on
//             the same conversation; the resume notice names NOT_FOUND; the
//             resumed turn finishes cleanly; the boss gets no REPORT STALLED.
//   rep404:   a second 404 on the resumed turn stops (no third turn) and the
//             boss gets REPORT STALLED.
//   deny403:  "⚠ PERMISSION_DENIED (code 403)" is a turn error with no
//             automatic resume.
//   warn:     an ordinary answer that starts with ⚠ is still a clean finish.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-404.mjs

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const NF = '⚠ NOT_FOUND (code 404): Requested entity was not found.'
const DENIED = '⚠ PERMISSION_DENIED (code 403): The caller does not have permission.'
const AGENTS = ['nf404', 'rep404', 'deny403', 'warn']

export default async function (rig) {
  const p = new Proof('agy-acp-404')
  rig.scenario({
    agents: {
      nf404: {
        turns: [
          {
            name: 'nf-resumed',
            match: 'NOT_FOUND (code 404)',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'done', summary: 'Recovered after the 404.' } },
              { text: 'Recovered on the same conversation.' },
            ],
          },
          {
            name: 'nf-first',
            match: 'PROOF-404-RESUME',
            once: true,
            steps: [
              { tool: 'orgtree_status', args: { status: 'working', summary: 'Working.' } },
              { text: 'Reading the files first.' },
              { text: NF },
            ],
          },
        ],
      },
      rep404: {
        turns: [
          { name: 'rep-resumed', match: 'NOT_FOUND (code 404)', once: true, steps: [{ text: 'Trying again.' }, { text: NF }] },
          { name: 'rep-first', match: 'PROOF-404-REPEAT', once: true, steps: [{ text: 'Starting.' }, { text: NF }] },
        ],
      },
      deny403: {
        turns: [{ name: 'deny', match: 'PROOF-403', once: true, steps: [{ text: 'Starting.' }, { text: DENIED }] }],
      },
      warn: {
        turns: [{ name: 'warn', match: 'PROOF-WARN', once: true, steps: [{ text: '⚠ Careful: this step deletes the build folder.' }] }],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  const rt = await rig.api('GET', '/api/app-settings/runtime')
  p.check('Antigravity runs on ACP', rt?.antigravity_transport === 'acp', rt)

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: 'Antigravity ACP 404 proof seat' })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a)?.id]))
  p.check('four flash seats hired', AGENTS.every(a => ids[a]), ids)
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const stalledFor = name => rig.sql(
    `SELECT id FROM ot.mail WHERE recipient_name = 'boss' AND ev->>'variant' = 'runtime.report_stalled' AND ev->>'report' = '${name}' ORDER BY id`
  )
  const settle = ms => new Promise(r => setTimeout(r, ms))

  await Promise.all([
    rig.userMail('nf404', 'PROOF-404-RESUME: please do the work.'),
    rig.userMail('rep404', 'PROOF-404-REPEAT: please do the work.'),
    rig.userMail('deny403', 'PROOF-403: please do the work.'),
    rig.userMail('warn', 'PROOF-WARN: please do the work.'),
  ])

  const [nf, rep, deny, warn] = await Promise.all([
    rig.waitTurns('nf404', 2, { timeout: 30000 }).catch(() => rig.turns('nf404')),
    rig.waitTurns('rep404', 2, { timeout: 30000 }).catch(() => rig.turns('rep404')),
    rig.waitTurns('deny403', 1, { timeout: 30000 }).catch(() => rig.turns('deny403')),
    rig.waitTurns('warn', 1, { timeout: 30000 }).catch(() => rig.turns('warn')),
  ])
  // room for a wrong third turn or a late stall notice to show up
  await settle(5000)

  // ---------------------------------------------------------------- nf404
  const nfPrompts = log('nf404', 'prompt_received')
  const nfStarts = log('nf404', 'start')
  p.check('nf404: the 404 text ends turn 1 as an error, never a clean finish',
    /NOT_FOUND \(code 404\)/.test(nf[0]?.error ?? '') && /queued one automatic resume/.test(nf[0]?.error ?? ''),
    { error: nf[0]?.error })
  p.check('nf404: one automatic resume whose notice names NOT_FOUND, and it finishes cleanly',
    nf.length === 2 && rig.turns('nf404').length === 2 && nf[1]?.ended_at && !nf[1]?.error
      && /NOT_FOUND \(code 404\)/.test(nfPrompts.at(-1)?.text ?? ''),
    { turns: rig.turns('nf404').map(t => t.error), prompt: (nfPrompts.at(-1)?.text ?? '').slice(0, 200) })
  const nfResumes = log('nf404', 'recv').filter(l => l.line?.method === 'session/resume' || l.line?.method === 'session/load')
  const sid = rig.agentRow('nf404')?.session_id
  p.check('nf404: the resume goes on with the same conversation',
    nfStarts.length === 2 && nfResumes.some(l => l.line?.params?.sessionId === sid),
    { starts: nfStarts.length, sid, resumes: nfResumes.map(l => l.line?.params?.sessionId) })
  p.check('nf404: no REPORT STALLED for a resumed 404', stalledFor('nf404').length === 0, stalledFor('nf404'))

  // ---------------------------------------------------------------- rep404
  const repStalls = await rig.waitFor(() => {
    const s = stalledFor('rep404')
    return s.length ? s : null
  }, { what: 'rep404 REPORT STALLED', timeout: 10000 }).catch(() => stalledFor('rep404'))
  p.check('rep404: a second 404 stops without a third turn and reports the stall',
    rig.turns('rep404').length === 2 && /repeated after automatic resume/.test(rep[1]?.error ?? '') && repStalls.length === 1,
    { turns: rig.turns('rep404').map(t => t.error), stalls: repStalls.length })

  // ---------------------------------------------------------------- deny403
  p.check('deny403: another API status is a turn error with no automatic resume',
    /PERMISSION_DENIED \(code 403\)/.test(deny[0]?.error ?? '') && !/automatic resume/.test(deny[0]?.error ?? '')
      && rig.turns('deny403').length === 1,
    { turns: rig.turns('deny403').map(t => t.error) })

  // ---------------------------------------------------------------- warn
  p.check('warn: an ordinary answer beginning with the warning sign stays a clean finish',
    warn.length === 1 && warn[0]?.ended_at && !warn[0]?.error && rig.turns('warn').length === 1,
    { turns: rig.turns('warn').map(t => t.error) })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|ACP|404|NOT_FOUND|resume/ })
  return p.summary()
}
