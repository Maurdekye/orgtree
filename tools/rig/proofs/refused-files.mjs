// Proof: mail between agents is refused when the receiving agent can't access an attached file; the refusal names a folder
// that works, and nothing is stored (docs/rust-engine/voice-attachments.md, "Mail between agents"). Real engine, no model.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/refused-files.mjs
import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

export async function setup() {
  const a = (name, parent) => ({ name, tier: 'opus', grant: parent ? 0 : 24, ...(parent && { parent }) })
  return { fixture: { org: { name: 'Refused files' }, agents: [a('lead'), a('ann', 'lead'), a('ben', 'lead'), a('loner')], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig) {
  const p = new Proof('refused-files')
  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, { what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT })
  const scratch = path.join(rig.data, 'scratch', rig.org)
  const id = name => rig.one(`SELECT id FROM ot.agents WHERE name='${name}'`).id
  const team = name => path.join(scratch, '_teams', String(id(name)))
  const put = (dir, name) => { fs.mkdirSync(dir, { recursive: true }); fs.writeFileSync(path.join(dir, name), 'x'); return path.join(dir, name) }
  const mails = () => Number(rig.one('SELECT count(*) AS n FROM ot.mail').n)
  const send = async (from, to, files, body = 'See the file.') => {
    const before = mails(), r = await rig.tool(from, 'orgtree_message', { metadata: { to, notice: true, attachments: files }, body })
    return { ...r, stored: mails() - before }
  }
  for (const n of ['lead', 'ann', 'ben', 'loner']) fs.mkdirSync(team(n), { recursive: true })
  const own = put(path.join(scratch, 'ann'), 'report.txt')

  const peer = await send('ann', 'ben', [own])
  p.check("to a peer: refused, nothing stored, the team's folder named", !peer.ok && peer.stored === 0 && peer.text.includes("@ben can't access") && peer.text.includes(own) && peer.text.includes(`Put it in ${team('lead')},`), peer)
  const again = await send('ann', 'ben', [put(team('lead'), 'report.txt')])
  p.check('from that folder it goes', again.ok && again.stored === 1, again)
  const up = await send('ann', 'lead', [own])
  p.check('to the superior: goes', up.ok && up.stored === 1, up)
  const down = await send('lead', 'ann', [put(path.join(scratch, 'lead'), 'plan.txt'), own])
  p.check("to a report: refused for the superior's own file only", !down.ok && down.stored === 0 && down.text.includes('plan.txt') && !down.text.includes('report.txt'), down)
  const list = await send('ann', ['lead', 'ben'], [own])
  p.check('several recipients: one gets it, the result names the other', list.ok && list.stored === 1 && /Sent to 1 of 2/.test(list.text) && /- ben: refused: @ben can't access/.test(list.text), list)
  const far = await send('ann', 'loner', [own])
  p.check('no way to the recipient: the ordinary refusal', !far.ok && far.stored === 0 && !far.text.includes("can't access"), far)
  const text = await send('ann', 'ben', [], `My report is in ${own}.`)
  p.check('a path written in the text is not checked', text.ok && text.stored === 1, text)

  const made = await rig.tool('lead', 'orgtree_project', { action: 'create', name: 'build', index: 0 })
  for (const n of ['cat', 'dan']) await rig.op({ op: 'hire', name: n, parent: 'build', tier: 'opus' })
  const plan = path.join(scratch, 'lead', 'plan.txt')
  const project = await send('lead', 'build', [plan])
  p.check("to a project: refused, both agents and the project's folder named", made.ok && !project.ok && project.stored === 0 && /@cat and @dan in project build can't access/.test(project.text) && project.text.includes(`Put it in ${team('build')},`), { made: made.text, ...project })
  const shared = await send('lead', 'build', [put(team('build'), 'plan.txt')])
  p.check('from there it goes', shared.ok && shared.stored >= 1, shared)
  const before = mails(), cast = await rig.tool('lead', 'orgtree_project', { action: 'broadcast', name: 'build', body: 'See the plan.', attachments: [plan] })
  p.check('a broadcast: refused for each agent', (cast.text.match(/can't access/g) ?? []).length === 2 && mails() === before, cast)

  p.keep(rig, { agents: ['lead', 'ann', 'ben'], grep: /ERROR/ })
  return p.summary()
}
