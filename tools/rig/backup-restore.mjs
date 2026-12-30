// tools/rig/backup-restore.mjs: a real backup and a real restore with the commands
// of the standalone engine (docs/rust-engine/backups.md, "Without the desktop").
//
// On a synthetic rig data root: two organizations with files, a backup while files
// and the database change, the backup checked by Orgtree and (with ORGTREE_RESTIC,
// the path of a restic program) by restic. Then the restore into an empty folder,
// killed halfway and started again; the restored files are compared byte for byte,
// and the engine starts on them with every organization stopped.
//
//   ORGTREE_RIG_ENGINE, ORGTREE_BACKUP_HELPER   the debug builds
//   ORGTREE_RIG_HOME                            your own folder
//   node tools/rig/backup-restore.mjs
//
// One PASS/FAIL line per check; the run folder is deleted when all of them pass.

import { spawn } from 'node:child_process'
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

import { assertSafeRoot, cleanEnv, engineExe, fakeCliExe, fakeHome, freePort, killTree, newRunId, pgBin, rigHome, rigProfileEnv, runsDir, writeRun } from './lib.mjs'

const helper = process.env.ORGTREE_BACKUP_HELPER
if (!helper || !fs.existsSync(helper)) throw new Error('ORGTREE_BACKUP_HELPER must name the built orgtree-backup program')
const restic = process.env.ORGTREE_RESTIC
const SMALL = Number(process.env.ORGTREE_RIG_BACKUP_FILES || 6000)

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const results = []
function check(name, ok, extra = '') {
  results.push({ name, ok: !!ok })
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${extra ? ` (${extra})` : ''}`)
}
async function waitFor(label, fn, ms) {
  for (const end = Date.now() + ms; ;) {
    const v = await fn()
    if (v) return v
    if (Date.now() > end) throw new Error(`timed out waiting for ${label}`)
    await sleep(50)
  }
}

const home = rigHome()
const id = newRunId('backup')
const dir = path.join(runsDir(home), id)
const [data, back, repo] = ['data', 'back', 'backups'].map((n) => path.join(dir, n))
for (const d of [data, back]) assertSafeRoot(d)
for (const d of ['tmp', 'data', 'back', 'backups', 'fakecli/log']) fs.mkdirSync(path.join(dir, d), { recursive: true })
const marker = (root) => fs.writeFileSync(path.join(root, '.orgtree-rig-root'), JSON.stringify({ rig: 1, created: new Date().toISOString(), run: id }))
marker(data)
fakeHome(data)
fs.writeFileSync(path.join(dir, 'fakecli', 'scenario.json'), JSON.stringify({ default: { turns: [{ steps: [{ text: 'OK.' }] }] } }))
writeRun(dir, { id, created: new Date().toISOString(), status: 'starting', dir, data, by: 'backup-restore.mjs' })

const [exe, fake, pg] = [engineExe(), fakeCliExe(), pgBin(home)]
const live = new Set()

const envFor = (root, extra = {}) => ({
  // the profile stays in the first root: a restore wants its own one empty
  ...cleanEnv(), ...rigProfileEnv(data, { tmp: path.join(dir, 'tmp') }),
  ORGTREE_DATA: root, ORGTREE_P03_PG_BIN: pg, ORGTREE_BACKUP_HELPER: helper,
  ORGTREE_ENGINE_SAFE_START: '1', ORGTREE_ENGINE_RIG: '1', ORGTREE_NET_OFFLINE: '1', ORGTREE_BIND: '127.0.0.1',
  ORGTREE_CLAUDE_BIN: fake, ORGTREE_CODEX_BIN: fake, ORGTREE_AGY_BIN: fake, ORGTREE_OPENCODE_BIN: fake,
  ORGTREE_FAKECLI_DIR: path.join(dir, 'fakecli'), ORGTREE_FAKECLI_HOME: path.join(data, 'rig-home'), ...extra,
})

function start(program, args, env) {
  const child = spawn(program, args, { cwd: dir, env, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true })
  const run = { child, out: '', err: '', code: null }
  child.stdout.on('data', (d) => { run.out += d })
  child.stderr.on('data', (d) => { run.err += d })
  live.add(run)
  run.ended = new Promise((resolve) => child.on('close', (code) => { run.code = code ?? -1; live.delete(run); resolve(run) }))
  return run
}
const backup = (root, args, extra) => start(exe, ['backup', ...args], envFor(root, extra))
const said = (r) => `exit ${r.code}: ${(r.out + r.err).trim().split(/[\r\n]+/).slice(-2).join(' / ').slice(0, 300)}`

async function engine(root) {
  const port = await freePort()
  const run = start(exe, ['standalone'], envFor(root, { ORGTREE_PORT: String(port) }))
  await waitFor('the engine', () => {
    if (run.code !== null) throw new Error(`the engine ended: ${said(run)}`)
    return run.out.includes('"ready"')
  }, 240000)
  const headers = { Authorization: `Bearer ${fs.readFileSync(path.join(root, 'standalone-token'), 'utf8').trim()}`, 'Content-Type': 'application/json' }
  const call = async (method, route, body) => {
    const r = await fetch(`http://127.0.0.1:${port}${route}`, { method, headers, body: body && JSON.stringify(body) })
    const text = await r.text()
    try { return { status: r.status, body: JSON.parse(text) } } catch { return { status: r.status, body: text } }
  }
  const mcp = (route, name, args) => call('POST', route, { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } })
  const stop = async () => { await call('POST', '/api/desktop/shutdown'); await waitFor('the engine to end', () => run.code !== null, 90000) }
  return { call, mcp, stop }
}

const hash = (file) => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex')
function files(root) {
  const all = new Map()
  for (const e of fs.readdirSync(root, { recursive: true, withFileTypes: true })) {
    const f = path.join(e.parentPath, e.name)
    if (e.isFile()) all.set(path.relative(root, f), hash(f))
  }
  return all
}

try {
  // two organizations, one of them left out of the backup
  let e = await engine(data)
  for (const name of ['Kept Org', 'Other Org']) await e.mcp('/api/mcp', 'orgtree_create_org', { name })
  const orgs = await e.call('GET', '/api/orgs')
  check('two organizations exist', /kept-org/.test(JSON.stringify(orgs.body)) && /other-org/.test(JSON.stringify(orgs.body)), `status ${orgs.status}`)
  const [kept, other] = ['kept-org', 'other-org'].map((s) => path.join(data, 'scratch', s, 'worker'))
  for (const d of [kept, other]) fs.mkdirSync(d, { recursive: true })
  for (let i = 0; i < SMALL; i++) {
    const d = path.join(kept, `d${i % 60}`)
    if (i < 60) fs.mkdirSync(d)
    fs.writeFileSync(path.join(d, `f${i}.txt`), crypto.randomBytes(1 + (i * 37) % 9000))
  }
  for (const n of [1, 2, 3]) fs.writeFileSync(path.join(kept, `big${n}.bin`), crypto.randomBytes(100 * 1024 * 1024))
  fs.writeFileSync(path.join(kept, 'näme with spaces – 日本.md'), 'x')
  fs.writeFileSync(path.join(kept, 'empty'), '')
  fs.writeFileSync(path.join(other, 'left out.txt'), 'x')
  const want = files(path.join(data, 'scratch', 'kept-org'))

  const place = await backup(data, ['place', repo]).ended
  const key = /Recovery key: (\S+)/.exec(place.out)?.[1] ?? ''
  check('a place is set and the key is shown', place.code === 0 && key.length === 47, place.code === 0 ? '' : said(place))

  // the database and a log change while the backup runs
  let writing = true
  const log = path.join(kept, 'growing.log')
  const writer = (async () => {
    for (let n = 0; writing; n++) {
      fs.appendFileSync(log, `${n}\n`)
      await e.mcp('/api/orgs/kept-org/mcp', 'orgtree_work', { action: 'create', title: `Item ${n}`, objective: 'Written during a backup' })
      await sleep(20)
    }
  })()
  const made = await backup(data, ['now', '--without', 'other-org']).ended
  writing = false
  await writer
  check('a backup is made while data changes', made.code === 0, said(made))
  const second = await backup(data, ['now', '--without', 'other-org']).ended
  check('a second backup is made', second.code === 0, said(second))
  const list = await backup(data, ['list']).ended
  const runs = list.out.trim().split(/\r?\n/).map((l) => l.split(/\s+/)[0])
  check('both backups are listed', runs.length === 2, said(list))
  const sound = await backup(data, ['check', runs[0]]).ended
  check('Orgtree reads the backup back and starts its database', sound.code === 0, said(sound))
  const items = async (x) => JSON.stringify((await x.mcp('/api/orgs/kept-org/mcp', 'orgtree_work', { action: 'list' })).body).split('Item ').length
  const had = await items(e)
  await e.stop()

  if (restic) {
    const r = await start(restic, ['-r', repo, 'check', '--read-data', '--no-lock'], { ...envFor(data), RESTIC_PASSWORD: key }).ended
    check('restic finds no error in the backups', r.code === 0 && /no errors were found/.test(r.out), said(r))
  }

  const wrong = await backup(back, ['restore', '--from', repo], { ORGTREE_BACKUP_KEY: key.replace(/^./, (c) => (c === 'A' ? 'B' : 'A')) }).ended
  check('a wrong key brings nothing back', wrong.code !== 0 && fs.readdirSync(back).length === 0, said(wrong))

  // killed halfway, then started again
  const first = backup(back, ['restore', '--from', repo], { ORGTREE_BACKUP_KEY: key })
  const there = path.join(back, 'scratch', 'kept-org', 'worker')
  await waitFor('half of the files', () => first.code !== null || (fs.existsSync(there) && fs.readdirSync(there, { recursive: true }).length > SMALL / 3), 240000)
  check('the restore is killed while it runs', first.code === null)
  killTree(first.child.pid)
  await first.ended
  const half = start(exe, ['standalone'], envFor(back, { ORGTREE_PORT: String(await freePort()) }))
  await Promise.race([half.ended, sleep(60000)])
  check('no engine starts on half a restore', half.code > 0 && /not finished/.test(half.out + half.err), said(half).slice(-200))
  if (half.code === null) { killTree(half.child.pid); await half.ended }
  const whole = await backup(back, ['restore', '--from', repo], { ORGTREE_BACKUP_KEY: key }).ended
  check('the same restore goes on and ends', whole.code === 0, said(whole))

  const got = files(path.join(back, 'scratch', 'kept-org'))
  const differ = [...want].filter(([f, h]) => got.get(f) !== h).map(([f]) => f)
  check('every file is back, byte for byte', differ.length === 0, `${want.size} files${differ.length ? `, not the same: ${differ.slice(0, 5).join(', ')}` : ''}`)
  check('the organization that was left out has no files', !fs.existsSync(path.join(back, 'scratch', 'other-org', 'worker', 'left out.txt')))

  marker(back)
  e = await engine(back)
  const latches = await Promise.all(['kept-org', 'other-org'].map(async (slug) => (await e.call('GET', `/api/orgs/${slug}`)).body.killswitch))
  check('every organization is stopped', latches.every(Boolean), JSON.stringify(latches))
  const has = await items(e)
  check('the docket is back', has === had && has > 1, `${has - 1} of ${had - 1} items`)
  await e.stop()
} catch (e) {
  check(`the run got to its end: ${e.message}`, false)
} finally {
  for (const r of live) killTree(r.child.pid)
  await Promise.all([...live].map((r) => r.ended))
  writeRun(dir, { status: 'stopped' })
}

const failed = results.filter((r) => !r.ok).length
if (!failed) fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 })
console.log(`\n${results.length - failed}/${results.length} checks passed${failed ? `; run kept at ${dir}` : ''}`)
process.exit(failed ? 1 : 0)
