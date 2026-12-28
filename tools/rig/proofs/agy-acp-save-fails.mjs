// Proof: when the database refuses an Antigravity ACP text row, the text is still saved exactly once and
// complete, the event behind it (tool call, mail receipt, turn end) is processed, and mail comes once.
// A trigger refuses the first N saves of a text holding SAVEFAIL<N>; its count survives the rollback.
// N=1: the save tried again at once succeeds. N=2: the text waits for the next block or the turn's end.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-save-fails.mjs

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['first', 'end1', 'end2', 'mail1', 'mail2', 'tool2', 'cut1']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP refused saves proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

/** The next saves of an assistant text with SAVEFAIL<n> are refused n times, counted per agent. */
export function refuseSaves(rig, ids) {
  for (const id of ids) rig.exec(`CREATE SEQUENCE ot.rig_refused_${id}`)
  rig.exec(`CREATE FUNCTION ot.rig_refuse() RETURNS trigger LANGUAGE plpgsql AS $f$
    DECLARE n int := substring(NEW.body->>'text' from 'SAVEFAIL([0-9])')::int;
    BEGIN
      IF n IS NOT NULL AND NEW.body->>'role' = 'assistant' AND nextval('ot.rig_refused_' || NEW.agent_id) <= n THEN
        RAISE EXCEPTION 'rig: this save is refused';
      END IF;
      RETURN NEW;
    END $f$`)
  rig.exec('CREATE TRIGGER rig_refuse BEFORE INSERT ON ot.convo FOR EACH ROW EXECUTE FUNCTION ot.rig_refuse()')
}

const answer = n => ({ turns: [{ name: 'end', match: 'GO', once: true, steps: [
  { text: `Final answer SAVEFAIL${n}.`, message_id: 'step-1', chunk: 8, delay_ms: 20 },
] }] })
const mail = n => ({ turns: [
  { name: 'start', match: 'GO', once: true, steps: [
    { text: `Before the mail SAVEFAIL${n}.`, message_id: 'step-1', chunk: 8, delay_ms: 20 },
    { wait_steer_ms: 15000 },
  ] },
  { name: 'mid', match: 'MID-MAIL', steps: [{ text: 'After the mail.', message_id: 'step-2', chunk: 8, delay_ms: 20 }] },
] })

export default async function (rig) {
  const p = new Proof('agy-acp-save-fails')
  rig.scenario({
    agents: {
      end1: answer(1), end2: answer(2), mail1: mail(1), mail2: mail(2),
      tool2: { turns: [{ name: 'tool', match: 'GO', once: true, steps: [
        { text: 'Before the tool SAVEFAIL2.', message_id: 'step-1', chunk: 8, delay_ms: 20 },
        { tool: 'run_command', id: 'call-1', args: { CommandLine: 'dir' }, run_ms: 100, result: 'file.txt' },
        { text: 'After the tool.', message_id: 'step-2', chunk: 8, delay_ms: 20 },
      ] }] },
      cut1: { turns: [{ name: 'cut', match: 'GO', once: true, steps: [
        { text: 'Cut off SAVEFAIL1 here', message_id: 'step-1', chunk: 8, delay_ms: 20 },
        { sleep_ms: 30000 },
      ] }] },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })
  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })
  for (const name of AGENTS) await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP refused save ${name}` })
  const ids = Object.fromEntries(AGENTS.map(a => [a, Number(rig.agentRow(a).id)]))

  refuseSaves(rig, Object.values(ids))

  const rows = name => rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${ids[name]} ORDER BY seq`)
  const said = (name, text) => rows(name).filter(r => r.body?.role === 'assistant' && (r.body?.text ?? '').includes(text))
  const tries = name => Number(rig.sql(`SELECT CASE WHEN is_called THEN last_value ELSE 0 END AS n FROM ot.rig_refused_${ids[name]}`)[0].n)
  const turn = async name => {
    try { return (await rig.waitTurns(name, 1, { timeout: 25000 }))[0] } catch (e) { return { error: `the turn stayed open: ${e.message}` } }
  }
  const brief = name => rows(name).map(r => [Number(r.seq), r.body.role, r.body.assistant_state ?? null, String(r.body.text ?? '').slice(0, 60), (r.body.tools ?? []).length])

  // the first turn of a run may wait a minute for the sign-in helper; the time limits below must not
  await rig.userMail('first', 'Say OK.')
  await rig.waitTurns('first', 1, { timeout: SEED_SETTLE_TIMEOUT })

  for (const [name, n] of [['end1', 1], ['end2', 2]]) {
    await rig.userMail(name, 'GO')
    const t = await turn(name)
    const r = said(name, 'SAVEFAIL')
    p.check(`${name}: the turn ends, and its answer refused ${n}x is saved once, whole and not as partial`,
      !t.error && tries(name) === n + 1 && r.length === 1 && r[0].body.text === `Final answer SAVEFAIL${n}.` && !r[0].body.assistant_state,
      { error: t.error, tries: tries(name), rows: brief(name) })
  }

  for (const [name, n] of [['mail1', 1], ['mail2', 2]]) {
    await rig.userMail(name, 'GO')
    await rig.waitFor(async () => ((await rig.api('GET', `/api/orgs/${rig.org}/nodes/${name}/chat?last=50`)).transient ?? [])
      .some(r => r.kind === 'draft' && r.text.includes(`SAVEFAIL${n}.`)), { what: `${name} text before the mail`, timeout: SEED_SETTLE_TIMEOUT, every: 50 })
    await rig.userMail(name, 'MID-MAIL')
    const t = await turn(name)
    await new Promise(r => setTimeout(r, 1500))   // a second delivery would start another turn
    const before = said(name, 'SAVEFAIL'), after = said(name, 'After the mail.')
    const got = rows(name).filter(r => r.body?.role === 'user' && JSON.stringify(r.body).includes('MID-MAIL'))
    const turns = rig.sql(`SELECT id FROM ot.turns WHERE agent_id = ${ids[name]}`).length
    const open = rig.sql(`SELECT id FROM ot.mail WHERE recipient_agent_id = ${ids[name]} AND state IN ('pending','delivering')`).length
    p.check(`${name}: text refused ${n}x before mail is saved once on its own, and the mail is delivered once in the same turn`,
      !t.error && before.length === 1 && before[0].body.text === `Before the mail SAVEFAIL${n}.` && !before[0].body.assistant_state
      && after.length === 1 && after[0].body.text === 'After the mail.' && got.length === 1 && turns === 1 && open === 0
      && Number(got[0].seq) < Number(after[0].seq) && Number(before[0].seq) < Number(after[0].seq)
      && (n > 1 || Number(before[0].seq) < Number(got[0].seq)),
      { error: t.error, tries: tries(name), turns, open, rows: brief(name) })
  }

  await rig.userMail('tool2', 'GO')
  const t = await turn('tool2')
  const chips = rows('tool2').flatMap(r => r.body.tools ?? []).filter(c => c.id === 'call-1')
  p.check('tool2: text refused twice before a tool call is saved once, and the tool call keeps its row and result',
    !t.error && said('tool2', 'SAVEFAIL').length === 1 && said('tool2', 'After the tool.').length === 1
    && chips.length === 1 && String(chips[0].result).includes('file.txt'),
    { error: t.error, chips, rows: brief('tool2') })

  await rig.userMail('cut1', 'GO')
  await rig.waitFor(async () => ((await rig.api('GET', `/api/orgs/${rig.org}/nodes/cut1/chat?last=50`)).transient ?? [])
    .some(r => r.kind === 'draft' && r.text.includes('here')), { what: 'cut1 text', timeout: SEED_SETTLE_TIMEOUT, every: 50 })
  await rig.tool('boss', 'orgtree_interrupt', { node: 'cut1' })
  const c = await turn('cut1')
  const cut = said('cut1', 'SAVEFAIL')
  p.check('cut1: an interrupted text whose save is refused once is saved once, as partial',
    !c.error && cut.length === 1 && cut[0].body.assistant_state === 'partial' && cut[0].body.interrupted === true,
    { error: c.error, rows: brief('cut1') })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|ACP|saved|unfinished/ })
  return p.summary()
}
