// Proof: an OpenCode that answers its start check too late is not "not installed" (`runtime/opencode_check.rs`).
//   1. it is slow once at an engine start: its agents keep their mail and say why, nothing fails, one check runs
//      at a time, and once it answers they start by themselves;
//   2. it is slow only for an agent's own launch: the same;
//   3. it is slow again at a later check, after it answered: agents go on;
//   4. it answers with an unusable version: "found but cannot be used", never "not installed".
// Run: node tools/rig/rig.mjs run tools/rig/proofs/opencode-slow-start.mjs   (fake CLI, about 3 minutes)

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'
import { setup as keysSetup } from './openrouter-keys.mjs'

export async function setup() { return { ...(await keysSetup()), name: 'opencode-slow-start', session0: '0' } }

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms))
const SEATS = ['slow-a', 'slow-b', 'slow-c']

export default async function (rig) {
  const p = new Proof('opencode-slow-start')
  const bin = name => path.join(rig.dir, 'bin', name)
  const slow = ms => fs.writeFileSync(bin('acp-start-delay-ms'), String(ms))
  const normal = () => fs.rmSync(bin('acp-start-delay-ms'), { force: true })
  const starts = () => {
    try { return fs.readFileSync(bin('acp-starts.jsonl'), 'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse) }
    catch (e) { if (e.code === 'ENOENT') return []; throw e }
  }
  const checks = from => starts().slice(from).filter(s => /opencode-discovery/.test(s.cwd))
  const opencode = async () => (await rig.api('GET', '/api/harnesses')).harnesses.find(h => h.id === 'opencode')
  const checked = () => rig.waitFor(async () => !(await rig.api('GET', '/api/providers')).checking, { what: 'provider pass', timeout: 60000 })
  const findNode = (v, name) => {
    if (!v || typeof v !== 'object') return null
    if ((v.id === name || v.name === name) && 'sign_in_wait' in v) return v
    for (const x of Object.values(v)) { const got = findNode(x, name); if (got) return got }
    return null
  }
  const node = async name => findNode(await rig.api('GET', `/api/orgs/${rig.org}`), name)
  const pending = name => rig.sql(`SELECT m.id FROM ot.mail m JOIN ot.agents a ON a.id = m.recipient_agent_id
    WHERE a.name = '${name}' AND m.state = 'pending'`).length
  const done = name => rig.turns(name).filter(t => t.ended_at).length
  const attempt = (fn, ms) => rig.waitFor(fn, { what: 'state', timeout: ms, every: 200 }).then(() => true, () => false)

  await rig.waitFor(async () => (await opencode())?.installed, { what: 'ACP entrypoint discovery', timeout: 60000 })
  await rig.api('PUT', '/api/openrouter/keys/openrouter-1', { harness: 'opencode' })
  for (const name of SEATS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'or-rig-fake-model', grant: 1, title: 'ACP fixture' })
    await rig.userMail(name, 'First turn')
    await rig.waitTurns(name, 1, { timeout: SEED_SETTLE_TIMEOUT })
  }

  try {
    // ---- 1. slow once at an engine start
    slow(40000)
    let from = starts().length
    await rig.restart()
    await checked()
    normal()   // the check that is asleep stays asleep; the next one answers at once
    const h = await opencode()
    p.check('1 a timeout is not "not installed"', h.installed === true && h.problem === 'slow', h)
    const before = Object.fromEntries(SEATS.map(n => [n, rig.turns(n).length]))
    slow(8000) // the next check takes a while, so the wait can be seen
    for (const name of SEATS) await rig.userMail(name, 'WAITS-FOR-OPENCODE')
    await sleep(3000)
    const seen = []
    for (const name of SEATS) {
      const n = await node(name)
      seen.push({ name, pending: pending(name), wait: n?.harness_wait?.why ?? null, error: rig.agentRow(name).last_error, new: rig.turns(name).length - before[name] })
    }
    p.check('1 the agents keep their mail and say why, with no error and no failed turn',
      seen.every(s => s.pending >= 1 && /did not answer in time/.test(s.wait ?? '') && !s.error && s.new === 0), seen)
    const click = await rig.api('POST', `/api/orgs/${rig.org}/nodes/${SEATS[0]}/process`, { action: 'start' }).catch(e => ({ error: e.message }))
    p.check('1 a start by hand answers why, and leaves no error on the agent', /did not answer in time/.test(click.error ?? '')
      && !(await node(SEATS[0])).last_error, { click, error: (await node(SEATS[0])).last_error })
    const ran = await attempt(() => SEATS.every(n => done(n) > before[n]), 60000)
    p.check('1 they start by themselves once OpenCode answers', ran && SEATS.every(n => !rig.turns(n).at(-1).error && pending(n) === 0),
      SEATS.map(n => ({ n, last: rig.turns(n).at(-1), error: rig.agentRow(n).last_error })))
    normal()
    const after = await opencode(), first = checks(from)
    p.check('1 OpenCode is ready again and nothing says otherwise', after.installed && !after.problem && !(await node(SEATS[0]))?.harness_wait, after)
    p.check('1 one check at a time', first.length === 2 && first[1].at - first[0].at >= 15000, first)

    // ---- 2. slow only for an agent's own launch
    await rig.restart()
    await rig.waitFor(async () => { const o = await opencode(); return o.installed && !o.problem && o.version }, { what: 'ready again', timeout: 60000 })
    const n2 = rig.turns('slow-a').length
    from = starts().length
    slow(45000)
    await rig.userMail('slow-a', 'SLOW-LAUNCH')
    const launched = await attempt(() => starts().length > from, 20000)
    normal()
    const ok = await attempt(() => done('slow-a') > n2, 70000)
    p.check('2 a launch that got no answer in time keeps its mail and starts again by itself',
      launched && ok && !rig.turns('slow-a').at(-1).error && !rig.agentRow('slow-a').last_error && pending('slow-a') === 0,
      { launched, turns: rig.turns('slow-a').slice(n2), error: rig.agentRow('slow-a').last_error, starts: starts().slice(from) })

    // ---- 3. slow at a later check, after it answered
    from = starts().length
    slow(40000)
    const refresh = rig.api('GET', '/api/providers?force=true').catch(e => ({ e: e.message }))
    const again = await attempt(() => checks(from).length > 0, 60000)
    normal()
    await refresh
    await sleep(17000)
    const kept = await opencode()
    const n3 = done('slow-b')
    await rig.userMail('slow-b', 'GOES-ON')
    const went = await attempt(() => done('slow-b') > n3, 20000)
    p.check('3 a later timeout takes nothing away from an OpenCode that answered before', again && kept.installed && !kept.problem && went, { again, kept, went })

    // ---- 4. found, but unusable
    fs.writeFileSync(bin('acp-version'), '1.9.0')
    await rig.restart()
    await checked()
    const broken = await opencode()
    p.check('4 an unusable OpenCode is "broken", with the reason', broken.installed === false && broken.problem === 'broken' && /2\.x/.test(broken.problem_text), broken)
    await rig.userMail('slow-c', 'CANNOT-RUN')
    await attempt(() => /cannot use it/.test(rig.agentRow('slow-c').last_error ?? ''), 20000)
    const error = rig.agentRow('slow-c').last_error
    p.check('4 its agent says so, not "not installed"', /cannot use it/.test(error ?? '') && !/not installed/.test(error ?? ''), { error })
    p.file('starts.json', starts())
  } finally {
    normal()
    fs.rmSync(bin('acp-version'), { force: true })
  }
  p.keep(rig, { grep: /OpenCode/ })
  return p.summary()
}
