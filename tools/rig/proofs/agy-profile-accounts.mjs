// Registered Antigravity secondary accounts (docket antigravity-multi-account-
// support-via-isolated-p; AGY >= 1.5.30 file-based token isolation):
//   - Managed profile gets .gemini + isolated appdata roots; every AGY process
//     (login --status, /usage, ACP, stream-json) runs with
//     AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true and isolated home/appdata, and ACP
//     passes --app-data-dir antigravity-cli --gemini-dir <home>/.gemini.
//   - Same-account refusal (fail-closed 409 NotIsolated + per-account latch +
//     held agent with 0 runtime spawns).
//   - Isolated sign-in releases latch, wakes held agent automatically, reads
//     usage on its own folder, and runs turns on both ACP and stream-json.
//   - Import with copy: true adopts a synthetic token folder into Orgtree's
//     managed profiles folder; importing a same-account or ambient home folder
//     fails cleanly with zero orphan DB row or directory.
//   - Old CLI (< 1.5.30) refuses secondary Antigravity account creation and
//     profile identity checks while leaving the default lane unaffected.
// Fake CLI, scratch rig data and synthetic folders only.
import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

export default async function (rig) {
  const p = new Proof('agy-profile-accounts')
  rig.scenario({ default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] } })
  await rig.waitFor(async () => !(await rig.api('GET', '/api/providers')).checking,
    { what: 'initial discovery', timeout: 30000 })
  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0,
    { what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT })
  fs.writeFileSync(path.join(rig.fakeDir, 'agy-auth.json'), JSON.stringify({ check: 'ok', identity: 'primary@example.invalid' }))
  fs.writeFileSync(path.join(rig.data, 'agy-auth-metadata.json'), JSON.stringify({ stamp: 10 }))

  const calls = () => {
    try { return fs.readFileSync(path.join(rig.fakeDir, 'agy-auth-calls.jsonl'), 'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse) }
    catch (e) { if (e.code === 'ENOENT') return []; throw e }
  }
  const norm = s => String(s || '').replace(/\//g, '\\').toLowerCase()
  const attempt = (method, route, body) => rig.api(method, route, body).then(r => ({ ok: true, r }), e => ({ ok: false, status: e.status, body: e.body, e: e.message }))
  const writeProfileToken = (homeDir, content, identity = null) => {
    const tokenDir = path.join(homeDir, '.gemini', 'antigravity-cli')
    fs.mkdirSync(tokenDir, { recursive: true })
    const payload = identity !== null ? JSON.stringify({ rig_token: content, rig_identity: identity }) : content
    fs.writeFileSync(path.join(tokenDir, 'antigravity-oauth-token'), payload)
    const idFile = path.join(homeDir, '.gemini', 'rig-agy-identity')
    if (identity !== null) {
      fs.writeFileSync(idFile, identity)
    } else if (fs.existsSync(idFile)) {
      fs.unlinkSync(idFile)
    }
  }

  // 1. Default lane works as before.
  const before = await rig.api('GET', '/api/antigravity/usage?force=true')
  p.check('default Antigravity lane reads usage as before', before.available === true, before)

  // 2. Managed profile gets its own folder with .gemini and isolated appdata dirs.
  const added = await rig.api('POST', '/api/accounts', { provider: 'google', kind: 'managed' })
  const id = added.id
  const home = added.account?.credential?.path
  p.check('a managed Antigravity row gets its own folder with .gemini and appdata roots',
    !!id && !!home && fs.existsSync(path.join(home, '.gemini'))
    && fs.existsSync(path.join(home, 'appdata', 'roaming'))
    && fs.existsSync(path.join(home, 'appdata', 'local')),
    added)
  const ownCalls = () => calls().filter(c => norm(c.home) === norm(home))

  // 3. No token file: signed out, 0 CLI launches.
  let mark = calls().length
  let id1 = await attempt('GET', `/api/accounts/${id}/identity`)
  p.check('a profile without its own antigravity-oauth-token is signed out', id1.ok && id1.r.auth === 'unauthenticated', id1)
  p.check('a signed-out profile launches no CLI at all', calls().length === mark, calls().slice(mark))

  // 4. Token file appears at .gemini/antigravity-cli/antigravity-oauth-token, but names the default account -> 409 NotIsolated.
  writeProfileToken(home, 'rig-not-a-token-1')
  mark = calls().length
  id1 = await attempt('GET', `/api/accounts/${id}/identity`)
  p.check('a profile naming the default account is refused as not isolated (409)',
    !id1.ok && id1.status === 409 && /same Google account/.test(id1.e), id1)
  const seen = calls().slice(mark)
  p.check('profile check ran `login --status` with file storage & isolated appdata, then compared against default',
    seen.some(c => c.kind === 'login_status' && norm(c.home) === norm(home) && c.force_file === 'true'
      && norm(c.appdata) === norm(path.join(home, 'appdata', 'roaming'))
      && norm(c.localappdata) === norm(path.join(home, 'appdata', 'local')))
    && seen.some(c => (c.kind === 'check' || c.kind === 'login_status') && norm(c.home) !== norm(home)),
    seen)
  const latch = path.join(rig.data, 'diagnostics', `agy-auth-latch-${id}.json`)
  p.check('the refusal is latched for that account only', fs.existsSync(latch)
    && JSON.parse(fs.readFileSync(latch, 'utf8')).kind === 'not_isolated'
    && !fs.existsSync(path.join(rig.data, 'diagnostics', 'agy-auth-latch.json')),
    fs.existsSync(latch) && fs.readFileSync(latch, 'utf8'))

  // 4b. Hiring onto a refused/unauthenticated secondary account is blocked (ops.rs signed-in check).
  const blockedHire = await rig.op({ op: 'hire', name: 'agy-unauth', parent: 'boss', tier: 'flash', title: 'Blocked unauth hire', account: id })
    .then(r => ({ ok: true, r }), e => ({ ok: false, status: e.status, e: e.message }))
  p.check('hiring onto an unauthenticated/refused secondary account is refused (409)',
    !blockedHire.ok && blockedHire.status === 409 && /not signed in/i.test(blockedHire.e), blockedHire)

  // 5. Profile gets its own distinct identity: refresh releases latch, allows hire, and runs ACP isolated!
  writeProfileToken(home, 'rig-not-a-token-2', 'second@example.invalid')
  mark = calls().length
  id1 = await attempt('GET', `/api/accounts/${id}/identity`)
  p.check('an isolated profile signs in as its own account', id1.ok && id1.r.auth === 'authenticated' && id1.r.email === 'second@example.invalid', id1)
  p.check('a passing check releases its latch', !fs.existsSync(latch))
  await rig.op({ op: 'hire', name: 'agy-second', parent: 'boss', tier: 'flash', title: 'Second Antigravity account', account: id })
  const turns0 = rig.turns('agy-second').length
  mark = calls().length
  await rig.userMail('agy-second', 'PROFILE-ACP')
  await rig.waitTurns('agy-second', turns0 + 1, { timeout: SEED_SETTLE_TIMEOUT })
  const acpTurn = rig.turns('agy-second').at(-1)
  const acpRuntime = calls().slice(mark).find(c => c.kind === 'runtime' && norm(c.home) === norm(home))
  p.check('ACP seat on isolated secondary profile runs with file storage and --gemini-dir/--app-data-dir',
    !acpTurn?.error && !!acpRuntime && acpRuntime.force_file === 'true'
    && acpRuntime.app_data_dir === 'antigravity-cli'
    && norm(acpRuntime.gemini_dir) === norm(path.join(home, '.gemini'))
    && norm(acpRuntime.appdata) === norm(path.join(home, 'appdata', 'roaming')),
    { acpTurn, acpRuntime })

  // 6. If the bound profile's token later collides with the default account, the bound agent holds mail with 0 runtime launches.
  writeProfileToken(home, 'rig-not-a-token-colliding-with-default')
  id1 = await attempt('GET', `/api/accounts/${id}/identity`)
  p.check('colliding token on bound profile re-latches 409 NotIsolated',
    !id1.ok && id1.status === 409 && /same Google account/.test(id1.e) && fs.existsSync(latch), id1)
  const turns1 = rig.turns('agy-second').length
  mark = calls().length
  await rig.userMail('agy-second', 'PROFILE-NOT-ISOLATED')
  const chat = () => rig.api('GET', `/api/orgs/${rig.org}/nodes/agy-second/chat?last=1`)
  const held = await rig.waitFor(async () => { const c = await chat(); return /same Google account/.test(c?.last_error ?? '') && c },
    { what: 'the not-isolated hold', timeout: SEED_SETTLE_TIMEOUT }).catch(async e => ({ error: e.message, last_error: (await chat())?.last_error }))
  p.check('a not-isolated account holds its bound agent with the plain reason', /same Google account/.test(held?.last_error ?? ''), held)
  p.check('no turn ran and no runtime CLI started on any home while held', rig.turns('agy-second').length === turns1
    && !calls().slice(mark).some(c => c.kind === 'runtime'), calls().slice(mark))

  // 7. Restoring distinct isolated token + identity refresh clears latch AND automatically wakes the held agent!
  writeProfileToken(home, 'rig-not-a-token-3-restored-distinct', 'second@example.invalid')
  mark = calls().length
  id1 = await attempt('GET', `/api/accounts/${id}/identity`)
  p.check('restoring isolated token authenticates and clears latch',
    id1.ok && id1.r.auth === 'authenticated' && id1.r.email === 'second@example.invalid' && !fs.existsSync(latch), id1)
  await rig.waitTurns('agy-second', turns1 + 1, { timeout: SEED_SETTLE_TIMEOUT })
  const wakeTurn = rig.turns('agy-second').at(-1)
  const wakeRuntime = calls().slice(mark).find(c => c.kind === 'runtime' && norm(c.home) === norm(home))
  p.check('identity refresh automatically wakes held agent on isolated ACP profile',
    !wakeTurn?.error && !!wakeRuntime && wakeRuntime.force_file === 'true'
    && wakeRuntime.app_data_dir === 'antigravity-cli'
    && norm(wakeRuntime.gemini_dir) === norm(path.join(home, '.gemini')),
    { wakeTurn, wakeRuntime })

  // 8. Usage read on the secondary account runs isolated with file storage.
  mark = calls().length
  const u = await attempt('GET', `/api/accounts/${id}/usage?force=true`)
  p.check('its usage is read on its own folder with file storage and isolated appdata',
    u.ok && u.r.available === true && u.r.account === id
    && calls().slice(mark).some(c => c.kind === 'usage' && norm(c.home) === norm(home) && c.force_file === 'true'
      && norm(c.appdata) === norm(path.join(home, 'appdata', 'roaming'))),
    { u, calls: calls().slice(mark) })

  // 9. Stream-json fallback seat on the same secondary account also gets file storage & isolated home/appdata.
  await rig.op({ op: 'hire', name: 'agy-second-sj', parent: 'boss', tier: 'flash', title: 'Second Antigravity stream-json', account: id })
  await rig.op({ op: 'antigravity_transport', node: 'agy-second-sj', transport: 'stream-json' })
  mark = calls().length
  await rig.userMail('agy-second-sj', 'PROFILE-STREAM-JSON')
  await rig.waitTurns('agy-second-sj', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const sjTurn = rig.turns('agy-second-sj').at(-1)
  const sjRuntime = calls().slice(mark).find(c => c.kind === 'runtime' && norm(c.home) === norm(home))
  p.check('stream-json seat on secondary account runs with file storage and isolated home/appdata',
    !sjTurn?.error && !!sjRuntime && sjRuntime.force_file === 'true'
    && norm(sjRuntime.appdata) === norm(path.join(home, 'appdata', 'roaming')),
    { sjTurn, sjRuntime })

  // 9. Adopt an existing synthetic isolated folder via import with copy: true (leaving source intact).
  const syntheticSrc = path.join(rig.dir, 'synthetic-probe-adopt')
  writeProfileToken(syntheticSrc, 'rig-adopted-token', 'third@example.invalid')
  const adopted = await attempt('POST', '/api/accounts', { provider: 'google', kind: 'imported', path: syntheticSrc, copy: true })
  const adoptedPath = adopted.ok ? adopted.r.account?.credential?.path : null
  p.check('importing a synthetic isolated profile with copy: true copies the token into a managed profile and authenticates',
    adopted.ok && adopted.r.account?.standing?.auth === 'authenticated'
    && adopted.r.account?.identity?.email === 'third@example.invalid'
    && !!adoptedPath && norm(adoptedPath) !== norm(syntheticSrc)
    && fs.existsSync(path.join(adoptedPath, '.gemini', 'antigravity-cli', 'antigravity-oauth-token'))
    && fs.existsSync(path.join(syntheticSrc, '.gemini', 'antigravity-cli', 'antigravity-oauth-token')),
    adopted)

  // 10. Importing a synthetic folder whose identity matches the default account fails 409 with zero orphan row or folder.
  const sameSrc = path.join(rig.dir, 'synthetic-probe-same')
  writeProfileToken(sameSrc, 'rig-same-token', 'primary@example.invalid')
  const profilesDir = path.join(rig.data, 'profiles')
  const beforeProfiles = fs.existsSync(profilesDir) ? fs.readdirSync(profilesDir) : []
  const beforeCount = (await rig.api('GET', '/api/accounts')).accounts.length
  const badImport = await attempt('POST', '/api/accounts', { provider: 'google', kind: 'imported', path: sameSrc, copy: true })
  const afterProfiles = fs.existsSync(profilesDir) ? fs.readdirSync(profilesDir) : []
  const afterCount = (await rig.api('GET', '/api/accounts')).accounts.length
  p.check('importing a folder naming the default account returns 409 and leaves no orphan account or profile dir',
    !badImport.ok && badImport.status === 409 && /same Google account/.test(badImport.e)
    && afterCount === beforeCount && afterProfiles.length === beforeProfiles.length,
    { badImport, beforeCount, afterCount, beforeProfiles, afterProfiles })

  // 11. Old CLI (< 1.5.30) refuses new secondary Antigravity accounts and profile checks while default lane keeps working.
  fs.writeFileSync(path.join(rig.fakeDir, 'agy-auth.json'), JSON.stringify({ check: 'ok', identity: 'primary@example.invalid', version: '1.5.29' }))
  const fakeAgyExe = path.join(rig.dir, 'bin', process.platform === 'win32' ? 'agy.exe' : 'agy')
  const now = new Date(Date.now() + 2000)
  fs.utimesSync(fakeAgyExe, now, now)
  const oldAdd = await attempt('POST', '/api/accounts', { provider: 'google', kind: 'managed' })
  const oldId = await attempt('GET', `/api/accounts/${id}/identity`)
  p.check('CLI < 1.5.30 refuses new secondary Antigravity account creation and profile identity checks',
    !oldAdd.ok && oldAdd.status === 409 && /1\.5\.30/.test(oldAdd.e)
    && !oldId.ok && oldId.status === 409 && /1\.5\.30/.test(oldId.e),
    { oldAdd, oldId })
  fs.writeFileSync(path.join(rig.fakeDir, 'agy-auth.json'), JSON.stringify({ check: 'ok', identity: 'primary@example.invalid' }))
  const now2 = new Date(Date.now() + 4000)
  fs.utimesSync(fakeAgyExe, now2, now2)

  // 12. Default Antigravity lane remains completely unaffected and never runs on any profile folder.
  mark = calls().length
  const after = await rig.api('GET', '/api/antigravity/usage?force=true')
  p.check('the default Antigravity lane is unaffected', after.available === true && after.account === 'google/primary', after)
  p.check('the default lane never runs on any profile folder', calls().slice(mark).length > 0
    && calls().slice(mark).every(c => norm(c.home) !== norm(home) && norm(c.home) !== norm(adoptedPath)),
    calls().slice(mark))

  p.note('profile-folder calls in this proof', ownCalls().map(c => c.kind))
  p.file('guard-calls.json', calls())
  p.keep(rig, { agents: ['agy-second', 'agy-second-sj'], grep: /agy|Agy|Antigravity/ })
  return p.summary()
}
