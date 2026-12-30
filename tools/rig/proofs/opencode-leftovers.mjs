// Proof: no start of OpenCode leaves its launch folder behind (`runtime/opencode_launches.rs`).
//   1. OpenCode's second process still has a file in the folder open when the first has ended: the
//      folder of a check and of an agent goes all the same;
//   2. the checks share one lasting folder for the library OpenCode unpacks, an agent does not get it;
//   3. folders an ended engine left are removed, one in use stays whole until it is free, and
//      nothing else in that place is touched.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/opencode-leftovers.mjs   (fake CLI, Windows, about 2 minutes)
// With --real-opencode <exe> the real OpenCode is checked instead: part 1 without the agent, 2 and 3.

import { spawn } from 'node:child_process'
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'
import { setup as keysSetup } from './openrouter-keys.mjs'

export async function setup() { return { ...(await keysSetup()), name: 'opencode-leftovers', session0: '0' } }

const LAUNCH = /^launch-[0-9a-f-]{36}$/
const list = dir => { try { return fs.readdirSync(dir) } catch (e) { if (e.code === 'ENOENT') return []; throw e } }
const walk = dir => list(dir).flatMap(n => {
  const p = path.join(dir, n)
  return fs.statSync(p).isDirectory() ? [n, ...walk(p).map(x => `${n}/${x}`)] : [n]
})

export default async function (rig, { flags = {} } = {}) {
  const p = new Proof('opencode-leftovers')
  const real = !!(flags['real-opencode'] ?? process.argv.includes('--real-opencode'))
  const profiles = path.join(rig.data, 'profiles')
  const discovery = path.join(profiles, 'opencode-discovery')
  const bin = name => path.join(rig.dir, 'bin', name)
  const launches = dir => list(dir).filter(n => LAUNCH.test(n))
  const agentLaunches = () => list(path.join(profiles, 'opencode')).flatMap(org => list(path.join(profiles, 'opencode', org)).flatMap(agent =>
    list(path.join(profiles, 'opencode', org, agent)).flatMap(gen => launches(path.join(profiles, 'opencode', org, agent, gen)))))
  const starts = () => fs.readFileSync(bin('acp-starts.jsonl'), 'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse)
  const checked = async () => {
    await rig.waitFor(async () => (await rig.api('GET', '/api/harnesses')).harnesses.find(h => h.id === 'opencode')?.installed, { what: 'OpenCode check', timeout: 60000 })
    await rig.waitFor(async () => !(await rig.api('GET', '/api/providers')).checking, { what: 'provider pass', timeout: 60000 })
  }
  const attempt = (fn, ms) => rig.waitFor(fn, { what: 'state', timeout: ms, every: 100 }).then(() => true, () => false)
  await checked()

  // ---- 1. a folder whose file is still in use when OpenCode has ended
  if (!real) fs.writeFileSync(bin('acp-second-process'), '')
  const before = launches(discovery)
  for (let i = 0; i < 3; i++) { await rig.restart(); await checked() }
  await new Promise(r => setTimeout(r, 2000))   // well below the first clean-up after a start (5 s)
  const checks = launches(discovery).filter(n => !before.includes(n))
  p.check('1 the last check leaves no folder', checks.length === 0, { left: checks.length, holds: checks.slice(0, 1).map(n => walk(path.join(discovery, n))) })

  if (!real) {
    await rig.api('PUT', '/api/openrouter/keys/openrouter-1', { harness: 'opencode' })
    await rig.op({ op: 'hire', name: 'left-a', parent: 'boss', tier: 'or-rig-fake-model', grant: 1, title: 'ACP fixture' })
    await rig.userMail('left-a', 'First turn')
    await rig.waitTurns('left-a', 1, { timeout: SEED_SETTLE_TIMEOUT })
    const running = agentLaunches()
    const stop = await rig.api('POST', `/api/orgs/${rig.org}/nodes/left-a/process`, { action: 'stop' })
    const gone = await attempt(() => agentLaunches().length === 0, 3000)
    p.check('1 a stopped agent leaves no folder, and had one while it ran', running.length === 1 && gone, { running, stop, left: agentLaunches() })

    // ---- 2. one lasting folder for the library
    const own = starts().filter(s => /opencode-discovery/.test(s.cwd)), agent = starts().filter(s => !/opencode-discovery/.test(s.cwd))
    p.check('2 every check gets the same lasting folder, an agent none', own.length >= 4 && agent.length === 1
      && own.every(s => s.unpacked === path.join(discovery, 'unpacked')) && !agent[0].unpacked, { own: own.at(-1), agent })
  } else {
    const kept = list(path.join(discovery, 'unpacked'))
    p.check('2 the checks share one unpacked library', kept.length === 1, { kept, made: kept.map(n => fs.statSync(path.join(discovery, 'unpacked', n)).birthtime) })
  }

  // ---- 3. what an ended engine left
  const make = dir => {
    const at = path.join(dir, `launch-${crypto.randomUUID()}`)
    fs.mkdirSync(path.join(at, 'tmp', 'opencode'), { recursive: true })
    fs.writeFileSync(path.join(at, 'tmp', '.bun-1.dll'), 'x')
    fs.writeFileSync(path.join(at, 'models.json'), '{}')
    return at
  }
  const agentDir = path.join(profiles, 'opencode', '9', '99', '1')
  const old = [...Array(40)].map(() => make(discovery)).concat(make(agentDir))
  const others = [path.join(discovery, 'launch-notes'), path.join(agentDir, 'data')]
  for (const dir of others) { fs.mkdirSync(dir, { recursive: true }); fs.writeFileSync(path.join(dir, 'keep'), 'x') }
  const used = make(discovery), program = path.join(used, 'tmp', 'in-use.exe')
  fs.copyFileSync(process.execPath, program)
  const child = spawn(program, ['-e', 'setTimeout(() => {}, 120000)'], { windowsHide: true, stdio: 'ignore' })
  const ended = new Promise(r => child.once('exit', r))
  try {
    const whole = walk(used)
    p.check('3 all old folders go', await attempt(() => !old.some(d => fs.existsSync(d)), 40000),
      { left: old.filter(d => fs.existsSync(d)).length })
    await new Promise(r => setTimeout(r, 11000))   // one more round
    p.check('3 one in use stays whole', child.exitCode === null && JSON.stringify(walk(used)) === JSON.stringify(whole), { whole, now: walk(used) })
    p.check('3 nothing else is touched', others.every(d => fs.existsSync(path.join(d, 'keep'))))
  } finally { child.kill(); await ended }
  p.check('3 it goes when it is free', await attempt(() => !fs.existsSync(used), 30000))
  p.check('3 no launch folder is left', launches(discovery).length === 0, launches(discovery))
  return p.summary()
}
