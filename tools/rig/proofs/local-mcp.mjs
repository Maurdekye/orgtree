// Proof: another program on this computer controls the desktop's engine over MCP (docs/rust-engine/local-mcp.md).
// Real engine and sockets, no model. With `--claude <claude.exe>` Claude Code's own MCP client does it as well: the real
// CLI in a home of its own, set up with the very line the settings show, its model played by tools/rig/fakellm.mjs. It then
// starts once more the way Orgtree starts an agent, in that same home, and must not have the connection.
//
//   node tools/rig/rig.mjs run tools/rig/proofs/local-mcp.mjs [--claude <exe>] [--ui <renderer bundle>]
//
// With a renderer bundle (Session 0 only) the settings page is worked as well: tools/rig/desktop/local-mcp.cjs, 5 captures.
import { spawn } from 'node:child_process'
import fs from 'node:fs'
import http from 'node:http'
import net from 'node:net'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { runDesktop } from '../desktop.mjs'
import { startFakeLlm } from '../fakellm.mjs'
import { freePort } from '../lib.mjs'
import { Proof } from '../proof.mjs'

export function setup() { return { fixture: 'basic' } }

const HIRE = { tier: 'opus', grant: 0, charter: 'Synthetic fixture only', index: 0, add_dirs: [], org_visibility: 'team',
  tools: { bash: false, web: false, edit: false, subagents: false, mcp: [] } }

/** One POST as a program sends it (node's own http, so that Host and Origin are what is given). */
const post = (url, key, body, headers = {}) => new Promise((resolve, reject) => {
  const data = JSON.stringify(body)
  const req = http.request(url, { method: 'POST', agent: false, headers: { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(data),
    ...(key && { Authorization: `Bearer ${key}` }), ...headers } }, res => {
    let text = ''
    res.on('data', c => { text += c }).on('end', () => { let json = null; try { json = JSON.parse(text) } catch { /* shown as text */ } resolve({ status: res.statusCode, json, text }) })
  })
  req.on('error', reject)
  req.end(data)
})

/** Claude Code with a home of its own and nothing of this process's: no real sign-in is ever read. */
function claude(exe, home, args, { env = {}, input = '' } = {}) {
  const clean = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(CLAUDE|ANTHROPIC|ORGTREE|MCP|OPENAI|AWS|GOOGLE)/i.test(k)))
  const work = path.join(home, 'work')
  fs.mkdirSync(work, { recursive: true })
  return new Promise((resolve, reject) => {
    const child = spawn(exe, args, { cwd: work, windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'],
      env: { ...clean, HOME: home, USERPROFILE: home, APPDATA: path.join(home, 'appdata'), LOCALAPPDATA: path.join(home, 'local'),
        DISABLE_AUTOUPDATER: '1', CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: '1', ...env } })
    let out = '', err = ''
    child.stdout.on('data', c => { out += c })
    child.stderr.on('data', c => { err += c })
    const limit = setTimeout(() => child.kill(), 120000)
    child.on('error', reject)
    child.on('close', code => { clearTimeout(limit); resolve({ code, out, err }) })
    child.stdin.end(input)
  })
}

export default async function (rig, { flags = {} } = {}) {
  const p = new Proof('local-mcp')
  const port = await freePort()
  const off = await rig.api('GET', '/api/local-mcp')
  p.check('off at first', off.on === false && off.state === 'off' && off.key === null, off)
  const on = await rig.api('PUT', '/api/local-mcp', { on: true, port })
  const { key, command } = on.made ?? {}
  p.check('switched on: it stands, and its answer has the key', on.state === 'on' && /^[0-9a-f]{64}$/.test(key ?? '') && command.includes(on.url), { ...on, made: !!on.made })

  let n = 0
  const call = async (name, args, k = key) => {
    const r = await post(on.url, k, { jsonrpc: '2.0', id: ++n, method: 'tools/call', params: { name, arguments: args } })
    const text = r.json?.result?.content?.[0]?.text ?? r.text
    let said = text
    try { said = JSON.parse(text) } catch { /* a sentence */ }
    return { status: r.status, failed: r.json?.result?.isError === true, said }
  }
  const made = await call('orgtree_create_org', { name: 'Made by a program' })
  const org = made.said?.slug
  p.check('an organization is created', made.status === 200 && !made.failed && !!org, made)
  const feed = await rig.api('GET', '/api/orgs')
  p.check("the desktop's own list has it at once", JSON.stringify(feed).includes(`"${org}"`), org)
  const settings = await call('orgtree_settings', { scope: 'org', org })
  p.check('it is an ordinary one, not headless', settings.said?.effective?.headless !== true && settings.said?.stored?.headless !== true, settings.said?.stored)
  const hired = await call('orgtree_hire', { org, name: 'worker', ...HIRE })
  p.check('an agent is hired in it, through the same connection', !hired.failed, hired)
  const mailed = await call('orgtree_message', { org, metadata: { to: 'worker', notice: true }, body: 'From a program' })
  const mail = rig.one("SELECT m.body, m.via FROM ot.mail m WHERE m.body = 'From a program'")
  p.check('its mail is the user\'s, and says it came through another program', mailed.said?.sent === true && mail?.via?.id === 'local-mcp', { mailed, mail })
  const nowhere = await call('orgtree_chart', {})
  p.check('a call that names no organization is told so', nowhere.failed && String(nowhere.said).includes('`org` is required'), nowhere)
  const keys = await call('orgtree_client_tokens', { action: 'create', name: 'mine' })
  p.check('the key makes no key', keys.failed, keys)

  const list = { jsonrpc: '2.0', id: 1, method: 'tools/list' }
  const page = await post(on.url, key, list, { Origin: 'https://example.invalid' })
  const rebound = await post(on.url, key, list, { Host: 'example.invalid' })
  const none = await post(on.url, null, list)
  p.check('a web page, another host name and no key are refused', [page, rebound, none].every(r => r.status === 403), [page, rebound, none])

  if (flags.claude) {
    const home = path.join(rig.data, 'other-program-home')
    fs.mkdirSync(home, { recursive: true })
    // the line as it is shown, read as a shell reads it
    const words = [...command.matchAll(/"([^"]*)"|(\S+)/g)].map(m => m[1] ?? m[2])
    const add = await claude(flags.claude, home, words.slice(1))
    p.check('Claude Code takes the line as it is shown', add.code === 0, { code: add.code, err: add.err.slice(0, 400) })
    const llm = await startFakeLlm({ rules: [
      { match: ['STAFF IT'], tool: 'orgtree_list_orgs', input: {} },
      { afterCall: ['"name":"By Claude Code"'], tool: 'orgtree_hire', input: { org: 'by-claude-code', name: 'helper', ...HIRE } },
      { afterCall: ['"name":"helper"'], tool: 'orgtree_message', input: { org: 'by-claude-code', metadata: { to: 'helper', notice: true }, body: 'Hello from Claude Code' } },
      { afterCall: ['Hello from Claude Code'], text: 'ALL DONE' },
      { afterCall: ['{}'], tool: 'orgtree_create_org', input: { name: 'By Claude Code' } },
    ] })
    const env = { ANTHROPIC_BASE_URL: llm.url, ANTHROPIC_API_KEY: 'synthetic-not-a-key', ENABLE_TOOL_SEARCH: 'false' }
    const print = ['-p', '--output-format', 'stream-json', '--verbose', '--model', 'sonnet']
    const init = out => out.split('\n').map(l => { try { return JSON.parse(l) } catch { return null } }).find(m => m?.type === 'system' && m.subtype === 'init')
    try {
      const run = await claude(flags.claude, home, [...print, '--allowedTools', 'mcp__orgtree'], { env, input: 'STAFF IT' })
      const seen = init(run.out)
      p.check("Claude Code's own client connects", seen?.mcp_servers?.some(s => s.name === 'orgtree' && s.status === 'connected'), { servers: seen?.mcp_servers, code: run.code, err: run.err.slice(0, 400) })
      const there = rig.sql("SELECT a.name, m.body FROM ot.orgs o JOIN ot.agents a ON a.org_id=o.id LEFT JOIN ot.mail m ON m.org_id=o.id AND m.body='Hello from Claude Code' WHERE o.slug='by-claude-code'")
      p.check('it lists, creates an organization, hires in it and writes to the agent', run.out.includes('ALL DONE') && there.length === 1 && there[0].name === 'helper' && there[0].body === 'Hello from Claude Code',
        { there, asked: llm.requests.filter(r => r.reply).map(r => ({ tools: r.tools, orgtree: r.orgtree_tools, call: r.tool_call, reply: r.reply })), results: run.out.split('\n').filter(l => l.includes('tool_result')).map(l => l.slice(0, 400)) })
      // as an agent's CLI is started: its servers are the ones Orgtree gives it, whatever the home holds
      const servers = path.join(home, 'agent-servers.json')
      fs.writeFileSync(servers, JSON.stringify({ mcpServers: {} }))
      const agent = await claude(flags.claude, home, [...print, '--strict-mcp-config', '--mcp-config', servers], { env, input: 'Hello' })
      const given = init(agent.out)
      p.check('started as an agent in the same home, it does not have the connection', Array.isArray(given?.mcp_servers) && given.mcp_servers.length === 0 && !given.tools.some(t => t.includes('orgtree')),
        { servers: given?.mcp_servers, code: agent.code, err: agent.err.slice(0, 400) })
    } finally { await llm.close() }
  }

  const next = await rig.api('POST', '/api/local-mcp/key')
  const [old, fresh] = [await post(on.url, key, list), await post(on.url, next.made.key, list)]
  p.check('a new key: the old one is refused, the new one works', old.status === 403 && fresh.status === 200, { old: old.status, fresh: fresh.status })
  await rig.api('PUT', '/api/local-mcp', { on: false })
  const gone = await post(on.url, next.made.key, list).then(r => `answered ${r.status}`, e => e.code)
  p.check('off: nothing listens', gone === 'ECONNREFUSED', gone)

  let shown = null
  if (flags.ui) {
    const taken = net.createServer()
    await new Promise(resolve => taken.listen(0, '127.0.0.1', resolve))
    try {
      const run = await runDesktop(rig, fileURLToPath(new URL('../desktop/local-mcp.cjs', import.meta.url)),
        { preset: '1100x800', out: path.join(p.dir, 'desktop'), timeout: 180000, args: { taken: taken.address().port, free: await freePort() } })
      const ui = run.value ?? run
      shown = /Bearer ([0-9a-f]{64})/.exec(ui.dialog ?? '')?.[1] ?? null
      p.check('the settings page: off, on with its address, the new key once, a taken port said, another port on', /Now Off/.test(ui.off) && ui.on?.includes(on.url) && !!shown
        && !ui.free?.includes(shown) && /Port in use/.test(ui.taken) && /Now On/.test(ui.free), { ...ui, dialog: ui.dialog?.replaceAll(shown ?? '-', '****') })
    } finally { taken.close() }
  }

  const secrets = [key, next.made.key, ...(shown ? [shown] : [])]
  const logs = path.join(rig.data, 'diagnostics', 'logs')
  const files = fs.existsSync(logs) ? fs.readdirSync(logs, { recursive: true }).map(f => path.join(logs, String(f))).filter(f => fs.statSync(f).isFile()) : []
  const leaks = [...files, path.join(rig.data, 'local-mcp.json')].filter(f => { const text = fs.readFileSync(f, 'utf8'); return secrets.some(s => text.includes(s)) })
  const control = files.some(f => fs.readFileSync(f, 'utf8').includes('/orgtree/mcp'))
  p.check('no key is in a log or in the settings file', control && leaks.length === 0, { files: files.length, control, leaks })
  p.keep(rig, { grep: /ERROR/ })
  return p.summary()
}
