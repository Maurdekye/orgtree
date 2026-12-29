// Proof: mail that reaches a real OpenCode in the middle of a turn. What the agent wrote before the mail stays above
// it, and no text shows twice (the check left open by the doubled-text fix de383ac). Only OpenCode 2.0.28 takes mail
// between tool calls (docs/rust-engine/opencode-mail.md).
//   node tools/rig/rig.mjs run tools/rig/proofs/opencode-mail-text.mjs --real-opencode <2.0.28 opencode.exe>
import fs from 'node:fs'
import path from 'node:path'
import { Proof } from '../proof.mjs'
import { startOpenCodeSynthetic } from '../opencode-synthetic.mjs'

export async function setup(flags) {
  if (typeof flags['real-opencode'] !== 'string') throw Error('explicit --real-opencode required')
  return { name: 'opencode-mail-text', fixture: { org: { name: 'OpenCode mail text' }, agents: [{ name: 'boss', tier: 'sol', grant: 12 }] } }
}

const BEFORE = 'Text written before the mail.', AFTER = 'Synthetic mail proof complete.', MAIL = 'MAIL_IN_THE_TURN'

export default async function (rig) {
  const p = new Proof('opencode-mail-text')
  const model = await startOpenCodeSynthetic()
  try {
    const found = await rig.waitFor(async () => (await rig.api('GET', '/api/harnesses')).harnesses?.find(h => h.id === 'opencode' && h.installed && h.version), { what: 'OpenCode discovery' })
    p.check('OpenCode 2.0.28, the version that takes mail in a turn', found.version === '2.0.28', found.version)
    const added = await rig.api('POST', '/api/langservers', { preset: 'custom', address: model.url, base_path: 'v1', harness: 'opencode', label: 'Mail text', models: [{ id: 'mail-fixture', context: 131072 }] })
    await rig.op({ op: 'hire', name: 'reader', parent: 'boss', tier: Object.values(added.server.models)[0].tier, grant: 1,
      charter: 'Synthetic fixture.', tools: { bash: false, edit: false }, permission_mode: 'default' })
    const agent = rig.agentRow('reader')
    const scratch = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id=${agent.id}`).scratch_dir
    fs.mkdirSync(scratch, { recursive: true })
    const file = path.join(scratch, 'mail-text.txt')
    fs.writeFileSync(file, 'Synthetic read fixture.')
    const phase = model.arm('MAIL_TEXT_CASE', file, 1, BEFORE)
    await rig.userMail('reader', 'MAIL_TEXT_CASE')
    const asked = Date.now()
    await rig.waitFor(() => model.requests.some(q => q.body.tools?.length), { what: 'OpenCode to start and ask the model', timeout: 150000 })
    p.note(`the first model request came after ${Date.now() - asked} ms`)
    await phase.first()
    const turn = rig.turns('reader').find(t => !t.ended_at)?.id
    const sent = await rig.tool('boss', 'orgtree_message', { to: 'reader', body: MAIL })
    if (!sent.ok) throw Error(sent.text)
    phase.releaseFirst()
    const second = await phase.second()
    p.check('the mail is in the next model request of the same turn', JSON.stringify(second.body.messages).includes(MAIL)
      && rig.turns('reader').find(t => !t.ended_at)?.id === turn)
    // while the turn still runs: what a window shows now
    const count = (text, what) => text.split(what).length - 1
    const chat = async () => JSON.stringify(await rig.api('GET', `/api/orgs/${rig.org}/nodes/reader/chat?last=50`))
    const live = await chat()
    p.check('in the running turn the earlier text shows once', count(live, BEFORE) === 1, count(live, BEFORE))
    phase.releaseSecond()
    await rig.waitFor(() => rig.turns('reader').every(t => t.ended_at), { what: 'the turn to end' })
    const rows = rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${agent.id} ORDER BY seq`)
    const at = what => rows.filter(r => JSON.stringify(r.body).includes(what)).map(r => Number(r.seq))
    const [text, mail, end] = [at(BEFORE), at(MAIL), at(AFTER)]
    const brief = rows.map(r => [r.seq, r.body.role, String(r.body.text ?? '').slice(0, 60), (r.body.tools ?? []).length])
    p.check('saved in order: the text before the mail, the mail, the text after it, each once',
      text.length === 1 && mail.length === 1 && end.length === 1 && text[0] < mail[0] && mail[0] < end[0], { text, mail, end, brief })
    const done = await chat()
    p.check('afterwards nothing shows twice', count(done, BEFORE) === 1 && count(done, AFTER) === 1, [count(done, BEFORE), count(done, AFTER)])
    p.check('the server saw no error', model.errors.length === 0, model.errors)
    p.keep(rig, { agents: ['reader'], grep: /OpenCode|ACP/ })
  } catch (e) {
    p.check('ran to the end', false, { error: String(e), errors: model.errors, turns: rig.turns('reader'),
      asked: model.requests.map(q => [q.path, q.body.tools?.length ?? 0, JSON.stringify(q.body.messages).slice(-200)]) })
  } finally { await model.close() }
  return p.summary()
}
