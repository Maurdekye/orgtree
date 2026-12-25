// tools/rig/realhubs.mjs: real Mail hubs and real Hubchat devices for a proof,
// started by the proof itself, so it can stop one and start it again. All on
// loopback with throwaway data. The run's engine reaches such a hub only when
// `setup` returns its address in `reachHubs` (src/rig.rs `reaches`).
//
// Every child is held by its handle and stopped by it, never by name.

import { spawn, spawnSync } from 'node:child_process'
import crypto from 'node:crypto'
import fs from 'node:fs'
import net from 'node:net'
import path from 'node:path'
import readline from 'node:readline'

import { cleanEnv, freePort, rigHome } from './lib.mjs'

const sleep = ms => new Promise(r => setTimeout(r, ms))
export const sha256 = s => crypto.createHash('sha256').update(s).digest('hex')

/** One PostgreSQL server for the hubs, from a template in the Mail hub's
 * HUB_TEST_PG form (bin/, template/data, template/password.txt). */
export class HubWorld {
  constructor(template, name) {
    this.template = path.resolve(template)
    this.dir = path.join(rigHome(), 'tmp', `${name}-${Date.now()}`)
    this.hubs = []
    this.devices = []
    this.ways = []
    process.once('exit', () => this.stop())
  }

  bin(name) { return path.join(this.template, 'bin', `${name}.exe`) }

  async start() {
    const data = path.join(this.dir, 'pg')
    fs.mkdirSync(this.dir, { recursive: true })
    fs.cpSync(path.join(this.template, 'template', 'data'), data, { recursive: true })
    this.password = fs.readFileSync(path.join(this.template, 'template', 'password.txt'), 'utf8').trim()
    this.port = await freePort()
    const log = fs.openSync(path.join(this.dir, 'postgres.log'), 'a')
    this.pg = spawn(this.bin('postgres'), ['-D', data, '-p', String(this.port), '-c', 'listen_addresses=127.0.0.1', '-c', 'unix_socket_directories=',
      '-c', 'fsync=off', '-c', 'synchronous_commit=off', '-c', 'full_page_writes=off'], { stdio: ['ignore', log, log], windowsHide: true, env: cleanEnv() })
    // a start that fails must still let this process end; the exit hook stops the child
    this.pg.unref()
    fs.closeSync(log)
    for (let i = 0; ; i++) {
      if (spawnSync(this.bin('pg_isready'), ['-h', '127.0.0.1', '-p', String(this.port), '-U', 'hubtest', '-t', '5'], { windowsHide: true }).status === 0) break
      if (i > 120) throw new Error(`the hubs' PostgreSQL never answered; see ${this.dir}`)
      await sleep(500)
    }
    return this
  }

  /** `multihub: false`: a hub that takes a message only on its own. From 2.13.0 on every hub
   * delivers through several, so that one needs a Mail hub 2.12 (the proofs' --old-hub). */
  async hub(exe, name, { multihub, env = {} }) {
    const db = `hub_${name}`
    const made = spawnSync(this.bin('psql'), ['-h', '127.0.0.1', '-p', String(this.port), '-U', 'hubtest', '-d', 'postgres', '-v', 'ON_ERROR_STOP=1', '-c', `CREATE DATABASE ${db}`],
      { encoding: 'utf8', windowsHide: true, env: { ...cleanEnv(), PGPASSWORD: this.password } })
    if (made.status !== 0) throw new Error(`CREATE DATABASE ${db}: ${made.stderr}`)
    const hub = new RealHub({ exe, name, multihub, env, port: await freePort(), dir: path.join(this.dir, name),
      db: `postgres://hubtest:${this.password}@127.0.0.1:${this.port}/${db}` })
    this.hubs.push(hub)
    await hub.start()
    if (!multihub && hub.health.features?.includes('message_copies_v1')) {
      throw new Error(`hub ${name} (Mail hub ${hub.health.version}) delivers through several hubs although this proof needs one that doesn't: give a Mail hub 2.12 as --old-hub`)
    }
    return hub
  }

  /** One statement in the hub's own database. */
  sql(hub, text) {
    const r = spawnSync(this.bin('psql'), ['-qAt', '-v', 'ON_ERROR_STOP=1', '-d', hub.db, '-c', text], { encoding: 'utf8', windowsHide: true, env: cleanEnv() })
    if (r.status !== 0) throw new Error(`hub ${hub.name}: ${r.stderr}`)
    return r.stdout.trim()
  }

  /** Keep `hub` from taking new mail (its other answers go on) until the returned
   * function is called: a send stays on its way, so the hub can be stopped under it. */
  async holdMail(hub) {
    const c = spawn(this.bin('psql'), ['-qAt', '-v', 'ON_ERROR_STOP=1', '-d', hub.db], { stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true, env: cleanEnv() })
    const held = new Promise((yes, no) => { c.stdout.on('data', d => String(d).includes('held') && yes()); c.once('exit', () => no(new Error('psql ended before it held the table'))) })
    c.stdin.write("BEGIN; LOCK TABLE mailhub.messages IN EXCLUSIVE MODE; SELECT 'held';\n")
    await held
    return () => { c.stdin.end('ROLLBACK;\n') }
  }

  /** One app's own way to `hub`, which can go quiet just as that app hands over a message. */
  async way(hub) {
    const w = await new Way(hub).listen()
    this.ways.push(w)
    return w
  }

  device(exe, person, name) {
    const d = new Device(exe, person, name, path.join(this.dir, `device-${person.id}-${name}`))
    this.devices.push(d)
    return d
  }

  stop() {
    for (const c of [...this.devices, ...this.ways, ...this.hubs]) c.stop()
    if (!this.pg) return
    spawnSync(this.bin('pg_ctl'), ['stop', '-m', 'immediate', '-D', path.join(this.dir, 'pg')], { windowsHide: true, timeout: 30000 })
    this.pg.kill()
    this.pg = null
    try { fs.rmSync(path.join(this.dir, 'pg'), { recursive: true, force: true, maxRetries: 10, retryDelay: 300 }) } catch { /* a file is still held; the next look at tmp\ finds it */ }
  }
}

class RealHub {
  constructor(o) { Object.assign(this, o); this.url = `http://127.0.0.1:${this.port}` }

  async start() {
    fs.mkdirSync(path.join(this.dir, 'data'), { recursive: true })
    const log = fs.openSync(path.join(this.dir, 'hub.log'), 'a')
    const env = cleanEnv()
    for (const k of Object.keys(env)) if (/^HUB_/i.test(k)) delete env[k]
    Object.assign(env, { HUB_DATABASE_URL: this.db, HUB_DATA: path.join(this.dir, 'data'), HUB_BIND: '127.0.0.1', HUB_PORT: String(this.port), HUB_NAME: `Hub ${this.name.toUpperCase()}` })
    // for 2.12, where a hub from 2.12.0-alpha.4 on is on without it; 2.13.0 ignores it
    env.HUB_MULTIHUB = this.multihub ? '1' : '0'
    Object.assign(env, this.env)
    this.child = spawn(this.exe, ['serve'], { stdio: ['ignore', log, log], windowsHide: true, env })
    // a start that fails must still let this process end; the exit hook stops the child
    this.child.unref()
    fs.closeSync(log)
    for (let i = 0; i < 240; i++) {
      try { this.health = await (await fetch(`${this.url}/healthz`, { signal: AbortSignal.timeout(2000) })).json(); return this } catch { /* not up yet */ }
      if (this.child.exitCode !== null) break
      await sleep(250)
    }
    throw new Error(`hub ${this.name} never answered:\n${fs.readFileSync(path.join(this.dir, 'hub.log'), 'utf8').slice(-2000)}`)
  }

  stop() { this.child?.kill(); this.child = null }

  async call(method, route, who, body) {
    const res = await fetch(this.url + route, { method, signal: AbortSignal.timeout(30000),
      headers: { 'X-Org-Auth': `${who.address}:${who.secret}`, ...(body === undefined ? {} : { 'Content-Type': 'application/json' }) },
      body: body === undefined ? undefined : JSON.stringify(body) })
    return { status: res.status, json: await res.json().catch(() => null) }
  }

  async ok(method, route, who, body) {
    const r = await this.call(method, route, who, body)
    if (r.status !== 200) throw new Error(`hub ${this.name} ${route}: HTTP ${r.status} ${JSON.stringify(r.json)}`)
    return r.json
  }
}

/** A TCP relay. `quiet(how)` waits for the next message the app sends this way, and then
 *   never  nothing moves any more, the message included: the hub doesn't get it
 *   lost   the message reaches the hub, and nothing comes back
 *   down   the hub is stopped and the connections break
 * Connections stay open and new ones are taken without an answer, as with a hub that
 * hangs. `go()` ends it: the app has to connect again. */
class Way {
  constructor(hub) { Object.assign(this, { hub, how: null, since: null, pairs: new Set(), traps: [], asked: 0 }) }

  listen() {
    this.server = net.createServer(c => this.take(c))
    this.server.unref()
    return new Promise((yes, no) => {
      this.server.once('error', no)
      this.server.listen(0, '127.0.0.1', () => { this.url = `http://127.0.0.1:${this.server.address().port}`; yes(this) })
    })
  }

  take(c) {
    const pair = { c, h: null, sending: false }
    this.pairs.add(pair)
    const end = () => { c.destroy(); pair.h?.destroy(); this.pairs.delete(pair) }
    c.on('error', end); c.on('close', end)
    if (this.since) { c.resume(); return }
    const h = pair.h = net.connect(this.hub.port, '127.0.0.1')
    h.on('error', end); h.on('close', () => { if (!this.since || this.how === 'down') end() })
    c.on('data', d => {
      this.asked++
      const text = this.traps.length ? d.toString('latin1') : ''
      for (const t of [...this.traps]) if (t.sees(text, pair)) { t.held.push([pair, d]); return }
      if (this.how && !this.since && /POST \/api\/(threads\/)?send /.test(d.toString('latin1'))) {
        this.since = Date.now()
        pair.sending = true
        if (this.how === 'down') { this.hub.stop(); this.drop(); return }
      }
      if (!this.since || (this.how === 'lost' && pair.sending)) h.write(d)
    })
    h.on('data', d => { if (!this.since) c.write(d) })
  }

  drop() { for (const p of [...this.pairs]) { p.c.destroy(); p.h?.destroy() } this.pairs.clear() }

  quiet(how) { this.how = how; this.since = null }

  /** Hold what the app sends when `sees(text, pair)` says so: `held` fills. `cut()` breaks
   * those connections and ends the trap. */
  trap(sees) {
    const t = { sees, held: [] }
    t.cut = () => { this.traps = this.traps.filter(x => x !== t); for (const [p] of t.held) { p.c.destroy(); p.h?.destroy() } }
    this.traps.push(t)
    return t
  }

  /** From now on nothing is answered, whatever is asked: connections stay open and new ones are taken. */
  hang() { this.how = 'never'; this.since = Date.now() }

  go() { this.how = null; this.since = null; this.drop() }

  stop() { this.server?.close(); this.drop() }
}

export function person(id) {
  const secret = crypto.randomBytes(16).toString('hex')
  return { id, secret, address: `${id}.${sha256(secret).slice(0, 6)}` }
}

/** Hubchat's real core on its own store (`cargo build -p hubchat-core --example e2e_device`). */
class Device {
  constructor(exe, who, name, dir) {
    Object.assign(this, { who, name, dir, events: [], waiting: new Map(), n: 0 })
    fs.mkdirSync(dir, { recursive: true })
    const err = fs.openSync(path.join(dir, 'device.err'), 'a')
    this.child = spawn(exe, ['--dir', dir, '--id', who.id, '--secret', who.secret, '--device', name], { stdio: ['pipe', 'pipe', err], windowsHide: true, env: cleanEnv() })
    fs.closeSync(err)
    readline.createInterface({ input: this.child.stdout }).on('line', line => {
      const v = JSON.parse(line)
      if (v.event) { this.events.push(v.event); return }
      const w = this.waiting.get(v.n)
      this.waiting.delete(v.n)
      if ('error' in v) w?.no(new Error(`${name}: ${v.error}`)); else w?.yes(v.ok)
    })
    this.child.on('exit', code => { for (const w of this.waiting.values()) w.no(new Error(`${name} ended (${code}); see ${dir}`)); this.waiting.clear() })
  }

  ask(cmd, args = {}) {
    if (this.child.exitCode !== null) return Promise.reject(new Error(`${this.name} is not running; see ${this.dir}`))
    const n = ++this.n
    return new Promise((yes, no) => {
      this.waiting.set(n, { yes, no })
      this.child.stdin.write(JSON.stringify({ n, cmd, ...args }) + '\n')
    })
  }

  async connected() { return (await this.ask('hubs')).filter(h => h.state === 'connected').map(h => h.url.replace(/\/$/, '')) }

  /** What the chat shows with this text, and how often it was announced. */
  async shown(peer, body) {
    const { messages, unread } = await this.ask('chat', { peer })
    const ids = messages.filter(m => m.body === body).map(m => m.id)
    const alerts = this.events.filter(e => e.type === 'incoming' && ids.includes(e.id) && !e.quiet).length
    return { times: ids.length, alerts, unread, id: ids[0] ?? null, hubs: messages.find(m => m.body === body)?.hubs ?? [] }
  }

  stop() { this.child.kill() }
}
