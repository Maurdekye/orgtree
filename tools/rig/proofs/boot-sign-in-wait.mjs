// Google agents wait for the user's first Windows sign-in after a boot, then
// start by themselves (docket windows-saved-sign-ins-google-github-hubchat-are;
// `vault_gate.rs`, docs/rust-engine/boot-credential-warning.md).
// The engine stands for the boot engine (`ORGTREE_RIG_SESSION0=1`); the core
// monitor's debug-rig stand-in `<data>\core-rig-signed-out` is there when it
// starts, and its removal is the sign-in. No helper connects, so the hold ends
// by the 60 s rule on the real Windows reading (the operator is signed in).
//   1. signed in: an agent on the default account and one on an added account
//      each run a turn;
//   2. the engine starts again with nobody signed in: both get mail, neither
//      runs, their mail waits, the tree says why, no `agy` is started at all,
//      and an account check answers 409 and changes nothing;
//   3. the sign-in: both run their waiting mail with no further message;
//   4. a sign-out after that: both go on (the user, 2026-12-28).
// Fake CLI and synthetic folders only; Credential Manager is never asked.
import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

export async function setup() {
  return { name: 'boot-sign-in-wait', session0: '1' }
}

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms))

export default async function (rig) {
  const p = new Proof('boot-sign-in-wait')
  rig.scenario({ default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] } })
  await rig.waitFor(async () => !(await rig.api('GET', '/api/providers')).checking, { what: 'initial discovery', timeout: 30000 })
  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0,
    { what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT })
  fs.writeFileSync(path.join(rig.fakeDir, 'agy-auth.json'), JSON.stringify({ check: 'ok', identity: 'primary@example.invalid' }))
  fs.writeFileSync(path.join(rig.data, 'agy-auth-metadata.json'), JSON.stringify({ stamp: 10 }))
  const calls = () => {
    try { return fs.readFileSync(path.join(rig.fakeDir, 'agy-auth-calls.jsonl'), 'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse) }
    catch (e) { if (e.code === 'ENOENT') return []; throw e }
  }
  const findNode = (v, name) => {
    if (!v || typeof v !== 'object') return null
    if ((v.id === name || v.name === name) && 'sign_in_wait' in v) return v
    for (const x of Object.values(v)) { const got = findNode(x, name); if (got) return got }
    return null
  }
  const node = async name => findNode(await rig.api('GET', `/api/orgs/${rig.org}`), name)
  const pending = name => rig.sql(`SELECT m.id FROM ot.mail m JOIN ot.agents a ON a.id = m.recipient_agent_id
    WHERE a.name = '${name}' AND m.state = 'pending'`).length
  const attempt = (method, route, body) => rig.api(method, route, body).then(r => ({ ok: true, r }), e => ({ ok: false, status: e.status, e: e.message }))
  const signedOut = path.join(rig.data, 'core-rig-signed-out')
  const SEATS = ['wait-default', 'wait-added']

  // ---- 1. signed in
  const id = (await rig.api('POST', '/api/accounts', { provider: 'google', kind: 'managed' })).id
  const home = rig.one(`SELECT config_dir FROM ot.accounts WHERE id = '${id}'`).config_dir
  const tokenDir = path.join(home, '.gemini', 'antigravity-cli')
  fs.mkdirSync(tokenDir, { recursive: true })
  fs.writeFileSync(path.join(tokenDir, 'antigravity-oauth-token'), JSON.stringify({ rig_token: 'not-a-token', rig_identity: 'second@example.invalid' }))
  fs.writeFileSync(path.join(home, '.gemini', 'rig-agy-identity'), 'second@example.invalid')
  const first = await attempt('GET', `/api/accounts/${id}/identity`)
  p.check('1 the added account is signed in', first.ok && first.r.auth === 'authenticated', first)
  await rig.op({ op: 'hire', name: SEATS[0], parent: 'boss', tier: 'flash', title: 'Default Google account' })
  await rig.op({ op: 'hire', name: SEATS[1], parent: 'boss', tier: 'flash', title: 'Added Google account', account: id })
  for (const name of SEATS) {
    const n = rig.turns(name).length
    await rig.userMail(name, 'BEFORE-RESTART')
    await rig.waitTurns(name, n + 1, { timeout: SEED_SETTLE_TIMEOUT })
    p.check(`1 ${name} runs while the user is signed in`, !rig.turns(name).at(-1).error, rig.turns(name).at(-1))
  }

  try {
    // ---- 2. a boot with nobody signed in
    // the debug engine compares its data folder with this one before it honours the
    // stand-in; without it in the run's fake profile every reading stays unknown
    fs.mkdirSync(path.join(rig.data, 'rig-home', 'AppData', 'Roaming', 'Orgtree v2'), { recursive: true })
    fs.writeFileSync(signedOut, 'debug rig WTS input only')
    const mark = calls().length
    await rig.restart()
    const before = Object.fromEntries(SEATS.map(name => [name, rig.turns(name).length]))
    for (const name of SEATS) await rig.userMail(name, 'WAITS-FOR-THE-SIGN-IN')
    for (const name of SEATS) {
      const row = await rig.waitFor(async () => { const n = await node(name); return n?.sign_in_wait ? n : null },
        { what: `${name} to say it waits`, timeout: 30000 }).catch(e => ({ wait_error: e.message }))
      p.check(`2 ${name} says it waits for the Windows sign-in, and shows no error`,
        /sign in to Windows/.test(row.sign_in_wait ?? '') && !row.last_error, { wait: row.sign_in_wait, error: row.last_error, e: row.wait_error })
    }
    const checked = await attempt('GET', `/api/accounts/${id}/identity`)
    const auth = rig.one(`SELECT auth FROM ot.accounts WHERE id = '${id}'`).auth
    p.check('2 an account check answers 409 with the reason and leaves the account signed in',
      !checked.ok && checked.status === 409 && /sign in to Windows/.test(checked.e) && auth === 'authenticated', { checked, auth })
    await attempt('GET', `/api/accounts/${id}/usage?force=true`)
    await attempt('GET', '/api/antigravity/usage?force=true')
    // longer than the 60 s rule: the time alone must not open the hold
    await sleep(75000)
    p.check('2 after 75 s still no turn, and the mail waits',
      SEATS.every(name => rig.turns(name).length === before[name] && pending(name) >= 1),
      SEATS.map(name => ({ name, turns: rig.turns(name).length - before[name], pending: pending(name) })))
    p.check('2 no agy was started: not for a turn, a check, the models or the usage', calls().length === mark, calls().slice(mark))
    p.check('2 nothing was read as signed out', !fs.existsSync(path.join(rig.data, 'diagnostics', 'agy-auth-latch.json'))
      && !fs.existsSync(path.join(rig.data, 'diagnostics', `agy-auth-latch-${id}.json`)))

    // ---- 3. the sign-in, with no helper
    const at = Date.now()
    fs.rmSync(signedOut)
    for (const name of SEATS) {
      const t = await rig.waitTurns(name, before[name] + 1, { timeout: 120000 }).catch(e => ({ wait_error: e.message }))
      const turn = rig.turns(name)[before[name]]
      const after = turn ? Date.parse(turn.started_at) - at : null
      p.check(`3 ${name} starts by itself after the sign-in, about 60 s later without a helper`,
        !!turn?.ended_at && !turn.error && after >= 55000 && after < 90000, { turn, after, e: t?.wait_error })
      p.check(`3 ${name} ran its waiting mail and says nothing about waiting any more`,
        rig.fakeLog(name).some(l => l.kind === 'turn' && (l.prompt ?? '').includes('WAITS-FOR-THE-SIGN-IN'))
        && pending(name) === 0 && !(await node(name))?.sign_in_wait, { pending: pending(name) })
    }

    // ---- 4. signed out again
    fs.writeFileSync(signedOut, 'debug rig WTS input only')
    await rig.waitFor(() => /the user signed out of Windows: the engine no longer reads/.test(rig.engineLog()), { what: 'the sign-out to be seen', timeout: 20000 })
    for (const name of SEATS) {
      const n = rig.turns(name).length
      await rig.userMail(name, 'AFTER-SIGN-OUT')
      await rig.waitTurns(name, n + 1, { timeout: SEED_SETTLE_TIMEOUT }).catch(() => null)
      p.check(`4 ${name} goes on after a sign-out`, rig.turns(name).length === n + 1 && !rig.turns(name).at(-1).error, rig.turns(name).at(-1))
    }
  } finally {
    fs.rmSync(signedOut, { force: true })
    p.file('agy-calls.json', calls())
    p.keep(rig, { agents: SEATS, grep: /Windows sign-in|signed in to Windows|signed out of Windows|Antigravity|agy/ })
  }
  return p.summary()
}
