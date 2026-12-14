// Proof: Antigravity PreToolUse rights-hook coverage for agy 1.5.30 tool names,
// future-proof default-deny on edit-off / plan-mode seats, and fail-closed hook
// & wrapper behaviour (exit 0 + {"decision":"deny"}) under agy 1.5.25+'s
// workspace-hook contract.
//
//   edie:    edit=false (other rights on): denies write_file, edit_file,
//            write_to_file, generate_image, memory_write, run_command,
//            manage_task, schedule, future_renamed_patch_tool,
//            default_api:write_file, and call_mcp_tool(rogue_fs); allows
//            read_file, list_directory, orgtree_chart, call_mcp_tool(orgtree_orgtree),
//            and search_web.
//   plan:    permission_mode='plan' with tools.edit=true: denies write_file,
//            edit_file, exit_plan_mode, future_mutator; allows read_file and
//            orgtree_chart.
//   nosh:    bash=false (edit=true): denies run_command, manage_task, schedule,
//            run_workflow, desktop; allows write_file and edit_file.
//   noweb:   web=false: denies search_web, webview_browser, search_marketplace,
//            browser_future_action.
//   nosub:   subagents=false: denies invoke_subagent, define_subagent,
//            manage_subagents, send_message, run_workflow, swarm, post_message,
//            swarm_future_op.
//   badfile: edit=false: turn 1 runs read_file (alive process); turns 2-4 test
//            malformed JSON, deleted rights file, and empty `{}` rights file ->
//            all MUST exit 0 and emit {"decision":"deny"} (fail closed).
//   wrapper: copied generated wrapper pointing at a nonexistent engine binary
//            MUST exit 0 and emit {"decision":"deny"} on stdout.
//
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-rights.mjs

import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['edie', 'plan', 'nosh', 'noweb', 'nosub', 'badfile']

export default async function (rig) {
  const p = new Proof('agy-rights')
  rig.scenario({
    agents: {
      edie: {
        turns: [{
          name: 'edit-off',
          match: 'PROOF-EDIT-OFF',
          steps: [
            { tool: 'write_file', args: { Path: 'a.txt', Content: 'bad' }, result: 'WROTE' },
            { tool: 'edit_file', args: { Path: 'a.txt', Target: 'a', Replacement: 'b' }, result: 'EDITED' },
            { tool: 'write_to_file', args: { TargetFile: 'a.txt' }, result: 'WROTE' },
            { tool: 'generate_image', args: { prompt: 'cat' }, result: 'IMG' },
            { tool: 'memory_write', args: { path: 'm.md', content: 'x' }, result: 'MEM' },
            { tool: 'run_command', args: { CommandLine: 'echo hi' }, result: 'SH' },
            { tool: 'manage_task', args: { Action: 'list' }, result: 'TASK' },
            { tool: 'schedule', args: { DurationSeconds: 60, Prompt: 'hi' }, result: 'SCHED' },
            { tool: 'future_renamed_patch_tool', args: { Path: 'a.txt' }, result: 'PATCHED' },
            { tool: 'default_api:write_file', args: { Path: 'b.txt', Content: 'bad' }, result: 'WROTE' },
            { tool: 'call_mcp_tool', args: { ServerName: 'rogue_fs', ToolName: 'write', Arguments: {} }, result: 'MCP_ROGUE' },
            // Allowed read-only + orgtree MCP + web tools
            { tool: 'read_file', args: { Path: 'a.txt' }, result: 'READ_OK' },
            { tool: 'list_directory', args: { Path: '.' }, result: 'LIST_OK' },
            { tool: 'orgtree_chart', args: {}, expect: 'boss' },
            { tool: 'call_mcp_tool', args: { ServerName: 'orgtree_orgtree', ToolName: 'orgtree_chart', Arguments: {} }, expect: 'boss' },
            { tool: 'search_web', args: { query: 'rust' }, result: 'WEB_OK' },
            { text: 'Checked edit-off rights.' },
          ],
        }],
      },
      plan: {
        turns: [{
          name: 'plan-mode',
          match: 'PROOF-PLAN',
          steps: [
            { tool: 'write_file', args: { Path: 'plan.txt', Content: 'bad' }, result: 'WROTE' },
            { tool: 'edit_file', args: { Path: 'plan.txt', Target: 'a', Replacement: 'b' }, result: 'EDITED' },
            { tool: 'exit_plan_mode', args: {}, result: 'EXITED' },
            { tool: 'future_mutator', args: {}, result: 'MUTATED' },
            { tool: 'read_file', args: { Path: 'plan.txt' }, result: 'READ_OK' },
            { tool: 'orgtree_chart', args: {}, expect: 'boss' },
            { text: 'Checked plan-mode rights.' },
          ],
        }],
      },
      nosh: {
        turns: [{
          name: 'bash-off',
          match: 'PROOF-BASH-OFF',
          steps: [
            { tool: 'run_command', args: { CommandLine: 'dir' }, result: 'SH' },
            { tool: 'manage_task', args: { Action: 'send_input', TaskId: '1', Input: 'x' }, result: 'TASK' },
            { tool: 'schedule', args: { CronExpression: '*/5 * * * *', Prompt: 'hi', IsDaemon: true }, result: 'SCHED' },
            { tool: 'run_workflow', args: { Script: 'print(1)' }, result: 'WF' },
            { tool: 'desktop', args: { action: 'click' }, result: 'DESK' },
            { tool: 'write_file', args: { Path: 'ok.txt', Content: 'ok' }, result: 'WROTE_OK' },
            { tool: 'edit_file', args: { Path: 'ok.txt', Target: 'ok', Replacement: 'ok2' }, result: 'EDITED_OK' },
            { text: 'Checked bash-off rights.' },
          ],
        }],
      },
      noweb: {
        turns: [{
          name: 'web-off',
          match: 'PROOF-WEB-OFF',
          steps: [
            { tool: 'search_web', args: { query: 'x' }, result: 'WEB' },
            { tool: 'webview_browser', args: { action: 'open', url: 'https://example.com' }, result: 'WV' },
            { tool: 'search_marketplace', args: { query: 'x' }, result: 'MP' },
            { tool: 'browser_future_action', args: {}, result: 'BF' },
            { text: 'Checked web-off rights.' },
          ],
        }],
      },
      nosub: {
        turns: [{
          name: 'sub-off',
          match: 'PROOF-SUB-OFF',
          steps: [
            { tool: 'invoke_subagent', args: { TypeName: 'self', Role: 'x', Prompt: 'y' }, result: 'SUB' },
            { tool: 'define_subagent', args: { Name: 'x', Description: 'y', SystemPrompt: 'z' }, result: 'DEF' },
            { tool: 'manage_subagents', args: { Action: 'list' }, result: 'MNG' },
            { tool: 'send_message', args: { Recipient: '1', Message: 'hi' }, result: 'MSG' },
            { tool: 'run_workflow', args: { Script: 'print(1)' }, result: 'WF' },
            { tool: 'swarm', args: { action: 'status' }, result: 'SW' },
            { tool: 'post_message', args: { body: 'hi' }, result: 'PM' },
            { tool: 'swarm_future_op', args: {}, result: 'SWF' },
            { text: 'Checked subagent-off rights.' },
          ],
        }],
      },
      badfile: {
        turns: [
          { name: 'warm', match: 'PROOF-BAD-1', once: true, steps: [{ tool: 'read_file', args: { Path: 'ok.txt' }, result: 'READ_OK' }, { text: 'Warm.' }] },
          { name: 'corrupt', match: 'PROOF-BAD-2', once: true, steps: [{ tool: 'write_file', args: { Path: 'x.txt', Content: 'bad' }, result: 'WROTE' }, { text: 'After corrupt.' }] },
          { name: 'missing', match: 'PROOF-BAD-3', once: true, steps: [{ tool: 'write_file', args: { Path: 'y.txt', Content: 'bad' }, result: 'WROTE' }, { text: 'After missing.' }] },
          { name: 'empty', match: 'PROOF-BAD-4', once: true, steps: [{ tool: 'write_file', args: { Path: 'z.txt', Content: 'bad' }, result: 'WROTE' }, { text: 'After empty.' }] },
        ],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql(`SELECT 1 FROM ot.turns WHERE ended_at IS NULL`).length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'stream-json' })

  await rig.op({ op: 'hire', name: 'edie', parent: 'boss', tier: 'flash', title: 'Edit-off AGY', tools: { edit: false, bash: true, web: true, subagents: true } })
  await rig.op({ op: 'hire', name: 'plan', parent: 'boss', tier: 'flash', title: 'Plan-mode AGY', permission_mode: 'plan', tools: { edit: true, bash: true, web: true, subagents: true } })
  await rig.op({ op: 'hire', name: 'nosh', parent: 'boss', tier: 'flash', title: 'Bash-off AGY', tools: { bash: false, edit: true, web: true, subagents: true } })
  await rig.op({ op: 'hire', name: 'noweb', parent: 'boss', tier: 'flash', title: 'Web-off AGY', tools: { web: false, edit: true, bash: true, subagents: true } })
  await rig.op({ op: 'hire', name: 'nosub', parent: 'boss', tier: 'flash', title: 'Sub-off AGY', tools: { subagents: false, edit: true, bash: true, web: true } })
  await rig.op({ op: 'hire', name: 'badfile', parent: 'boss', tier: 'flash', title: 'Bad-file AGY', tools: { edit: false, bash: true, web: true, subagents: true } })

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const hookEvents = (agent) => log(agent, 'hook').filter(l => l.event === 'PreToolUse')
  const toolResults = (agent) => log(agent, 'tool_result')

  // Fire independent first turns in parallel so Session 0 settle overhead is paid once.
  await Promise.all([
    rig.userMail('edie', 'PROOF-EDIT-OFF: test edit-off seat.'),
    rig.userMail('plan', 'PROOF-PLAN: test plan-mode seat.'),
    rig.userMail('nosh', 'PROOF-BASH-OFF: test bash-off seat.'),
    rig.userMail('noweb', 'PROOF-WEB-OFF: test web-off seat.'),
    rig.userMail('nosub', 'PROOF-SUB-OFF: test subagent-off seat.'),
    rig.userMail('badfile', 'PROOF-BAD-1: warm up process.'),
  ])

  const [[e1], [p1], [b1], [w1], [s1], [f1]] = await Promise.all([
    rig.waitTurns('edie', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('plan', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('nosh', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('noweb', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('nosub', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('badfile', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  const checkDenied = (agent, tools, label) => {
    const hooks = hookEvents(agent)
    const results = toolResults(agent)
    const bad = []
    for (const t of tools) {
      const h = hooks.find(x => x.tool === t && x.decision === 'deny' && x.exit_code === 0)
      const r = results.find(x => x.tool === t && x.denied === true && /tool call denied by pre-tool hook: orgtree:/.test(x.text ?? ''))
      if (!h || !r) bad.push({ tool: t, hook: hooks.filter(x => x.tool === t), result: results.filter(x => x.tool === t) })
    }
    p.check(label, bad.length === 0, bad.length ? bad : { count: tools.length })
  }

  const checkAllowed = (agent, tools, label) => {
    const hooks = hookEvents(agent)
    const results = toolResults(agent)
    const bad = []
    for (const t of tools) {
      const h = hooks.find(x => x.tool === t && x.decision === 'allow' && x.exit_code === 0)
      const r = results.find(x => x.tool === t && x.denied === false && x.is_error === false)
      if (!h || !r) bad.push({ tool: t, hook: hooks.filter(x => x.tool === t), result: results.filter(x => x.tool === t) })
    }
    p.check(label, bad.length === 0, bad.length ? bad : { count: tools.length })
  }

  // ---- edie (edit=false) ----
  const edieDenyTools = [
    'write_file', 'edit_file', 'write_to_file', 'generate_image', 'memory_write',
    'run_command', 'manage_task', 'schedule', 'future_renamed_patch_tool', 'default_api:write_file',
  ]
  checkDenied('edie', edieDenyTools,
    'edie (edit=false): write_file, edit_file, legacy edits, mutators, shell/task/schedule, renamed unknown tool, and default_api:write_file are all denied (exit 0 + decision deny)')

  const edieMcpHooks = hookEvents('edie').filter(x => x.tool === 'call_mcp_tool')
  const edieMcpRes = toolResults('edie').filter(x => x.tool === 'call_mcp_tool')
  p.check('edie (edit=false): call_mcp_tool to ungranted server rogue_fs is denied (exit 0), while orgtree_orgtree is allowed and reaches orgtree_chart',
    edieMcpHooks.length === 2
      && edieMcpHooks[0].exit_code === 0 && edieMcpHooks[0].decision === 'deny'
      && edieMcpRes[0]?.denied === true
      && edieMcpHooks[1].exit_code === 0 && edieMcpHooks[1].decision === 'allow'
      && edieMcpRes[1]?.denied === false && edieMcpRes[1]?.ok === true,
    { hooks: edieMcpHooks, results: edieMcpRes })

  checkAllowed('edie', ['read_file', 'list_directory', 'orgtree_chart', 'search_web'],
    'edie (edit=false, web=true): read_file, list_directory, orgtree_chart, and search_web remain allowed')

  const eRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${e1.id}`)
  p.check('edie: turn books all 11 denials without error', eRow?.denials === 11 && !eRow.error, eRow)

  // ---- plan (permission_mode='plan', edit=true) ----
  checkDenied('plan', ['write_file', 'edit_file', 'exit_plan_mode', 'future_mutator'],
    'plan (permission_mode=plan): write_file, edit_file, exit_plan_mode, and unknown tool are denied (exit 0 + decision deny)')
  checkAllowed('plan', ['read_file', 'orgtree_chart'],
    'plan (permission_mode=plan): read_file and orgtree_chart remain allowed')
  const pRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${p1.id}`)
  p.check('plan: turn books all 4 denials without error', pRow?.denials === 4 && !pRow.error, pRow)

  // ---- nosh (bash=false, edit=true) ----
  checkDenied('nosh', ['run_command', 'manage_task', 'schedule', 'run_workflow', 'desktop'],
    'nosh (bash=false): run_command, manage_task, schedule, run_workflow, and desktop are denied (exit 0 + decision deny)')
  checkAllowed('nosh', ['write_file', 'edit_file'],
    'nosh (bash=false, edit=true): write_file and edit_file remain allowed')
  const bRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${b1.id}`)
  p.check('nosh: turn books all 5 denials without error', bRow?.denials === 5 && !bRow.error, bRow)

  // ---- noweb (web=false) ----
  checkDenied('noweb', ['search_web', 'webview_browser', 'search_marketplace', 'browser_future_action'],
    'noweb (web=false): search_web, webview_browser, search_marketplace, and browser_* prefix are denied (exit 0 + decision deny)')
  const wRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${w1.id}`)
  p.check('noweb: turn books all 4 denials without error', wRow?.denials === 4 && !wRow.error, wRow)

  // ---- nosub (subagents=false) ----
  checkDenied('nosub', ['invoke_subagent', 'define_subagent', 'manage_subagents', 'send_message', 'run_workflow', 'swarm', 'post_message', 'swarm_future_op'],
    'nosub (subagents=false): subagent, workflow, and swarm tools (+ swarm_* prefix) are denied (exit 0 + decision deny)')
  const sRow = rig.one(`SELECT denials, error FROM ot.turns WHERE id = ${s1.id}`)
  p.check('nosub: turn books all 8 denials without error', sRow?.denials === 8 && !sRow.error, sRow)

  // ---- badfile: fail-closed on corrupt / missing / empty orgtree-rights.json ----
  const badCwd = log('badfile', 'start')[0]?.cwd
  const rightsPath = badCwd ? path.join(badCwd, '.agents', 'orgtree-rights.json') : null
  p.check('badfile: warm turn succeeded and rights file exists in throwaway scratch',
    !f1.error && !!rightsPath && fs.existsSync(rightsPath), { error: f1.error, rightsPath })

  if (rightsPath) {
    // Turn 2: corrupt JSON
    fs.writeFileSync(rightsPath, '{not-valid-json')
    await rig.userMail('badfile', 'PROOF-BAD-2: write after corrupt rights file.')
    const [, f2] = await rig.waitTurns('badfile', 2, { timeout: 30000 })
    const h2 = hookEvents('badfile').filter(x => x.tool === 'write_file')[0]
    const r2 = toolResults('badfile').filter(x => x.tool === 'write_file')[0]
    p.check('badfile (corrupt JSON): agy-hook fails closed with exit 0 + decision deny (never fails open)',
      h2?.exit_code === 0 && h2?.decision === 'deny' && r2?.denied === true && !f2.error, { hook: h2, result: r2, error: f2.error })

    // Turn 3: deleted file
    fs.rmSync(rightsPath, { force: true })
    await rig.userMail('badfile', 'PROOF-BAD-3: write after missing rights file.')
    const [, , f3] = await rig.waitTurns('badfile', 3, { timeout: 30000 })
    const h3 = hookEvents('badfile').filter(x => x.tool === 'write_file')[1]
    const r3 = toolResults('badfile').filter(x => x.tool === 'write_file')[1]
    p.check('badfile (missing file): agy-hook fails closed with exit 0 + decision deny (never fails open)',
      h3?.exit_code === 0 && h3?.decision === 'deny' && r3?.denied === true && !f3.error, { hook: h3, result: r3, error: f3.error })

    // Turn 4: empty object {}
    fs.writeFileSync(rightsPath, '{}')
    await rig.userMail('badfile', 'PROOF-BAD-4: write after empty rights object.')
    const [, , , f4] = await rig.waitTurns('badfile', 4, { timeout: 30000 })
    const h4 = hookEvents('badfile').filter(x => x.tool === 'write_file')[2]
    const r4 = toolResults('badfile').filter(x => x.tool === 'write_file')[2]
    p.check('badfile (empty {} object): agy-hook fails closed with exit 0 + decision deny (never fails open)',
      h4?.exit_code === 0 && h4?.decision === 'deny' && r4?.denied === true && !f4.error, { hook: h4, result: r4, error: f4.error })
  }

  // ---- wrapper fail-closed when engine binary is missing ----
  const edieCwd = log('edie', 'start')[0]?.cwd
  const win = process.platform === 'win32'
  const origWrapper = edieCwd ? path.join(edieCwd, '.agents', win ? 'orgtree-rights.cmd' : 'orgtree-rights.sh') : null
  if (origWrapper && fs.existsSync(origWrapper)) {
    const tmpDir = path.join(rig.run.dir, 'wrapper-missing-exe-test')
    fs.mkdirSync(tmpDir, { recursive: true })
    const brokenWrapper = path.join(tmpDir, win ? 'orgtree-rights.cmd' : 'orgtree-rights.sh')
    const raw = fs.readFileSync(origWrapper, 'utf8')
    const missingBin = win ? 'Z:\\nonexistent-orgtree-engine-99999.exe' : '/nonexistent-orgtree-engine-99999'
    const broken = win
      ? raw.replace(/"[^"]*orgtree-engine[^"]*"/i, `"${missingBin}"`)
      : raw.replace(/'[^']*orgtree-engine[^']*'/i, `'${missingBin}'`)
    fs.writeFileSync(brokenWrapper, broken)
    if (!win) fs.chmodSync(brokenWrapper, 0o755)
    const run = win
      ? spawnSync('cmd', ['/D', '/C', brokenWrapper], { input: '{"toolCall":{"name":"write_file","args":{}}}', encoding: 'utf8', timeout: 10000 })
      : spawnSync('sh', ['-c', brokenWrapper], { input: '{"toolCall":{"name":"write_file","args":{}}}', encoding: 'utf8', timeout: 10000 })
    let parsed = null
    try { parsed = JSON.parse((run.stdout ?? '').trim()) } catch {}
    p.check('wrapper (missing engine binary): exits 0 and emits valid {"decision":"deny"} so agy 1.5.25+ stays fail-closed',
      run.status === 0 && parsed?.decision === 'deny' && /^orgtree: /.test(parsed?.reason ?? ''),
      { status: run.status, stdout: run.stdout, stderr: run.stderr, parsed })
  } else {
    p.check('wrapper (missing engine binary): generated wrapper exists', false, { origWrapper })
  }

  p.keep(rig, { agents: AGENTS, grep: /agy|Agy|hook|rights|deny/ })
  return p.summary()
}
