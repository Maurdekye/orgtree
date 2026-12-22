// Proof: a Gemini agent on Antigravity's ACP is given recordings as sound, at the start of a turn and in the middle of
// one; what Antigravity or the model refuses costs neither the message nor the agent (docs/rust-engine/
// voice-attachments.md). Fake Antigravity, real engine.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-sound.mjs
import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const be = n => { const b = Buffer.alloc(4); b.writeUInt32BE(n); return b }
/** The head of an M4A of so many seconds. */
const m4a = (seconds, size = 0) => {
  const b = Buffer.concat([Buffer.from('\0\0\0\x1cftypM4A \0\0\0\0\0\0\0\x6cmvhd\0\0\0\0\0\0\0\0\0\0\0\0', 'latin1'), be(1000), be(seconds * 1000)])
  return Buffer.concat([b, Buffer.alloc(Math.max(0, size - b.length))])
}
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64')
const AGENTS = { hears: 'neon', legacy: 'flash', checked: 'neon', refused: 'neon', off: 'neon' }

export async function setup() {
  return {
    fixture: { org: { name: 'Antigravity sound' }, agents: [{ name: 'boss', tier: 'opus', grant: 24 }] },
    prepare: ({ dir }) => {
      fs.mkdirSync(path.join(dir, 'fakecli'), { recursive: true })
      fs.writeFileSync(path.join(dir, 'fakecli', 'agy-models.txt'), 'gemini-3.8-flash-high\tGemini 3.8 Flash (High)\ngemini-4-neon-high\tGemini 4 Neon (High)\n')
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-sound')
  rig.scenario({
    agents: {
      hears: { turns: [{ match: 'STAY', steps: [{ wait_steer_ms: 30000 }, { text: 'Done.' }] }, { steps: [{ text: 'Heard it.' }] }] },
      refused: { turns: [{ match: 'BAD sound', times: 1, steps: [{ error: 'INVALID_ARGUMENT (code 400): Request contains an invalid argument.' }] }, { steps: [{ text: 'OK.' }] }] },
    },
    default: { turns: [{ steps: [{ text: 'OK.' }] }] },
  })
  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, { what: 'seed turns to settle', timeout: SEED_SETTLE_TIMEOUT })
  await rig.api('POST', '/api/providers/agy-models/refresh')
  await rig.waitFor(async () => ((await rig.api('GET', '/api/providers')).providers ?? []).find(pr => pr.id === 'google')?.tiers?.some(t => t.tier === 'neon'), { what: 'Neon in the model list', timeout: 30000 })
  for (const [name, tier] of Object.entries(AGENTS)) await rig.op({ op: 'hire', name, parent: 'boss', tier })
  const setFixture = (name, obj) => {
    const dir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE name='${name}'`).scratch_dir
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  setFixture('checked', { rejectSound: true })
  setFixture('off', { audioCapability: false })

  const upload = async (agent, name, bytes) => {
    const r = await fetch(`${rig.url}/api/orgs/${rig.org}/nodes/${agent}/upload?name=${encodeURIComponent(name)}`, { method: 'POST', body: bytes, headers: { 'X-Orgtree-Desktop-Token': rig.token } })
    if (!r.ok) throw new Error(`upload ${name}: ${r.status} ${await r.text()}`)
    return (await r.json()).path
  }
  const send = async (agent, text, files) => rig.api('POST', `/api/orgs/${rig.org}/nodes/${agent}/message`, { text, attachments: await Promise.all(Object.entries(files).map(([n, b]) => upload(agent, n, b))) })
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => l.kind === kind)
  const given = (agent, text, nth = 0) => rig.waitFor(() => log(agent, 'prompt_received').filter(l => (l.text ?? '').includes(text))[nth], { what: `${agent} "${text}" ${nth}`, timeout: SEED_SETTLE_TIMEOUT })
  const idle = agent => rig.waitFor(() => !rig.one(`SELECT 1 AS busy FROM ot.turns t JOIN ot.agents a ON a.id=t.agent_id WHERE a.name='${agent}' AND t.ended_at IS NULL`)
    && !rig.one(`SELECT 1 AS waits FROM ot.mail m JOIN ot.agents a ON a.id=m.recipient_agent_id WHERE a.name='${agent}' AND m.state IN ('pending','delivering')`), { what: `${agent} at rest`, timeout: SEED_SETTLE_TIMEOUT })
  const errors = agent => rig.sql(`SELECT t.error FROM ot.turns t JOIN ot.agents a ON a.id=t.agent_id WHERE a.name='${agent}' AND t.error IS NOT NULL`).map(r => r.error)
  const session = agent => rig.one(`SELECT session_id FROM ot.agents WHERE name='${agent}'`).session_id
  const transcript = agent => JSON.stringify(rig.sql(`SELECT body FROM ot.convo WHERE agent_id=(SELECT id FROM ot.agents WHERE name='${agent}')`))
  const isM4a = s => s?.length === 1 && s[0].mime === 'audio/mp4' && s[0].data === m4a(5).toString('base64').slice(0, 24)

  await send('hears', 'START of a turn', { 'voice note.m4a': m4a(5) })
  const start = await given('hears', 'START of a turn')
  await idle('hears')
  p.check('a recording starts a Neon turn as sound', isM4a(start.sounds) && start.text.includes('given to you as sound with this delivery (number 1)'), start)
  p.check('the transcript says so', transcript('hears').includes('"given":"sound"'))

  await send('hears', 'LARGE ones', { 'a.m4a': m4a(5, 4.8e6), 'b.m4a': m4a(5, 4.8e6), 'long.m4a': m4a(601) })
  const large = await given('hears', 'LARGE ones')
  await idle('hears')
  p.check('two recordings near the limit fit one delivery, one that is too long stays a file', large.sounds?.length === 2 && large.text.split('NOT given to you as sound').length === 2, { ...large, sounds: large.sounds?.length })

  await rig.userMail('hears', 'STAY for more')
  await rig.waitFor(() => log('hears', 'step').some(l => l.step?.wait_steer_ms), { what: 'the turn to wait', timeout: SEED_SETTLE_TIMEOUT })
  await send('hears', 'DURING the turn', { 'voice.m4a': m4a(5), 'photo.png': PNG })
  const during = await given('hears', 'DURING the turn')
  await idle('hears')
  p.check('a running turn takes the recording and the picture', during.active_turn === true && isM4a(during.sounds) && during.image_count === 1 && during.text.includes('given to you as sound'), during)
  p.check('no turn failed', errors('hears').length === 0, errors('hears'))

  await send('legacy', 'AN OLDER model', { 'voice.m4a': m4a(5) })
  const older = await given('legacy', 'AN OLDER model')
  p.check('a legacy Gemini model is given it too', isM4a(older.sounds), older)

  await send('off', 'NO sound here', { 'voice.m4a': m4a(5) })
  const off = await given('off', 'NO sound here')
  p.check('an Antigravity that takes no sound: the file, and what the agent can do', !off.sounds?.length && off.text.includes("which you can't hear directly"), off)

  await send('checked', 'MALFORMED sound', { 'voice.m4a': m4a(5) })
  const tried = await given('checked', 'MALFORMED sound'), again = await given('checked', 'MALFORMED sound', 1)
  await idle('checked')
  p.check('refused by Antigravity: once more without it, and the agent is told', tried.rejected_sound === true && !again.sounds?.length && again.text.includes('you were NOT given them') && errors('checked').length === 0, again)

  await rig.userMail('refused', 'FIRST words')
  await given('refused', 'FIRST words')
  await idle('refused')
  const before = session('refused')
  await send('refused', 'BAD sound', { 'voice.m4a': m4a(5) })
  const bad = await given('refused', 'BAD sound'), repeat = await given('refused', 'BAD sound', 1)
  await idle('refused')
  p.check('refused by the model: a new conversation, and the message again with its file', isM4a(bad.sounds) && !repeat.sounds?.length && repeat.text.includes('refused a recording') && repeat.session !== before && session('refused') === repeat.session, { before, repeat })
  p.check('only that turn failed', errors('refused').length === 1, errors('refused'))
  await send('refused', 'NEXT recording', { 'voice.m4a': m4a(5) })
  const next = await given('refused', 'NEXT recording')
  await idle('refused')
  p.check('later recordings are given as sound again', isM4a(next.sounds) && errors('refused').length === 1, next)

  p.keep(rig, { agents: Object.keys(AGENTS), grep: /recording|media|ERROR/ })
  return p.summary()
}
