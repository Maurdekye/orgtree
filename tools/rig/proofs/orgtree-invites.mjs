// tools/rig/proofs/orgtree-invites.mjs: invite files between real engines
// (docs/rust-engine/orgtree-invites.md), and a script's key (GitHub #13).
//
// Three real engines, each with its own database: a desktop that lets others
// in ("PC-HOST"), a headless one, and this run's own, the computer that opens
// the files ("PC-SAM"). Everything is on loopback, with the fake CLIs.
//
//   1. an *.org-invite of a desktop: looked at, accepted, used once, taken back
//   2. an *.orgtree-invite raises the same connection to full access: every
//      organization, the app settings, and never who may come in
//   3. a script's key: the commands of the user guide (docs/collaborating.md),
//      as they are written there, change "Agents at once"; a turn that waits
//      starts at once
//   4. the hosting desktop starts again: everybody is still let in
//   5. full access is taken back in place; the key is revoked
//   6. a headless engine: the command writes both kinds of file
//
//   node tools/rig/rig.mjs run tools/rig/proofs/orgtree-invites.mjs
//   node tools/rig/rig.mjs run tools/rig/proofs/orgtree-invites.mjs --ui <renderer bundle>   (Session 0 only)
//
// With a renderer bundle two windows follow (tools/rig/desktop/orgtree-invites.cjs).

import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'

import { runDesktop } from '../desktop.mjs'
import { startFakeLlm } from '../fakellm.mjs'
import { farEngine } from '../far.mjs'
import { REPO, RIG_DIR, cleanEnv, freePort, touch } from '../lib.mjs'
import { Proof } from '../proof.mjs'
import { sessionId } from '../steps.mjs'

const HOST = 'PC-HOST'
const ME = 'PC-SAM'
const MODEL = 'fake-model:latest'
const HOLD = 'hold the line'
const SCENARIO = { agents: {}, default: { turns: [{ match: [HOLD], steps: [{ sleep_ms: 180000 }, { text: 'Held.' }] }, { name: 'default', steps: [{ text: 'OK.' }] }] } }
const CODE = /oti1_[0-9A-HJKMNP-TV-Z]{26}/

export function setup() { process.env.COMPUTERNAME = ME; return { fixture: 'basic' } }

export default async function (rig) {
  const proof = new Proof('orgtree-invites')
  const far = farEngine(rig, { scenario: SCENARIO, role: 'the hosting desktop of proofs/orgtree-invites.mjs', desktop: { computer: HOST } })
  const headless = farEngine(rig, { scenario: SCENARIO, role: 'the headless engine of proofs/orgtree-invites.mjs', folder: 'headless' })
  const host = (method, route, body) => far.call(method, route, { body })
  const near = async (method, route, { body, remote } = {}) => {
    touch(rig.dir)
    const res = await fetch(rig.url + route, { method, headers: { 'X-Orgtree-Desktop-Token': rig.token, 'Content-Type': 'application/json', ...(remote ? { 'X-Orgtree-Remote': remote } : {}) },
      body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(60000) })
    const text = await res.text()
    let json = null
    try { json = JSON.parse(text) } catch { /* not JSON */ }
    return { status: res.status, json, text }
  }
  const views = async () => (await near('GET', '/api/remotes')).json?.remotes ?? []
  const viewOf = async id => (await views()).find(v => v.id === id) ?? null
  const until = (what, fn, timeout = 30000) => rig.waitFor(fn, { timeout, every: 250, what }).catch(() => null)
  const connected = (id, more = () => true) => until('the connection', async () => { const v = await viewOf(id); return v?.state === 'connected' && more(v) ? v : null }, 60000)
  const open = made => near('POST', '/api/remotes/invite', { body: { content: made.content, file_name: made.file_name } })
  const look = made => near('POST', '/api/remotes/invite/look', { body: { content: made.content, file_name: made.file_name } })
  const slugs = v => (v?.orgs ?? []).filter(o => !o.gone).map(o => o.remote_slug).sort()
  const short = r => ({ status: r.status, code: r.json?.code, detail: r.json?.detail })
  const codes = []
  let llm = null
  if (rig.run.ui && sessionId() !== 0) {
    proof.check('the windows run in Windows Session 0 only', false, { session: sessionId() })
    return proof.summary()
  }
  try {
    await far.start()
    for (const name of ['Far Lab', 'Far Annex']) await far.api('POST', '/api/orgs', { name, dirs: [], net_autoconnect: false })
    const port = await freePort()
    const door = `http://127.0.0.1:${port}`
    await far.api('PUT', '/api/remote-access', { port })

    // ------------------------------------------------------------ 1. an *.org-invite of a desktop
    const early = await host('POST', '/api/remote-access/invites', { access: 'org', orgs: ['far-lab'], addresses: [door] })
    proof.check('an organization that is not shared can\'t be given', early.status === 409, short(early))
    await far.api('PUT', '/api/remote-access/orgs/far-lab', { on: true })
    const made = await far.api('POST', '/api/remote-access/invites', { access: 'org', orgs: ['far-lab'], addresses: [door], note: 'Welcome', valid: '1h' })
    codes.push(CODE.exec(made.content)?.[0])
    proof.check('the owner makes an *.org-invite; the list of open invites holds no code', /\.org-invite$/.test(made.file_name) && !!codes[0] && !(await host('GET', '/api/remote-access/invites')).text.includes(codes[0]), { file: made.file_name })
    const says = await look(made)
    proof.check('opened, it says what it gives, whose it is and where, and connects nothing', says.status === 200 && says.json?.access === 'org' && says.json?.install?.name === HOST && says.json?.standing === 'new'
      && JSON.stringify(says.json?.organizations) === '["Far Lab"]' && says.json?.note === 'Welcome' && (await views()).length === 0, says.json)
    const own = await host('POST', '/api/remotes/invite', { content: made.content, file_name: made.file_name })
    proof.check('the computer that made it can\'t use it itself', own.status >= 400 && own.status < 500, short(own))
    const added = await open(made)
    const id = added.json?.remote?.id
    const first = await connected(id)
    proof.check('accepted: connected, with org access and that organization only', added.status === 200 && added.json?.happened === 'added' && first?.access === 'org' && JSON.stringify(slugs(first)) === '["far-lab"]',
      { ...short(added), happened: added.json?.happened, access: first?.access, orgs: slugs(first) })
    const spent = await far.door(port, 'POST', '/api/orgtree-invite/redeem', { body: { id: made.invite.id, code: codes[0], name: 'Orgtree desktop (PC-THIRD)' } })
    proof.check('a second computer gets nothing with it', spent.status === 403 && spent.json?.code === 'invite_used', short(spent))
    const settings = await near('GET', '/api/app-settings/runtime', { remote: id })
    const change = await near('POST', '/api/defaults', { remote: id, body: { default_effort: 'high' } })
    proof.check('org access changes no app setting there', change.status === 403, { read: settings.status, change: short(change) })
    const second = await far.api('POST', '/api/remote-access/invites', { access: 'org', orgs: ['far-lab'], addresses: [door] })
    codes.push(CODE.exec(second.content)?.[0])
    await far.api('DELETE', `/api/remote-access/invites/${second.invite.id}`)
    const gone = await open(second)
    proof.check('an invite that was taken back says so', gone.status >= 400 && gone.json?.code === 'invite_revoked', short(gone))

    // ------------------------------------------------------------ 2. raised to full access
    const shut = await host('POST', '/api/remote-access/invites', { access: 'full', addresses: [door] })
    proof.check('full access is given only while its owner switched it on', shut.status === 409, short(shut))
    await far.api('PUT', '/api/remote-access/full', { on: true })
    const full = await far.api('POST', '/api/remote-access/invites', { access: 'full', addresses: [door] })
    codes.push(CODE.exec(full.content)?.[0])
    const renamed = await open({ content: full.content, file_name: 'innocent.org-invite' })
    proof.check('named like the smaller kind it is refused', renamed.status === 400 && renamed.json?.code === 'invite_says_less', short(renamed))
    const raised = await open(full)
    const all = await connected(id, v => v.access === 'full' && slugs(v).length === 2)
    proof.check('an *.orgtree-invite raises the same connection: every organization, one connection', raised.json?.happened === 'upgraded' && slugs(all).join() === 'far-annex,far-lab' && (await views()).length === 1,
      { ...short(raised), happened: raised.json?.happened, access: (await viewOf(id))?.access, orgs: slugs(await viewOf(id)) })
    const effort = await near('POST', '/api/defaults', { remote: id, body: { default_effort: 'high' } })
    proof.check('its app settings can be changed from here', effort.status === 200, short(effort))

    // ------------------------------------------------------------ 3. a script's key
    llm = await startFakeLlm({ log: path.join(proof.dir, 'fakellm.jsonl'), models: [{ name: MODEL, context: 131072, running: 65536 }], rules: [] })
    const server = await far.api('POST', '/api/langservers', { preset: 'ollama', address: llm.url, harness: 'claude-code', label: 'Shared GPU', max_agents: 1, models: [{ id: MODEL, context: 65536 }] })
    const sid = server.server?.id
    const tier = Object.values(server.server?.models ?? {})[0]?.tier
    const names = ['anna', 'bert', 'cora']
    for (const name of names) await far.api('POST', '/api/orgs/far-lab/ops', { op: 'hire', name, tier, grant: 1, title: 'on the shared GPU', charter: 'You exist only in test runs.' })
    const running = () => names.filter(n => far.fakeLog(n).some(l => l.kind === 'turn'))
    for (const name of names) await far.api('POST', `/api/orgs/far-lab/nodes/${name}/message`, { text: HOLD })
    await until('the first turn', () => running().length > 0, 60000)
    await new Promise(r => setTimeout(r, 6000))
    proof.check('one agent at once: one turn runs, two wait', running().length === 1, running())
    const key = (await far.api('POST', '/api/remote-access/keys', { name: 'Night shift' }))
    const withKey = (method, route, body) => far.door(port, method, route, { token: key.key, body })
    const app = await withKey('GET', '/api/app-settings/runtime')
    const never = [await withKey('GET', '/api/remote-access'), await withKey('POST', '/api/remote-access/keys', { name: 'mine' }),
      await withKey('POST', '/api/remote-access/invites', { access: 'full', addresses: [door] }), await withKey('PUT', '/api/remote-access/full', { on: false })]
    proof.check('full access reads the app settings, and never who may come in: no list, no key, no invite, no switch', app.status === 200 && never.every(r => r.status === 403 && r.json?.code === 'E17'),
      { app: app.status, never: never.map(short) })
    const guide = fs.readFileSync(path.join(REPO, 'docs', 'collaborating.md'), 'utf8').replace(/\r\n/g, '\n')
    // the guide's own commands, with this run's folder, port and server id in place of the reader's
    const home = path.join(rig.dir, 'script-home')
    fs.mkdirSync(home, { recursive: true })
    const mine = text => text.replaceAll('127.0.0.1:7431', `127.0.0.1:${port}`).replaceAll('/langservers/ollama', `/langservers/${sid}`).replaceAll('$HOME', home.replaceAll('\\', '/'))
    const cron = mine(/^0 23 \* \* \* (curl .*)$/m.exec(guide)[1]).replace(/"max_agents":\d+/, '"max_agents":2')
    const ps = mine(/^```powershell\n(param\(\[int\]\$Agents\)[\s\S]*?)```/m.exec(guide)[1])
    fs.writeFileSync(path.join(home, 'agents-at-once.ps1'), ps)
    const keyFile = path.join(home, '.orgtree-key')
    fs.writeFileSync(keyFile, `Authorization: Bearer ${key.key}\n`)
    const bash = 'C:\\Program Files\\Git\\bin\\bash.exe'
    const cronRun = spawnSync(bash, ['-c', cron], { env: cleanEnv(), encoding: 'utf8', windowsHide: true })
    const number = async () => ((await far.api('GET', '/api/langservers')).servers ?? []).find(s => s.id === sid)?.max_agents
    const two = await until('the second turn', () => running().length === 2, 15000)
    proof.check('the guide\'s cron line raises "Agents at once" to 2, and one waiting turn starts at once', cronRun.status === 0 && await number() === 2 && !!two, { status: cronRun.status, err: cronRun.stderr.slice(0, 300), number: await number(), running: running() })
    fs.writeFileSync(keyFile, key.key)
    const psRun = n => spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(home, 'agents-at-once.ps1'), String(n)], { env: cleanEnv(), encoding: 'utf8', windowsHide: true })
    const eight = psRun(8)
    const three = await until('the third turn', () => running().length === 3, 15000)
    proof.check('the guide\'s Windows script raises it to 8, and the last waiting turn starts', eight.status === 0 && await number() === 8 && !!three, { status: eight.status, err: eight.stderr.slice(0, 300), number: await number(), running: running() })
    const one = psRun(1)
    proof.check('and lowers it to 1 again', one.status === 0 && await number() === 1, { status: one.status, number: await number() })

    // ------------------------------------------------------------ 4. the hosting desktop starts again
    await far.stop()
    await far.start()
    const back = await connected(id, v => v.access === 'full')
    const broken = fs.readdirSync(far.data).filter(f => f.includes('.broken-'))
    const again = psRun(3)
    proof.check('after a restart the computer and the key are still let in, and no list was put aside', !!back && again.status === 0 && await number() === 3 && broken.length === 0,
      { state: (await viewOf(id))?.state, script: again.status, err: again.stderr.slice(0, 200), broken })

    // ------------------------------------------------------------ 5. taken back
    const listed = (await far.api('GET', '/api/remote-access')).full.computers
    const pc = listed.find(c => c.id !== key.id)
    await far.api('PUT', `/api/remote-access/computers/${pc?.id}`, { access: 'org', orgs: ['far-lab'] })
    const less = await connected(id, v => v.access === 'org')
    proof.check('full access is taken back in place: the connection stays with the organization it keeps', listed.length === 2 && slugs(less).join() === 'far-lab', { listed: listed.map(c => c.name), access: (await viewOf(id))?.access, orgs: slugs(await viewOf(id)) })
    await far.api('DELETE', `/api/remote-access/computers/${key.id}`)
    const dead = psRun(5)
    proof.check('a revoked key opens nothing', dead.status !== 0 && await number() === 3, { status: dead.status, number: await number() })

    // ------------------------------------------------------------ 6. a headless engine and its command
    await headless.start()
    for (const name of ['Base One', 'Base Two']) await headless.api('POST', '/api/orgs', { name, dirs: [], net_autoconnect: false })
    const out = path.join(rig.dir, 'invite-files')
    fs.mkdirSync(out, { recursive: true })
    const cli = (...args) => spawnSync(path.join(rig.dir, 'bin', 'orgtree-engine.exe'), ['invite', ...args], { env: { ...cleanEnv(), ORGTREE_DATA: headless.data, ORGTREE_BIND: '127.0.0.1', ORGTREE_PORT: String(headless.port), ORGTREE_ENGINE_RIG: '1' }, encoding: 'utf8', windowsHide: true })
    const at = `http://127.0.0.1:${headless.port}`
    const none = cli('create', '--address', at)
    proof.check('the command never guesses what an invite gives', none.status !== 0 && fs.readdirSync(out).length === 0, { status: none.status, out: (none.stdout + none.stderr).slice(0, 400) })
    const file = kind => { const name = fs.readdirSync(out).find(f => f.endsWith(kind)); return name ? { file_name: name, content: fs.readFileSync(path.join(out, name), 'utf8') } : null }
    const c1 = cli('create', '--org', 'base-one', '--address', at, '--name', 'Build server', '--out', out)
    const orgFile = file('.org-invite')
    codes.push(CODE.exec(orgFile?.content ?? '')?.[0])
    const h1 = orgFile ? await open(orgFile) : null
    const hv = await connected(h1?.json?.remote?.id)
    proof.check('the command writes an *.org-invite; opened, this computer has that organization only', c1.status === 0 && h1?.json?.happened === 'added' && hv?.access === 'org' && slugs(hv).join() === 'base-one' && hv?.name === 'Build server',
      { cli: c1.status, said: (c1.stdout + c1.stderr).slice(0, 300), open: h1 && short(h1), name: hv?.name, access: hv?.access, orgs: slugs(hv) })
    const outside = await near('GET', '/api/orgs/base-two', { remote: hv?.id })
    proof.check('and not the other one', outside.status === 403 || outside.status === 404, short(outside))
    const c2 = cli('create', '--full-access', '--address', at, '--out', out)
    const fullFile = file('.orgtree-invite')
    codes.push(CODE.exec(fullFile?.content ?? '')?.[0])
    const h2 = fullFile ? await open(fullFile) : null
    const hf = await connected(hv?.id, v => v.access === 'full' && slugs(v).length === 2)
    proof.check('the command writes an *.orgtree-invite; it raises that connection to full access', c2.status === 0 && h2?.json?.happened === 'upgraded' && slugs(hf).join() === 'base-one,base-two' && (await views()).length === 2,
      { cli: c2.status, open: h2 && short(h2), happened: h2?.json?.happened, access: (await viewOf(hv?.id))?.access, connections: (await views()).map(v => [v.name, v.access, v.state]) })

    // ------------------------------------------------------------ the windows
    if (rig.run.ui) {
      const script = path.join(RIG_DIR, 'desktop', 'orgtree-invites.cjs')
      const shots = path.join(proof.dir, 'shots')
      const version = `${JSON.parse(fs.readFileSync(path.join(REPO, 'package.json'), 'utf8')).version}-rig`
      const quiet = used => (used.consoleErrors ?? []).filter(e => !/Electron Security Warning/.test(e))
      await near('DELETE', `/api/remotes/${id}`)
      for (const c of (await far.api('GET', '/api/remote-access/orgs/far-lab')).computers) await host('DELETE', `/api/remote-access/computers/${c.id}`)
      const forOrg = await far.api('POST', '/api/remote-access/invites', { access: 'org', orgs: ['far-lab'], addresses: [door], note: 'The lab we talked about' })
      const forAll = await far.api('POST', '/api/remote-access/invites', { access: 'full', addresses: [door], note: 'My other computer' })
      codes.push(CODE.exec(forOrg.content)?.[0], CODE.exec(forAll.content)?.[0])
      const file = made => ({ file_name: made.file_name, content: made.content })
      const other = await runDesktop(rig, script, { org: '', preset: '1100x800', timeout: 420000, out: shots, args: { part: 'other', version, org: file(forOrg), full: file(forAll) } })
      const o = other.value ?? {}
      proof.file('desktop-other.json', { value: o, session: other.session, errors: quiet(other) })
      proof.check('the window of the computer that opens the files ran to its end, without an error', other.ok === true && quiet(other).length === 0, other.ok ? quiet(other).slice(0, 5) : { error: other.error })
      proof.check('the file says what it gives before anything is connected, then connects', /Org access/i.test(o.org?.badge ?? '') && /Far Lab/.test(o.org?.text ?? '') && /The lab we talked about/.test(o.org?.text ?? '') && /Far Lab/.test(String(o.connected)), { org: o.org, connected: o.connected })
      proof.check('the list shows both kinds of access by badge', (o.badges ?? []).some(t => /PC-HOST.*Org access/i.test(t)) && (o.badges ?? []).some(t => /Build server.*Full access/i.test(t))
        && o.widths?.length === 2 && o.widths.every(w => w > 0 && w < 160), { badges: o.badges, widths: o.widths })
      proof.check('the second file upgrades that connection', /Full access/i.test(o.full?.badge ?? '') && (o.after ?? []).some(t => /PC-HOST.*Full access/i.test(t)) && o.after.length === 2, { full: o.full, after: o.after })
      const hosting = await runDesktop({ run: rig.run, dir: rig.dir, url: far.url, token: far.token, org: 'far-lab' }, script, { org: 'far-lab', preset: '1100x800', timeout: 420000, out: shots, args: { part: 'host', version, org: 'far-lab' } })
      const h = hosting.value ?? {}
      proof.file('desktop-host.json', { value: h, session: hosting.session, errors: quiet(hosting) })
      proof.check('the owner\'s window ran to its end, without an error', hosting.ok === true && quiet(hosting).length === 0, hosting.ok ? quiet(hosting).slice(0, 5) : { error: hosting.error })
      proof.check('the owner sees who has what, and full access waits for a confirmation', [h.settings, h.org].every(list => Array.isArray(list) && list.some(t => /Full access.*PC-SAM/i.test(t))) && h.makeFull?.waits === true, h)
    }

    // ------------------------------------------------------------ no secret is written down
    const secrets = [...codes, key.key].filter(Boolean)
    const files = dir => fs.readdirSync(dir, { withFileTypes: true }).flatMap(e => e.isDirectory() ? (/^(pg|postgres)/i.test(e.name) ? [] : files(path.join(dir, e.name))) : [path.join(dir, e.name)])
    const leaks = [rig.data, far.data, headless.data].flatMap(files).filter(f => { try { const t = fs.readFileSync(f, 'utf8'); return secrets.some(s => t.includes(s)) } catch { return false } })
    proof.check('no code and no key is in a log or any other file of the three engines', secrets.length === codes.length + 1 && leaks.length === 0, leaks.map(f => path.relative(rig.dir, f)))
  } catch (e) {
    proof.check(`the proof ran to its end (${String(e?.message ?? e).slice(0, 400)})`, false)
  } finally {
    for (const v of await views().catch(() => [])) await near('DELETE', `/api/remotes/${v.id}`).catch(() => {})
    for (const engine of [far, headless]) try { await engine.stop() } catch { /* the run's reap takes what is left */ }
    try { await llm?.close() } catch { /* closing */ }
  }
  return proof.summary()
}
