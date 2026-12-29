// Proof: a Muse whose model list cannot be read in time does not fail its agents' turns (`harnesses::Waiting`).
//   1. every read after an engine start is too late: two agents keep their mail and say why, with no error;
//      once Muse answers they start by themselves;
//   2. a list that fails for another reason is still reported as a failed start.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/muse-slow-start.mjs   (fake CLI, about 2 minutes)

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

export async function setup() { return { name: 'muse-slow-start', session0: '0' } }

const SEATS = ['muse-a', 'muse-b']

export default async function (rig) {
  const p = new Proof('muse-slow-start')
  rig.scenario({ default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] } })
  const file = path.join(rig.fakeDir, 'muse-catalog.json')
  const list = doc => fs.writeFileSync(file, JSON.stringify(doc))
  const checked = () => rig.waitFor(async () => !(await rig.api('GET', '/api/providers')).checking, { what: 'provider pass', timeout: 90000 })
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

  await checked()
  for (const name of SEATS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'wonder', title: 'Muse fixture' })
    await rig.userMail(name, 'First turn')
    await rig.waitTurns(name, 1, { timeout: SEED_SETTLE_TIMEOUT })
  }
  const before = Object.fromEntries(SEATS.map(n => [n, rig.turns(n).length]))
  try {
    // ---- 1. too late
    list({ delayMs: 40000, source: 'providerCatalog', models: [] })
    await rig.restart()
    for (const name of SEATS) await rig.userMail(name, 'WAITS-FOR-MUSE')
    const waited = await attempt(async () => (await Promise.all(SEATS.map(node))).every(n => n?.harness_wait) || SEATS.some(n => rig.agentRow(n).last_error), 120000)
    const seen = []
    for (const name of SEATS) seen.push({ name, pending: pending(name), wait: (await node(name))?.harness_wait ?? null,
      error: rig.agentRow(name).last_error, new: rig.turns(name).length - before[name] })
    p.check('1 the agents keep their mail and say why, with no error and no failed turn',
      waited && seen.every(s => s.pending >= 1 && s.wait?.harness === 'Muse' && !s.error && s.new === 0), seen)
    fs.rmSync(file)
    const ran = await attempt(() => SEATS.every(n => done(n) > before[n]), 90000)
    p.check('1 they start by themselves once Muse answers', ran && SEATS.every(n => !rig.turns(n).at(-1).error && !rig.agentRow(n).last_error && pending(n) === 0),
      SEATS.map(n => ({ n, last: rig.turns(n).at(-1), error: rig.agentRow(n).last_error })))
    p.check('1 the wait is gone from the tree', (await Promise.all(SEATS.map(node))).every(n => !n?.harness_wait))

    // ---- 2. another failure
    list({ fail: 'synthetic failure' })
    await rig.restart()
    await checked()
    await rig.userMail('muse-a', 'CANNOT-RUN')
    await attempt(() => /synthetic failure/.test(rig.agentRow('muse-a').last_error ?? ''), 60000)
    const error = rig.agentRow('muse-a').last_error
    p.check('2 another failure is still a failed start that says so', /could not be read.*synthetic failure/.test(error ?? ''), { error })
  } finally {
    fs.rmSync(file, { force: true })
  }
  p.keep(rig, { grep: /Muse/ })
  return p.summary()
}
