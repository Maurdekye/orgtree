// Proof: updating to the Orgtree whose mail hub delivers through several hubs,
// and going back to the one before it (4.15.0 and 4.14.4). One data folder:
//   before   the older engine and its hub: two orgs register, mail flows
//   blocked  the newer Orgtree cannot save the hub's database (its
//            mailhub-backups folder cannot be made): the newer hub is not
//            started, the database is untouched and the error says why
//   update   it can: a copy is saved, the hub upgrades, and it delivers through several hubs although
//            the saved settings and the engine's environment say off; also after a save and a restart; mail flows
//   back     the older engine starts on the upgraded data; its hub refuses the
//            newer database; restore-mail-hub.ps1 puts the copy back; after a
//            restart the older hub runs and mail flows both ways
//   again    the newer Orgtree once more: a second copy, the hub's signing key is
//            the one it had before going back, and mail flows. A copy that was still owed
//            to a second hub, off all along, goes there once, when that hub is on
//   no key   going back when the key cannot be kept: the mail is put back all the
//            same and the script says so; the hub then makes a new key
// Run: node tools/rig/rig.mjs run tools/rig/proofs/multihub-go-back.mjs --engine <older debug orgtree-engine.exe>
//   --from <older orgtree-mailhub.exe> --to <newer orgtree-mailhub.exe> [--to-engine <newer debug engine>]

import { spawnSync } from 'node:child_process'
import crypto from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'

import { cleanEnv, engineExe, hubExe } from '../lib.mjs'
import { Proof } from '../proof.mjs'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'

const COPIES = 'message_copies_v1'
let port

export async function setup(flags) {
  for (const k of ['engine', 'from', 'to']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  // 4.18.0: delivery through several hubs has no setting; one left in the environment changes nothing
  process.env.HUB_MULTIHUB = '0'
  // the second hub is off until the end, so only its port is chosen here
  port = await new Promise(ok => { const t = http.createServer().listen(0, '127.0.0.1', () => { const n = t.address().port; t.close(() => ok(n)) }) })
  return { engine: path.resolve(flags.engine), hub: path.resolve(flags.from), reachHubs: [`http://127.0.0.1:${port}`] }
}

export default async function (rig, { flags }) {
  const p = new Proof('multihub-go-back')
  const OLD = { engine: engineExe(path.resolve(flags.engine)), hub: hubExe(path.resolve(flags.from)) }
  const NEW = { engine: engineExe(typeof flags['to-engine'] === 'string' ? path.resolve(flags['to-engine']) : undefined), hub: hubExe(path.resolve(flags.to)) }
  const says = exe => spawnSync(exe, ['--version'], { encoding: 'utf8', windowsHide: true, timeout: 20000 }).stdout.trim()
  p.note(`from ${says(OLD.engine)} with ${says(OLD.hub)} to ${says(NEW.engine)} with ${says(NEW.hub)}`)
  rig.scenario({ default: { turns: [{ steps: [{ text: 'OK.' }] }] } })
  const settle = () => rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, { what: 'turns to settle', timeout: SEED_SETTLE_TIMEOUT })
  await settle()

  const q = s => s.replace(/'/g, "''")
  const orgId = slug => rig.one(`SELECT id FROM ot.orgs WHERE slug = '${q(slug)}' AND state = 'active'`).id
  const netSlug = slug => rig.one(`SELECT net->'identity'->>'slug' AS s FROM ot.orgs WHERE slug = '${q(slug)}' AND state = 'active'`).s
  const hubSql = query => rig.sql(query, { db: 'orgtree_mailhub' })
  const schema = () => Number(hubSql(`SELECT (v #>> '{}')::bigint AS v FROM mailhub.hub_meta WHERE k = 'schema_version'`)[0]?.v)
  const msgs = () => hubSql('SELECT id FROM mailhub.messages ORDER BY id').map(m => m.id)
  const hosting = () => rig.api('GET', '/api/desktop/hub')
  const healthy = () => rig.waitFor(async () => { const h = await hosting(); return h.status?.healthy ? h : null }, { what: 'the hosted hub to be healthy', timeout: 120000 })
  const failed = () => rig.waitFor(async () => { const h = await hosting(); return !h.status?.running && h.error && !/^saving a copy/.test(h.error) ? h : null }, { what: 'the hub to give up', timeout: 120000 })
  const features = async () => (await (await fetch(rig.hubUrl + '/healthz', { signal: AbortSignal.timeout(10000) })).json()).features ?? []
  const keys = async () => JSON.stringify((await (await fetch(rig.hubUrl + '/healthz', { signal: AbortSignal.timeout(10000) })).json()).route_keys ?? null)
  const backups = path.join(rig.data, 'mailhub-backups')
  const copies = () => { try { return fs.readdirSync(backups).filter(f => f.endsWith('.dump')) } catch { return [] } }

  const A = rig.org
  const B = (await rig.api('POST', '/api/orgs', { name: 'Rig Hub Peer', dirs: [] })).slug
  await rig.op({ op: 'hire', name: 'zoe', tier: 'haiku', title: 'B lead', grant: 5 }, { org: B })
  await settle()
  await rig.api('POST', `/api/orgs/${A}/settings`, { net_autoconnect: true })
  const joined = async () => {
    for (const slug of [A, B]) {
      await rig.waitFor(async () => ((await rig.api('GET', `/api/orgs/${slug}`)).net?.hubs ?? []).some(h => h.connected) || null, { what: `${slug} to connect to the hub`, timeout: 120000 })
    }
  }
  const arrived = (slug, body) => rig.sql(`SELECT id FROM ot.org_inbox WHERE org_id = ${orgId(slug)} AND dir = 'in' AND body = '${q(body)}'`).length
  const wentRead = (slug, body) => rig.waitFor(() => rig.one(`SELECT state FROM ot.org_inbox WHERE org_id = ${orgId(slug)} AND dir = 'out' AND body = '${q(body)}' ORDER BY id DESC LIMIT 1`)?.state === 'read' || null,
    { what: `"${body}" to go read`, timeout: 90000 })
  /** One message each way: it arrives once, and its receipts come back. */
  const mail = async when => {
    const r = []
    for (const [from, who, to] of [[A, 'boss', B], [B, 'zoe', A]]) {
      const body = `${when}, ${from} to ${to}`
      const s = await rig.tool(who, 'orgtree_message', { to: `@net:${netSlug(to)}`, body }, { org: from })
      if (!s.ok) { r.push({ body, refused: s.text }); continue }
      try {
        await rig.waitFor(() => arrived(to, body) || null, { what: `"${body}" to arrive`, timeout: 60000 })
        await wentRead(from, body)
      } catch (e) { r.push({ body, error: e.message }); continue }
      r.push({ body, times: arrived(to, body) })
    }
    return p.check(`${when}: mail flows both ways, arrives once and its receipts go read`, r.every(x => x.times === 1), r)
  }

  // ------------------------------------------------------------- before
  await healthy(); await joined()
  const names = [netSlug(A), netSlug(B)]
  const old = schema()
  await mail('before the update')
  const sent0 = msgs()

  // ------------------------------------------------------------ blocked
  fs.writeFileSync(backups, 'in the way')
  await rig.restart(NEW)
  const held = await failed()
  p.file('error-when-the-copy-fails.txt', held.error)
  p.check('the copy cannot be made: the newer hub is not started, the database is untouched and the error says why',
    /could not be saved before the upgrade/.test(held.error) && schema() === old && JSON.stringify(msgs()) === JSON.stringify(sent0), { error: held.error, schema: schema() })

  // ------------------------------------------------------------- update
  fs.rmSync(backups)
  // turned off in an earlier version, which had a switch for it
  const settings = path.join(rig.data, 'mailhub-hosting.json')
  const saved = () => JSON.parse(fs.readFileSync(settings, 'utf8'))
  fs.writeFileSync(settings, JSON.stringify({ ...saved(), multihub: false }, null, 2) + '\n')
  await rig.restart(NEW)
  const up = await healthy(); await joined()
  p.check('the hub upgrades after one copy was saved, and multi-hub delivery is on although a saved setting says off', schema() > old && copies().length === 1 && !up.error && (await features()).includes(COPIES),
    { from: old, to: schema(), copies: copies() })
  // an old settings page still sends it
  await rig.api('PUT', '/api/desktop/hub', { name: 'Rig hub', multihub: false })
  const named = await healthy()
  p.check('a save drops the old setting, and multi-hub delivery stays on', named.name === 'Rig hub' && !('multihub' in named) && !('multihub' in saved()) && (await features()).includes(COPIES), saved())
  await rig.restart(NEW)
  const still = await healthy()
  p.check('it is still on after a restart', !still.error && (await features()).includes(COPIES))
  await joined()
  await mail('after the update')
  const key = await keys()
  p.check('the hub has a signing key', key.includes('public_key'), key)

  // a second hub of organization A, off until the end: one message's copy is owed there
  const owed = { id: 'rig-second', instance: crypto.randomUUID(), sends: [] }
  const second = http.createServer((req, res) => {
    const parts = []
    req.on('data', d => parts.push(d))
    req.on('end', () => {
      const at = new URL(req.url, 'http://x').pathname
      const say = (v, code = 200) => { res.writeHead(code, { 'content-type': 'application/json' }); res.end(JSON.stringify(v)) }
      const key = { version: '1', public_key: 'AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE' }
      const about = { name: 'Second', version: '2.5.0', now: Date.now(), roster: names.map(slug => ({ slug })) }
      if (at === '/healthz') return say({ ok: true, secure: false, hub_id: owed.instance, version: '2.5.0', max_message_bytes: 1000000, route_key: key, route_keys: [key], features: [COPIES, 'route_facts_v1'] })
      if (at === '/api/register') return say(about)
      if (at === '/api/poll') return setTimeout(() => say({ ...about, messages: [], receipts: [] }), 1000)
      if (at === '/api/send') {
        const m = JSON.parse(Buffer.concat(parts).toString())
        owed.sends.push(m)
        return say({ id: m.id, received_at: new Date().toISOString(), route_facts: { generation: '1', settled: false, facts: [{ hub_id: owed.instance, id: m.id }] } })
      }
      if (at.endsWith('/routes')) return say({ ok: true })
      say({ detail: 'Not Found' }, 404)
    })
  })
  const waits = rig.one(`SELECT id, net_id, body FROM ot.org_inbox WHERE org_id = ${orgId(A)} AND dir = 'out' ORDER BY id DESC LIMIT 1`)
  const hub = JSON.stringify({ id: owed.id, address: `http://127.0.0.1:${port}`, enabled: true })
  const payload = JSON.stringify({ id: waits.net_id, from: names[0], to: names[1], body: waits.body, kind: 'message', attachments: [], copy: { v: 1, intended_legs: 2, push_selectors: { to: [], from: [] } } })
  rig.exec(`UPDATE ot.orgs SET net = jsonb_set(net, '{hubs}', (net->'hubs') || '${q(hub)}'::jsonb) WHERE id = ${orgId(A)};
    INSERT INTO ot.net_sent_legs (inbox_id, org_id, hub, instance, rank, payload, owed) VALUES (${waits.id}, ${orgId(A)}, '${owed.id}', '${owed.instance}', 1, '${q(payload)}', true);
    INSERT INTO ot.net_contact_hubs (org_id, hub, owner, instance, old_app) VALUES (${orgId(A)}, '${owed.id}', '${'a'.repeat(64)}', '${owed.instance}', false)`)
  const leg = () => rig.one(`SELECT state, tries FROM ot.net_sent_legs WHERE inbox_id = ${waits.id} AND hub = '${owed.id}'`)
  const kept = () => rig.sql(`SELECT 1 FROM ot.net_contact_hubs WHERE hub = '${owed.id}'`).length

  // --------------------------------------------------------------- back
  await rig.restart(OLD)
  const refused = await failed()
  p.check('the older engine starts on the upgraded data, and its hub refuses the newer database', /newer than this hub understands/.test(refused.error), refused.error)
  // a later copy that this hub cannot open either, as an update from one test version to the next leaves
  const later = path.join(backups, 'mail-hub-schema-99-20991231-000000.dump')
  fs.writeFileSync(later, 'not for this hub')
  const script = spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(backups, 'restore-mail-hub.ps1'), '-Yes'],
    { encoding: 'utf8', windowsHide: true, timeout: 300000, env: cleanEnv() })
  p.file('restore-output.txt', script.stdout + script.stderr)
  fs.rmSync(later)
  p.check('restore-mail-hub.ps1 puts back the copy this hub can open: the older schema and every message sent before the update', script.status === 0 && schema() === old && JSON.stringify(msgs()) === JSON.stringify(sent0),
    { exit: script.status, said: script.stdout.trim(), schema: schema(), messages: msgs().length })
  p.check('the script says the signing key is kept, and leaves no file of it behind', /signing key is kept/.test(script.stdout) && !fs.readdirSync(backups).some(f => /key/.test(f)), fs.readdirSync(backups))
  await rig.restart()
  await healthy(); await joined()
  p.check('after a restart the older hub is healthy and both organizations keep their addresses', schema() === old && JSON.stringify([netSlug(A), netSlug(B)]) === JSON.stringify(names), names)
  const again = spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(backups, 'restore-mail-hub.ps1'), '-Yes'],
    { encoding: 'utf8', windowsHide: true, timeout: 300000, env: cleanEnv() })
  p.check('the script refuses while the hub runs', again.status === 1 && schema() === old, again.stdout.trim())
  await mail('back on the older Orgtree')
  p.check('the older Orgtree leaves the owed copy and who has a device where as they are', leg()?.state === 'queued' && kept() === 1, { leg: leg(), kept: kept() })

  // -------------------------------------------------------------- again
  await rig.restart(NEW)
  await healthy(); await joined()
  p.check('the newer Orgtree again: a second copy is saved and the first is kept', schema() > old && copies().length === 2, copies())
  p.check("the hub's signing key is the one from before going back", await keys() === key, { before: key, after: await keys() })
  await mail('updated again')
  p.check('the owed copy still waits for its hub', leg()?.state === 'queued' && owed.sends.length === 0, leg())
  await new Promise((ok, no) => second.listen(port, '127.0.0.1', ok).on('error', no))
  await rig.waitFor(() => leg()?.state === 'accepted' || null, { what: 'the owed copy to go to the second hub', timeout: 120000 }).catch(e => p.note(e.message))
  await new Promise(ok => setTimeout(ok, 5000))
  p.check('the second hub is on: it gets the owed copy, once, and nothing else', leg()?.state === 'accepted' && owed.sends.length === 1 && owed.sends[0].id === waits.net_id, { leg: leg(), sends: owed.sends.map(m => m.id), wanted: waits.net_id })
  second.close(); second.closeAllConnections()

  // ------------------------------------------------------------- no key
  await rig.restart(OLD)
  await failed()
  const above = schema()
  rig.exec(`UPDATE mailhub.hub_meta SET v = to_jsonb('${crypto.randomUUID()}'::text) WHERE k = 'hub_id'`, { db: 'orgtree_mailhub' })
  const other = spawnSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(backups, 'restore-mail-hub.ps1'), '-Yes'],
    { encoding: 'utf8', windowsHide: true, timeout: 300000, env: cleanEnv() })
  p.check('a key of another hub identity is not taken: the mail is put back and the script says the key is not kept',
    above > old && other.status === 0 && schema() === old && /signing key could not be kept/.test(other.stdout), { exit: other.status, said: other.stdout.trim() })

  p.keep(rig, { agents: ['boss', 'zoe'], grep: /mail hub|network|hub/i })
  return p.summary()
}
