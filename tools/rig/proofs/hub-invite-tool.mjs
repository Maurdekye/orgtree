// Proof: an agent that holds the org mailbox creates a working invite file for the hub this engine hosts, and the code is
// nowhere but in that file (docs/agents/mail-and-hub.md, orgtree_hub_invite). Loopback only, synthetic data.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/hub-invite-tool.mjs --hub <orgtree-mailhub.exe> --no-ui
import fs from 'node:fs'
import path from 'node:path'

import { Proof } from '../proof.mjs'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'

export async function setup(flags) {
  if (typeof flags.hub !== 'string') throw new Error('--hub <orgtree-mailhub.exe> is needed; see the top of this file')
  return { hub: flags.hub, fixture: { org: { name: 'Invites' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }, { name: 'otto', tier: 'haiku', grant: 4 }],
    scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig) {
  const p = new Proof('hub-invite-tool')
  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, { what: 'the seed turns settle', timeout: SEED_SETTLE_TIMEOUT })
  const hub = await rig.waitFor(async () => { const h = await rig.api('GET', '/api/desktop/hub'); return h.status?.supports_secure_hubs ? h.status : null }, { what: 'the hosted hub answers', timeout: 120000 })
  await rig.api('POST', `/api/orgs/${rig.org}/audiences`, { action: 'grant', node: 'rhea', target: 'extern', reason: 'proof' }).catch(e => p.note(e.message))
  const call = async (agent, args) => { const r = await rig.tool(agent, 'orgtree_hub_invite', args); return { ok: !!r.ok, v: r.text } }
  const read = r => { if (!r.ok) throw new Error(r.v); return JSON.parse(r.v) }

  p.check('an agent without the mailbox is told whom to ask', (r => !r.ok && /not the org mailbox/.test(r.v) && /@rhea or the user/.test(r.v))(await call('otto', { action: 'list' })))
  const local = await call('rhea', { action: 'create', label: 'Alex' })
  p.check('a hub open to this computer only needs an address', !local.ok && /this computer only/.test(local.v), local.v)

  const made = await call('rhea', { action: 'create', label: 'Alex', expires: '1h', address: hub.address })
  if (!p.check('with one the invite is made', made.ok, made.v)) return p.summary()
  const one = read(made), file = fs.readFileSync(one.path, 'utf8'), doc = JSON.parse(file)
  p.check('the file is in the agent\'s own folder, for one use, and names the hub', path.dirname(one.path) === path.join(rig.data, 'scratch', rig.org, 'rhea')
    && one.uses === 1 && doc.format === 'orgtree-mailhub-invite' && doc.hubs[0] === hub.address && doc.hub_id === hub.hub_id, { one, hubs: doc.hubs, name: doc.hub_name })
  p.check('the answer has no code, says to delete the file and that the hub is open', !/mhi1_/.test(JSON.stringify(one)) && /delete your copy/.test(one.next) && /everyone who can reach it/.test(one.note))
  const again = read(await call('rhea', { action: 'create', label: 'Alex', no_address: true }))
  p.check('the same label gets a new file, without an address', /alex-2\.mailhub-invite$/.test(again.path) && JSON.parse(fs.readFileSync(again.path, 'utf8')).hubs === undefined && fs.readFileSync(one.path, 'utf8') === file, again.path)

  const own = await rig.api('POST', '/api/desktop/hub/invites', { label: 'Mine', uses: 1, expires: '1h' })
  const list = read(await call('rhea', { action: 'list' })).invites
  p.check('the list has what agents created and not the user\'s own', list.length === 2 && list.every(i => i.created_by === 'rhea') && !list.some(i => i.id === own.id), list)
  const shown = (await rig.api('GET', '/api/desktop/hub/access')).invites
  p.check('App settings say which agent created an invite, and nothing for the user\'s', shown.find(i => i.id === one.id)?.created_by?.agent === 'rhea' && shown.find(i => i.id === own.id)?.created_by === undefined, shown)
  p.check('the user\'s invite can\'t be revoked by an agent', (r => !r.ok && /no agent of this organization created/.test(r.v))(await call('rhea', { action: 'revoke', id: own.id })))

  const redeem = code => fetch(`${hub.address}/api/tokens/redeem`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ invite: code, label: 'proof' }) }).then(r => r.status)
  p.check('the file\'s invite lets one person in, once', await redeem(doc.invite) === 201 && await redeem(doc.invite) === 403)
  p.check('a revoked one lets nobody in', (await call('rhea', { action: 'revoke', id: again.id })).ok && await redeem(JSON.parse(fs.readFileSync(again.path, 'utf8')).invite) === 403)

  // the row that names the creator can't be written: no invite and no file may be left
  rig.exec('ALTER TABLE ot.hub_agent_invites ADD CONSTRAINT proof_refuses CHECK (false) NOT VALID')
  {
    const before = (await rig.api('GET', '/api/desktop/hub/access')).invites.length
    const r = await call('rhea', { action: 'create', label: 'Nobody', no_address: true })
    p.check('an invite whose creator can\'t be saved is withdrawn with its file', !r.ok && /withdrawn and its file deleted/.test(r.v)
      && (await rig.api('GET', '/api/desktop/hub/access')).invites.length === before && !fs.existsSync(path.join(path.dirname(one.path), 'nobody.mailhub-invite')), r.v)
  }

  await rig.op({ op: 'retool', node: 'rhea', tools: { orgtree: { orgmod: false } } })
  p.check('the switch turns it off', (r => !r.ok && /disabled by your Orgtree tool group scope/.test(r.v))(await call('rhea', { action: 'list' })))
  // every code and token of this run: from invite files, from the app's own Create invite, typed into the app, and a token
  const token = (await rig.api('POST', '/api/desktop/hub/tokens', { label: 'proof', kind: 'member' })).token
  await rig.api('POST', '/api/net/hub-redeem', { address: hub.address, invite: own.invite }).catch(() => {})
  await rig.api('POST', `/api/orgs/${rig.org}/net/accept-invite`, { content: file }).catch(() => {})
  await rig.api('POST', '/api/net/probe', { address: hub.address, token }).catch(() => {})
  const codes = [doc.invite, JSON.parse(fs.readFileSync(again.path, 'utf8')).invite, own.invite, token], log = rig.engineLog()
  p.check('none of them is in the engine log, which tells of the calls', codes.every(c => /^mh[it]1_.{8}/.test(c ?? '') && !log.includes(c)) && !log.includes('mhi1_')
    && ['orgtree_hub_invite', 'net/accept-invite', 'net/hub-redeem', 'hub/tokens'].every(x => log.includes(x)), { bytes: log.length, found: codes.map(c => log.includes(c)) })
  p.keep(rig, { agents: ['rhea'], grep: /invite|hub/i })
  return p.summary()
}
