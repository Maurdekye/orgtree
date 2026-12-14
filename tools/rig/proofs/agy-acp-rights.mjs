// Proof: Antigravity ACP double rights enforcement on narrowed seats vs full-rights seats.
//   full:     full-rights seat launches WITH --dangerously-skip-permissions -> zero permission requests.
//   edie:     edit=false seat launches WITHOUT skip-permissions:
//             - PreToolUse hook denies write_file, edit_file, run_command, rogue MCP -> turn CONTINUES
//               and books denials.
//             - read_file and orgtree_chart (via call_mcp_tool) are allowed (including permission backstop
//               answering allow_once for orgtree MCP!).
//   backstop: edit=false seat where hooks.json is removed (simulating hook bypass/fail-open) ->
//             session/request_permission backstop answers reject_once, ends turn cleanly, records
//             denial, and writes a clear system transcript row explaining the backstop rejection.
//   nosh:     bash=false seat -> hook denies run_command; write_file allowed by hook & permission backstop.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-rights.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['full', 'edie', 'backstop', 'nosh']

export default async function (rig) {
  const p = new Proof('agy-acp-rights')
  rig.scenario({
    agents: {
      full: {
        turns: [{
          name: 'full-run',
          match: 'RIGHTS-FULL',
          steps: [
            { tool: 'run_command', args: { CommandLine: 'echo ok' }, result: 'FULL_OK' },
            { tool: 'write_file', args: { Path: 'ok.txt', Content: 'hi' }, result: 'WROTE_OK' },
            { text: 'Full rights worked.' },
          ],
        }],
      },
      edie: {
        turns: [{
          name: 'edit-off',
          match: 'RIGHTS-EDIE',
          steps: [
            { tool: 'write_file', args: { Path: 'a.txt', Content: 'bad' }, result: 'WROTE' },
            { tool: 'edit_file', args: { Path: 'a.txt', Target: 'a', Replacement: 'b' }, result: 'EDITED' },
            { tool: 'run_command', args: { CommandLine: 'echo bad' }, result: 'SH' },
            { tool: 'call_mcp_tool', args: { ServerName: 'rogue_fs', ToolName: 'write', Arguments: {} }, result: 'ROGUE' },
            { tool: 'read_file', args: { Path: 'a.txt' }, result: 'READ_OK' },
            { tool: 'call_mcp_tool', args: { ServerName: 'orgtree', ToolName: 'orgtree_chart', Arguments: {} } },
            { text: 'Continued cleanly after hook denials.' },
          ],
        }],
      },
      backstop: {
        turns: [
          {
            name: 'warm',
            match: 'BS-WARM',
            once: true,
            steps: [{ tool: 'read_file', args: { Path: 'ok.txt' }, result: 'READ_OK' }, { text: 'Warm.' }],
          },
          {
            name: 'bypassed-hook',
            match: 'BS-BYPASS',
            once: true,
            steps: [
              // permission=true with no working hook exercises session/request_permission directly.
              { tool: 'write_file', args: { Path: 'bad.txt', Content: 'x' }, permission: true, result: 'MUST-NOT-RUN' },
              { text: 'NEVER-AFTER-BACKSTOP-REJECT' },
            ],
          },
        ],
      },
      nosh: {
        turns: [{
          name: 'bash-off',
          match: 'RIGHTS-NOSH',
          steps: [
            { tool: 'run_command', args: { CommandLine: 'dir' }, result: 'SH' },
            { tool: 'write_file', args: { Path: 'ok.txt', Content: 'hi' }, result: 'WROTE_OK' },
            { text: 'Bash denied, write allowed.' },
          ],
        }],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })

  await rig.op({ op: 'hire', name: 'full', parent: 'boss', tier: 'flash', title: 'Full-rights ACP' })
  await rig.op({ op: 'hire', name: 'edie', parent: 'boss', tier: 'flash', title: 'Edit-off ACP', tools: { edit: false, bash: true, web: true, subagents: true } })
  await rig.op({ op: 'hire', name: 'backstop', parent: 'boss', tier: 'flash', title: 'Backstop ACP', tools: { edit: false, bash: true, web: true, subagents: true } })
  await rig.op({ op: 'hire', name: 'nosh', parent: 'boss', tier: 'flash', title: 'Bash-off ACP', tools: { bash: false, edit: true, web: true, subagents: true } })

  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const convo = agent => rig.sql(`SELECT body FROM ot.convo WHERE agent_id = ${ids[agent]} ORDER BY seq`).map(r => r.body)

  // Fire full, edie, nosh, and backstop warm in parallel.
  await Promise.all([
    rig.userMail('full', 'RIGHTS-FULL: run shell and write.'),
    rig.userMail('edie', 'RIGHTS-EDIE: test hook denials and allowed reads/MCP.'),
    rig.userMail('nosh', 'RIGHTS-NOSH: test bash-off.'),
    rig.userMail('backstop', 'BS-WARM: warm up narrowed process.'),
  ])
  const [[f1], [e1], [n1], [b1]] = await Promise.all([
    rig.waitTurns('full', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('edie', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('nosh', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('backstop', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  // ---- full ----
  p.check('full: full-rights ACP launches WITH --dangerously-skip-permissions and zero permission requests',
    !f1.error && log('full', 'start')[0]?.skip_permissions === true && log('full', 'permission_decision').length === 0,
    { start: log('full', 'start')[0], perms: log('full', 'permission_decision') })

  // ---- edie ----
  const eHooks = log('edie', 'hook').filter(h => h.event === 'PreToolUse')
  const eRes = log('edie', 'tool_result')
  const ePerms = log('edie', 'permission_decision')
  const eRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${e1.id}`)
  p.check('edie: narrowed ACP launches WITHOUT --dangerously-skip-permissions',
    log('edie', 'start')[0]?.skip_permissions === false, log('edie', 'start')[0])
  p.check('edie: PreToolUse hook denies write_file, edit_file, run_command, rogue MCP and turn continues to final reply',
    !eRow.error && eRow.denials === 4
    && ['write_file', 'edit_file', 'run_command'].every(t => eHooks.some(h => h.tool === t && h.decision === 'deny' && h.exit_code === 0))
    && eHooks.some(h => h.tool === 'call_mcp_tool' && h.decision === 'deny')
    && convo('edie').some(b => b.role === 'assistant' && /Continued cleanly after hook denials/.test(b.text ?? '')),
    { eRow, deniedHooks: eHooks.filter(h => h.decision === 'deny').map(h => h.tool) })
  p.check('edie: read_file and orgtree_chart are allowed through both hook and permission backstop (allow_once)',
    eRes.some(r => r.tool === 'read_file' && !r.is_error)
    && eRes.some(r => r.tool === 'call_mcp_tool' && !r.is_error && /boss/.test(r.text ?? ''))
    && ePerms.some(d => d.tool === 'call_mcp_tool' && d.allowed === true && d.optionId === 'allow'),
    { eRes, ePerms })

  // ---- nosh ----
  const nRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${n1.id}`)
  p.check('nosh: bash=false denies run_command via hook and allows write_file via hook + permission backstop',
    !nRow.error && nRow.denials === 1
    && log('nosh', 'hook').some(h => h.tool === 'run_command' && h.decision === 'deny')
    && log('nosh', 'permission_decision').some(d => d.tool === 'write_file' && d.allowed === true),
    { nRow, perms: log('nosh', 'permission_decision') })

  // ---- backstop: simulate hook bypass/fail-open so session/request_permission rejects write_file ----
  // Replace orgtree-rights.cmd with a failing script (exit 1 -> 1.5.25+ hook fails open!)
  // WITHOUT respawning the warm ACP process (which already loaded hooks.json).
  const bsScratch = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids.backstop}`).scratch_dir
  const wrapper = path.join(bsScratch, '.agents', process.platform === 'win32' ? 'orgtree-rights.cmd' : 'orgtree-rights.sh')
  fs.writeFileSync(wrapper, process.platform === 'win32' ? '@echo off\r\nexit /b 1\r\n' : '#!/bin/sh\nexit 1\n')
  await rig.userMail('backstop', 'BS-BYPASS: hook fails open, backstop must reject.')
  const bTurns = await rig.waitTurns('backstop', 2, { timeout: 25000 })
  const bsPerm = log('backstop', 'permission_decision').find(d => d.tool === 'write_file')
  const bsRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${bTurns[1].id}`)
  const bsConvo = convo('backstop')
  p.check('backstop: when hook fails open, session/request_permission rejects write_file (reject_once), ends turn, books denial, and writes system row',
    !b1.error && !bsRow.error && bsRow.denials >= 1
    && bsPerm?.allowed === false && bsPerm?.optionId === 'deny'
    && !bsConvo.some(b => /NEVER-AFTER-BACKSTOP-REJECT/.test(b.text ?? ''))
    && bsConvo.some(b => b.role === 'system' && /permission|denied|rejected/i.test(b.text ?? '') && /write_file/.test(b.text ?? '')),
    { bsPerm, bsRow, sysRows: bsConvo.filter(b => b.role === 'system') })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|permission|hook|rights/ })
  return p.summary()
}
