// Proof: Antigravity ACP lane parity with agy-lane.mjs on fake `agy acp` (1.5.30 contract).
//   gia:  normal turn (text, orgtree_chart via session mcpServers with NO workspace plugin file,
//         native run_command, usage summed, priced as gemini-3.8-flash), warm same-PID second turn,
//         and session/resume after engine restart; identity rules present; zero steering hooks.
//   kai:  CLI dies mid-turn -> connection freeze -> automatic retry resumes the same session.
//   lia:  quota wall -> usage-limit freeze until parsed countdown ("Resets in 2h53m47s"), keeping resume_texts.
//   max:  configOptions reports another model than pinned -> refused with "model pin refused", no prompt sent.
//   pia:  "limit" + "quota"/"exceeded" error -> usage-limit freeze.
//   global: session/list and authenticate are NEVER called on any seat.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-lane.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['gia', 'kai', 'lia', 'max', 'pia']
const QUOTA = 'Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h53m47s.'

export default async function (rig) {
  const p = new Proof('agy-acp-lane')
  rig.scenario({
    agents: {
      gia: {
        turns: [
          { name: 'again', match: 'PROOF-AGAIN', steps: [{ text: 'Back after the restart on ACP.' }] },
          { name: 'warm', match: 'PROOF-WARM', steps: [{ text: 'Same warm ACP process.' }] },
          {
            name: 'hello',
            match: 'PROOF-HELLO',
            steps: [
              { usage: { input: 1200, cached: 900, output: 9, used: 2109 } },
              { text: 'Hi from gia on Antigravity ACP.' },
              { usage: { input: 1000, cached: 800, output: 15, used: 3924 } },
              { tool: 'call_mcp_tool', args: { ServerName: 'orgtree', ToolName: 'orgtree_chart', Arguments: {} } },
              { usage: { input: 1000, cached: 600, output: 15, used: 5539 } },
              { tool: 'run_command', args: { CommandLine: 'dir', Cwd: '.' }, result: 'a.txt' },
              { usage: { input: 1000, cached: 600, output: 20, used: 7159 } },
              { text: 'Done.' },
            ],
          },
        ],
      },
      kai: {
        turns: [
          { name: 'retry', match: 'being retried', steps: [{ text: 'Recovered on ACP, continuing.' }] },
          { name: 'die', match: 'PROOF-EXIT', once: true, steps: [{ text: 'Starting.' }, { exit: 1 }] },
        ],
      },
      lia: {
        turns: [{ name: 'quota', match: 'PROOF-QUOTA', once: true, steps: [{ text: 'Let me look.' }, { error: QUOTA }] }],
      },
      max: {
        turns: [{ name: 'pin', match: 'PROOF-PIN', once: true, steps: [{ text: 'NEVER-REACHED' }] }],
      },
      pia: {
        turns: [{
          name: 'quota-words',
          match: 'PROOF-WORDS',
          once: true,
          steps: [{ text: 'Let me look.' }, { error: 'Daily quota exceeded for this model; the limit lifts tomorrow.' }],
        }],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })

  // Verify Antigravity ACP is the default runtime transport (no opt-in PUT required).
  const rtBefore = await rig.api('GET', '/api/app-settings/runtime')
  p.check('runtime default antigravity_transport is acp', rtBefore?.antigravity_transport === 'acp', rtBefore)
  const rtExplicit = await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'stream-json' })
  const rtBack = await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })
  p.check('runtime round-trips explicit stream-json and acp values',
    rtExplicit?.antigravity_transport === 'stream-json' && rtBack?.antigravity_transport === 'acp',
    { rtExplicit: rtExplicit?.antigravity_transport, rtBack: rtBack?.antigravity_transport })

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: 'Antigravity ACP rig agent' })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a)?.id]))
  p.check('five flash agents hired for ACP lane proof', AGENTS.every(a => ids[a]), ids)
  const scratchDir = name => rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids[name]}`).scratch_dir

  // max: per-seat fixture forces configOptions to report a different model than pinned.
  const maxScratch = scratchDir('max')
  fs.mkdirSync(maxScratch, { recursive: true })
  fs.writeFileSync(path.join(maxScratch, 'agy-acp-fixture.json'), JSON.stringify({ mismatchModel: 'gemini-9-unpinned' }))

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const convo = (agent, after = 0) => rig.sql(`SELECT body FROM ot.convo WHERE agent_id = ${ids[agent]} AND seq > ${after} ORDER BY seq`).map(r => r.body)

  // Start kai early so its ~30 s retry window overlaps the rest of the checks.
  await rig.userMail('kai', 'PROOF-EXIT: please start the work.')

  // ---------------------------------------------------------------- gia: normal turn + warm reuse
  const giaBefore = rig.one(`SELECT coalesce(max(seq), 0) AS seq FROM ot.convo WHERE agent_id = ${ids.gia}`).seq
  await rig.userMail('gia', 'PROOF-HELLO: please say hi.')
  const [g1] = await rig.waitTurns('gia', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const row1 = rig.one(`SELECT * FROM ot.turns WHERE id = ${g1.id}`)
  p.check('gia: ACP turn completed without error', !row1.error && !row1.killed, row1)
  p.check('gia: fake agy ran in agy_acp mode with --dangerously-skip-permissions',
    log('gia', 'start').some(l => l.mode === 'agy_acp' && l.skip_permissions === true), log('gia', 'start'))
  p.check('gia: tokens summed over all 4 calls (4200 in, 2900 cached, 59 out)',
    row1.input_tokens === 4200 && row1.cache_read === 2900 && row1.toks === 59,
    { input: row1.input_tokens, cached: row1.cache_read, out: row1.toks })
  p.check('gia: priced as gemini-3.8-flash with cost_source=priced',
    row1.model === 'gemini-3.8-flash' && Number(row1.cost_usd) > 0 && row1.cost_source === 'priced',
    { model: row1.model, cost: row1.cost_usd, source: row1.cost_source })

  const mcpParam = log('gia', 'mcp_servers_param')[0]
  const mcpReady = log('gia', 'mcp_ready')[0]
  const chartRes = log('gia', 'tool_result').find(l => l.tool === 'call_mcp_tool')
  p.check('gia: Orgtree MCP attached via session mcpServers with NO workspace plugin file',
    mcpParam?.names?.includes('orgtree') && mcpParam.plugin_file_exists === false
    && mcpReady?.source === 'mcpServers' && /orgtree-engine\.exe$/i.test(mcpReady?.command ?? '')
    && mcpReady.tools > 30 && chartRes?.is_error === false && /boss/.test(chartRes?.text ?? ''),
    { mcpParam, mcpReady, chart: chartRes?.text?.slice(0, 80) })

  const giaScratch = scratchDir('gia')
  const hasIdentity = fs.existsSync(path.join(giaScratch, '.agents', 'rules', 'orgtree-identity-0000.md'))
  const hasPlugin = fs.existsSync(path.join(giaScratch, '.agents', 'plugins', 'orgtree', 'mcp_config.json'))
  const hasHooks = log('gia', 'hooks')[0]?.hooks ?? []
  p.check('gia: identity rule written, duplicate workspace plugin absent, zero steering hooks',
    hasIdentity && !hasPlugin && !hasHooks.some(h => h.event === 'PostInvocation' || h.event === 'PreInvocation'),
    { hasIdentity, hasPlugin, hasHooks })

  const helloRows = convo('gia', giaBefore)
  const saidAt = helloRows.findIndex(b => b.role === 'assistant' && /Hi from gia on Antigravity ACP/.test(b.text ?? ''))
  const toolRows = helloRows.slice(saidAt + 1).filter(b => b.role === 'assistant')
  const chips = toolRows.flatMap(b => b.tools ?? [])
  const chart = chips.filter(t => t.name === 'mcp__orgtree__orgtree_chart')
  const command = chips.filter(t => t.name === 'run_command')
  p.check('gia: completed orgtree_chart and run_command tool chips land after greeting',
    saidAt >= 0 && chart.length === 1 && /boss/.test(chart[0].result ?? '') && chart[0].ended_at && !chart[0].error
    && command.length === 1 && command[0].result === 'a.txt' && command[0].ended_at && !command[0].error,
    { saidAt, chips })

  const pid1 = log('gia', 'start')[0]?.pid
  const sid1 = rig.agentRow('gia').session_id
  p.check('gia: session_id recorded from ACP session/new', typeof sid1 === 'string' && sid1.length > 10, { sid1, pid1 })

  // Warm second turn reuses the exact same PID (only 1 start event).
  await rig.userMail('gia', 'PROOF-WARM: second turn on warm process.')
  const gWarm = await rig.waitTurns('gia', 2)
  p.check('gia: warm second turn reuses same ACP PID without respawn',
    !gWarm[1].error && log('gia', 'start').length === 1 && log('gia', 'prompt_received').at(-1)?.pid === pid1,
    { starts: log('gia', 'start').length, promptPids: log('gia', 'prompt_received').map(l => l.pid) })

  // ---------------------------------------------------------------- lia & pia: quota walls
  await rig.userMail('lia', 'PROOF-QUOTA: please do the thing.')
  const lf = await rig.waitFor(() => rig.agentRow('lia')?.frozen, { what: 'lia to freeze', timeout: SEED_SETTLE_TIMEOUT }).catch(() => null)
  const held = lf ? (Date.parse(lf.until) - Date.parse(lf.at)) / 1000 : null
  p.check('lia: quota error freezes as usage limit with parsed 2h53m47s countdown and resume_texts',
    lf?.limit === true && /PROOF-QUOTA: please do the thing/.test((lf?.resume_texts ?? []).join('\n'))
    && held !== null && Math.abs(held - 10427) <= 5,
    { lf, held_s: held })

  await rig.userMail('pia', 'PROOF-WORDS: please do the thing.')
  const pf = await rig.waitFor(() => rig.agentRow('pia')?.frozen, { what: 'pia to freeze', timeout: SEED_SETTLE_TIMEOUT }).catch(() => null)
  p.check('pia: quota/exceeded wording freezes as usage limit', pf?.limit === true, pf)

  // ---------------------------------------------------------------- max: model pin refused
  await rig.userMail('max', 'PROOF-PIN: hello.')
  const maxErr = await rig.waitFor(() => rig.agentRow('max')?.last_error, { what: 'max model pin refusal', timeout: SEED_SETTLE_TIMEOUT }).catch(() => null)
  p.check('max: mismatched configOptions model fails with model pin refused and sends zero prompts',
    /model pin refused/.test(maxErr ?? '') && /gemini-9-unpinned/.test(maxErr ?? '')
    && log('max', 'prompt_received').length === 0,
    { maxErr, prompts: log('max', 'prompt_received').length })

  // ---------------------------------------------------------------- kai: mid-turn exit -> retry
  const kt = await rig.waitFor(() => {
    const t = rig.turns('kai')
    return t.length >= 2 && t.every(x => x.ended_at) ? t : null
  }, { what: 'kai retry to finish', timeout: 120000, every: 1000 })
  p.check('kai: dead turn recorded with exit and retried after ~30 s without error',
    /exited|died|closed/i.test(kt[0].error ?? '') && !kt[1].error && !rig.agentRow('kai').frozen
    && (Date.parse(kt[1].started_at) - Date.parse(kt[0].ended_at)) / 1000 >= 25,
    { t0: kt[0].error, t1: kt[1].error, frozen: rig.agentRow('kai').frozen })
  const kaiResumes = log('kai', 'recv').filter(l => l.line?.method === 'session/resume')
  p.check('kai: retry resumed the same ACP session with retry banner',
    kaiResumes.length >= 1 && /being retried/.test(log('kai', 'prompt_received').at(-1)?.text ?? ''),
    { resumes: kaiResumes.length })

  // ---------------------------------------------------------------- gia: engine restart -> session/resume
  await rig.restart()
  await rig.userMail('gia', 'PROOF-AGAIN: still there?')
  const gAfter = await rig.waitTurns('gia', 3)
  const giaResumes = log('gia', 'recv').filter(l => l.line?.method === 'session/resume')
  p.check('gia: after engine restart, ACP resumes the same session_id via session/resume',
    !gAfter[2].error && rig.agentRow('gia').session_id === sid1
    && giaResumes.some(l => l.line?.params?.sessionId === sid1),
    { error: gAfter[2].error, sidBefore: sid1, sidAfter: rig.agentRow('gia').session_id, resumes: giaResumes.length })

  // ---------------------------------------------------------------- forbidden RPCs check
  const listCalls = AGENTS.flatMap(a => log(a, 'session_list_called'))
  const authCalls = AGENTS.flatMap(a => log(a, 'authenticate_called'))
  p.check('session/list and authenticate are NEVER called on any agent',
    listCalls.length === 0 && authCalls.length === 0,
    { listCalls: listCalls.length, authCalls: authCalls.length })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|ACP|steer|bridge|hook/ })
  return p.summary()
}
