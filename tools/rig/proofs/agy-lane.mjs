// Proof: the Antigravity lane's turn paths, on the fake `agy` (stream-json
// print mode). The fake works like the CLI from the agent's folder: orgtree
// tools through the workspace plugin's MCP server (the engine's mcp-bridge
// over its named pipe), the rights and mail hooks from .agents/hooks.json.
//   providers: Antigravity installed and signed in (the rig's agy.exe).
//   gia:  a normal turn: a response, an orgtree tool through the bridge, a
//         native tool; tokens summed over the responses; after an engine
//         restart the next turn resumes her conversation.
//   hal:  mail that arrives mid-turn goes in through the PostInvocation hook
//         (agy-steer): one turn, the mail delivered in it.
//   ivo:  a seat without shell rights: the PreToolUse hook (agy-hook) denies
//         run_command, and the turn books the denial.
//   jen:  an interrupt ends the process tree; the next mail runs a turn.
//   kai:  the CLI dies mid-turn: connection freeze, the retry resumes the
//         conversation with the retry banner.
//   lia:  a quota wall: a limit freeze until its own "Resets in" countdown,
//         keeping the request (resume_texts).
//   nia:  the same countdown again while its deadline is ahead keeps that
//         deadline (3.x anchor-once), it does not move it.
//   ora:  the same countdown again after its deadline passed is stale: only
//         the 5-minute probe floor; a completed turn forgets the wall.
//   pia:  "limit" with "quota"/"exceeded" is a usage limit (3.x words).
//   max:  init names another model than the pinned one: the turn is refused.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-lane.mjs

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['gia', 'hal', 'ivo', 'jen', 'kai', 'lia', 'max', 'nia', 'ora', 'pia']
// the wall as 3.x measured it from the CLI (supervisor.py, D-209; antigravity_limits)
const QUOTA = 'Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h53m47s.'
const SHORT = 'Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3s.'

export default async function (rig) {
  const p = new Proof('agy-lane')
  rig.scenario({
    agents: {
      gia: { turns: [
        { name: 'again', match: 'PROOF-AGAIN', steps: [{ text: 'Back after the restart.' }] },
        { name: 'hello', match: 'PROOF-HELLO', steps: [
          { text: 'Hi from gia on the Antigravity lane.' },
          { tool: 'orgtree_chart', args: {}, expect: 'boss' },
          { tool: 'run_command', args: { CommandLine: 'dir', Cwd: '.' }, result: 'a.txt' },
          { usage: { input: 3000, cached: 2000, output: 50 } },
          { text: 'Done.' },
        ] },
      ] },
      hal: { turns: [{ name: 'steered', match: 'STEER-1', once: true, steps: [
        { text: 'Working on it.' },
        { poll_mail: { every_ms: 300, timeout_ms: 20000 } },
        { text: 'Thanks, I have the extra note.' },
      ] }] },
      ivo: { turns: [{ name: 'shell', match: 'PROOF-SHELL', steps: [
        { tool: 'run_command', args: { CommandLine: 'del *', Cwd: '.' }, result: 'should not run' },
        { text: 'I may not use the shell.' },
      ] }] },
      jen: { turns: [{ name: 'long', match: 'PROOF-INT', once: true, steps: [{ text: 'Starting a long job.' }, { sleep_ms: 60000 }, { text: 'NEVER-SAID' }] }] },
      kai: { turns: [
        { name: 'retry', match: 'being retried', steps: [{ text: 'Recovered, continuing.' }] },
        { name: 'die', match: 'PROOF-EXIT', once: true, steps: [{ text: 'Starting.' }, { exit: 1 }] },
      ] },
      lia: { turns: [{ name: 'quota', match: 'PROOF-QUOTA', once: true, steps: [{ text: 'Let me look.' }, { error: QUOTA }] }] },
      max: { turns: [{ name: 'other-model', match: 'PROOF-PIN', once: true, steps: [{ init_model: 'gemini-9-unpinned' }, { text: 'Hello.' }] }] },
      nia: { turns: [{ name: 'quota', match: 'PROOF-REPEAT', times: 2, steps: [{ text: 'Let me look.' }, { error: QUOTA }] }] },
      ora: { turns: [{ name: 'quota', match: 'PROOF-STALE', times: 2, steps: [{ text: 'Let me look.' }, { error: SHORT }] }] },
      pia: { turns: [{ name: 'quota', match: 'PROOF-WORDS', once: true, steps: [{ text: 'Let me look.' },
        { error: 'Daily quota exceeded for this model; the limit lifts tomorrow.' }] }] },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })
  await rig.waitFor(() => rig.sql(`SELECT 1 FROM ot.turns WHERE ended_at IS NULL`).length === 0, { what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT })
  await rig.waitFor(async () => !(await rig.api('GET', '/api/providers')).checking, { what: 'initial provider discovery', timeout: 30000 })

  const prov = await rig.api('GET', '/api/providers')
  const agy = (prov?.providers ?? []).find(x => x.id === 'google')
  p.check('providers: Antigravity installed (the rig\'s agy.exe) and signed in', agy?.status?.installed && agy.status.connected
    && agy.status.source === 'rig' && agy.hire_enabled, agy?.status)
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'stream-json' })
  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: 'Antigravity rig agent',
                   ...(name === 'ivo' ? { tools: { bash: false } } : {}) })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a)?.id]))
  p.check('seven flash agents hired on the Antigravity lane', AGENTS.every(a => ids[a]), ids)
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const convo = (agent, after = 0) => rig.sql(`SELECT body FROM ot.convo WHERE agent_id = ${ids[agent]} AND seq > ${after} ORDER BY seq`).map(r => r.body)
  const mailRow = text => rig.one(`SELECT id, state, turn_id FROM ot.mail WHERE body LIKE '${text.replace(/'/g, "''")}%' ORDER BY id DESC LIMIT 1`)

  // kai first: his retry waits ~30 s while the rest runs
  await rig.userMail('kai', 'PROOF-EXIT: please start the work.')

  // ---------------------------------------------------------------- gia: a normal turn
  const giaBefore = rig.one(`SELECT coalesce(max(seq), 0) AS seq FROM ot.convo WHERE agent_id = ${ids.gia}`).seq
  await rig.userMail('gia', 'PROOF-HELLO: please say hi.')
  const [g1] = await rig.waitTurns('gia', 1)
  const row1 = rig.one(`SELECT * FROM ot.turns WHERE id = ${g1.id}`)
  p.check('gia: the turn completed without error', !row1.error && !row1.killed, row1.error)
  p.check('gia: tokens summed over her two responses (1200+3000 in, 900+2000 cached, 9+50 out)',
    row1.input_tokens === 4200 && row1.cache_read === 2900 && row1.toks === 59, { input: row1.input_tokens, cached: row1.cache_read, out: row1.toks })
  p.check('gia: priced as gemini-3.8-flash', row1.model === 'gemini-3.8-flash' && Number(row1.cost_usd) > 0 && row1.cost_source === 'priced',
    { model: row1.model, cost: row1.cost_usd, source: row1.cost_source })
  const mcp = log('gia', 'mcp_ready')[0]
  const chartRes = log('gia', 'tool_result').find(l => l.tool === 'orgtree_chart')
  p.check('gia: the orgtree tools reached the CLI through the workspace plugin (mcp-bridge over the pipe)', /orgtree-engine\.exe$/i.test(mcp?.command ?? '')
    && mcp.tools > 30 && chartRes?.ok === true, { mcp, chart: chartRes && String(chartRes.text).slice(0, 80) })
  // Both lanes use codex_row: tools after reply text live on a later row,
  // preserving production order. Inspect this turn, not the greeting's tools.
  const helloRows = convo('gia', giaBefore)
  p.file('gia-hello-convo.json', helloRows)
  const saidAt = helloRows.findIndex(b => b.role === 'assistant' && /Hi from gia/.test(b.text ?? ''))
  const toolRows = helloRows.slice(saidAt + 1).filter(b => b.role === 'assistant')
  const chips = toolRows.flatMap(b => b.tools ?? [])
  const chart = chips.filter(t => t.name === 'orgtree_chart')
  const command = chips.filter(t => t.name === 'run_command')
  p.check('gia: her turn carries both completed tool chips after her greeting', saidAt >= 0
    && chart.length === 1 && /boss/.test(chart[0].result ?? '') && chart[0].ended_at && !chart[0].error
    && command.length === 1 && command[0].result === 'a.txt' && command[0].ended_at && !command[0].error,
    { greeting: helloRows[saidAt]?.seq, tools: toolRows.map(b => ({ seq: b.seq, tools: b.tools })) })
  const conv = log('gia', 'start')[0]?.conversation
  p.check('gia: her conversation is her session', rig.agentRow('gia').session_id === conv, { session: rig.agentRow('gia').session_id, conv })

  // ---------------------------------------------------------------- hal: mid-turn mail through the hook
  await rig.userMail('hal', 'STEER-1: start the job.')
  await rig.waitFor(() => log('hal', 'step').some(l => l.step?.poll_mail), { what: 'hal to wait for mail mid-turn' })
  await rig.userMail('hal', 'STEER-2: an extra note for the running job.')
  const ht = await rig.waitTurns('hal', 1)
  const hooked = log('hal', 'hook_mail')[0]
  p.check('hal: the mid-turn mail reached the running turn through the PostInvocation hook', /STEER-2/.test(hooked?.text ?? '')
    && hooked.termination === 'force_continue', hooked && { text: String(hooked.text).slice(0, 120), termination: hooked.termination })
  await new Promise(r => setTimeout(r, 1500))
  const st = mailRow('STEER-2')
  p.check('hal: one turn for both mails; the steered mail is delivered in it', rig.turns('hal').length === 1 && st?.state === 'delivered'
    && st.turn_id === ht[0].id, { turns: rig.turns('hal').length, mail: st })
  p.check('hal: the conversation shows the mail delivered into the running turn',
    convo('hal').some(b => /STEER-2/.test(JSON.stringify(b)) && /running turn/.test(JSON.stringify(b))))

  // ---------------------------------------------------------------- ivo: the rights hook
  await rig.userMail('ivo', 'PROOF-SHELL: clean up the folder.')
  const [i1] = await rig.waitTurns('ivo', 1)
  const hook = log('ivo', 'hook').find(l => l.event === 'PreToolUse')
  const denied = log('ivo', 'tool_result').find(l => l.tool === 'run_command')
  p.check('ivo: without shell rights the PreToolUse hook denies run_command', hook?.decision === 'deny' && /shell rights/.test(hook.reason ?? '')
    && denied?.denied && /tool call denied by pre-tool hook: orgtree:/.test(denied.text), { hook, text: denied?.text?.slice(0, 120) })
  const irow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${i1.id}`)
  p.check('ivo: the turn books the denial and goes on', irow?.denials === 1 && !irow.error, irow)

  // ---------------------------------------------------------------- jen: interrupt
  await rig.userMail('jen', 'PROOF-INT: start the long job.')
  await rig.waitFor(() => log('jen', 'step').some(l => l.step?.sleep_ms), { what: 'jen to be mid-turn' })
  const t0 = Date.now()
  const it = await rig.tool('boss', 'orgtree_interrupt', { node: 'jen' })
  const jt = await rig.waitTurns('jen', 1, { timeout: 20000 })
  p.check('jen: orgtree_interrupt ends the turn within 5 s without an error', it.ok && Date.parse(jt[0].ended_at) - t0 < 5000 && !jt[0].error,
    { ms: Date.parse(jt[0].ended_at) - t0, error: jt[0].error })
  p.check('jen: nothing after the interrupt was said', !convo('jen').some(b => /NEVER-SAID/.test(b.text ?? '')))
  await rig.userMail('jen', 'Next one, please.')
  const jt2 = await rig.waitTurns('jen', 2)
  p.check('jen: the next mail runs a turn on her conversation', !jt2[1].error && log('jen', 'start').at(-1)?.resumed === true,
    { error: jt2[1].error, starts: log('jen', 'start').map(l => l.resumed) })

  // ---------------------------------------------------------------- lia: a quota error
  await rig.userMail('lia', 'PROOF-QUOTA: please do the thing.')
  const lf = await rig.waitFor(() => rig.agentRow('lia')?.frozen, { what: 'lia to be frozen', timeout: 30000 }).catch(() => null)
  p.check('lia: a quota error freezes her as a usage limit and keeps the request', lf?.limit === true
    && /PROOF-QUOTA: please do the thing/.test((lf?.resume_texts ?? []).join('\n')), lf && { until: lf.until, at: lf.at, error: lf.error })
  const held = lf ? (Date.parse(lf.until) - Date.parse(lf.at)) / 1000 : null
  p.check('lia: held until the countdown the wall named (2h53m47s)', held !== null && Math.abs(held - 10427) <= 5,
    { held_s: held, until: lf?.until })

  // ---------------------------------------------------------------- nia, ora, pia: fresh countdown evidence
  // Current reset rule (AGENTS.md; runtime/recovery.rs::countdown_until):
  // a fresh refusal may extend an old deadline, never shorten it. An expired
  // earlier countdown cannot replace a newly parsed reset with a probe floor.
  const freezeOf = name => rig.agentRow(name)?.frozen
  const nextFreeze = async (name, after) => rig.waitFor(() => { const f = freezeOf(name); return f && f.at !== after ? f : null },
    { what: `${name} to be frozen`, timeout: 30000 })
  await rig.userMail('nia', 'PROOF-REPEAT: please do the thing.')
  const n1 = await nextFreeze('nia')
  await rig.tool('boss', 'orgtree_thaw', { node: 'nia' })
  const n2 = await nextFreeze('nia', n1.at)
  p.check('nia: a fresh countdown never shortens the prior deadline', Date.parse(n2.until) >= Date.parse(n1.until)
    && [n1, n2].every(f => Math.abs((Date.parse(f.until) - Date.parse(f.at)) / 1000 - 10427) <= 5),
    { first: n1.until, again: n2.until })
  await rig.userMail('ora', 'PROOF-STALE: please do the thing.')
  const o1 = await nextFreeze('ora')
  const o1Held = (Date.parse(o1.until) - Date.parse(o1.at)) / 1000
  if (o1Held > 60) {
    p.check('ora: a "Resets in 3s" wall holds her for 3 s', false, { held_s: o1Held })
  } else {
    await rig.waitFor(() => Date.now() > Date.parse(o1.until) + 1000, { what: "ora's 3 s countdown to pass", timeout: 20000 })
    await rig.tool('boss', 'orgtree_thaw', { node: 'ora' })
    const o2 = await nextFreeze('ora', o1.at)
    const oHeld = (Date.parse(o2.until) - Date.parse(o2.at)) / 1000
    p.check('ora: a fresh parsed 3 s reset remains authoritative after the old deadline passed', oHeld > 0
      && Math.abs(oHeld - 3) <= 1 && Date.parse(o2.until) > Date.parse(o1.until),
      { first: { at: o1.at, until: o1.until }, again: { at: o2.at, until: o2.until, held_s: oHeld } })
    await rig.tool('boss', 'orgtree_thaw', { node: 'ora' })
    const ot = await rig.waitTurns('ora', 3, { timeout: 30000 })
    p.check('ora: a completed turn forgets the wall', !ot[2].error && rig.agentRow('ora').extra?.last_wall === undefined,
      { error: ot[2].error, last_wall: rig.agentRow('ora').extra?.last_wall })
  }
  await rig.userMail('pia', 'PROOF-WORDS: please do the thing.')
  // The ledger closes before the separate agent-freeze write. Only the freeze
  // records the quota outcome; keep a missing outcome as a bounded check failure.
  const pf = await rig.waitFor(() => freezeOf('pia'), { what: "pia's freeze to be recorded", timeout: 30000 })
    .catch(e => ({ wait_error: e.message, turn: rig.turns('pia')[0] ?? null }))
  p.check('pia: "limit" with quota/exceeded is a usage limit (frozen, not a plain failure)', pf?.limit === true, pf === 'ended' ? rig.turns('pia')[0] : pf)

  // ---------------------------------------------------------------- max: the model pin
  await rig.userMail('max', 'PROOF-PIN: hello.')
  const [m1] = await rig.waitTurns('max', 1)
  p.check('max: a session serving another model than the pinned one is refused', /model pin refused/.test(m1.error ?? '')
    && /gemini-9-unpinned/.test(m1.error), m1.error)

  // ---------------------------------------------------------------- kai: died mid-turn, retried
  const kt = await rig.waitFor(() => { const t = rig.turns('kai'); return t.length >= 2 && t.every(x => x.ended_at) ? t : null },
    { what: 'kai\'s retry to finish', timeout: 120000, every: 1000 })
  p.check('kai: the dead turn is recorded with its exit', /exited|died/i.test(kt[0].error ?? ''), kt[0].error)
  p.check('kai: retried by the freeze timer after ~30 s, without error', !kt[1].error && !rig.agentRow('kai').frozen
    && (Date.parse(kt[1].started_at) - Date.parse(kt[0].ended_at)) / 1000 >= 25, { error: kt[1].error })
  const kStarts = log('kai', 'start')
  p.check('kai: the retry resumed his conversation with the retry banner', kStarts.length >= 2 && kStarts.at(-1).resumed
    && kStarts.at(-1).conversation === kStarts[0].conversation && /being retried/.test(log('kai', 'turn').find(l => l.script === 'retry')?.prompt ?? ''),
    kStarts.map(s => [s.conversation, s.resumed]))

  // ---------------------------------------------------------------- gia: after an engine restart
  await rig.restart()
  await rig.userMail('gia', 'PROOF-AGAIN: still there?')
  const g2 = await rig.waitTurns('gia', 2)
  const gStart = log('gia', 'start').at(-1)
  p.check('gia: after a restart the CLI is started on her conversation', !g2[1].error && gStart?.resumed && gStart.conversation === conv,
    { error: g2[1].error, conversation: gStart?.conversation, resumed: gStart?.resumed })

  p.keep(rig, { agents: AGENTS, grep: /agy|Agy|steer|bridge|hook/ })
  return p.summary()
}
