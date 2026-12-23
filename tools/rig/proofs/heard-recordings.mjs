// Proof: a recording is given as sound to a Codex model that hears, at the start of a turn and in the middle of one
// together with pictures; every other agent gets the file and a line about it; a recording the provider refuses costs
// neither the message nor the conversation. The same for what one agent attaches for another (docs/rust-engine/voice-attachments.md). Fake Codex, real engine.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/heard-recordings.mjs
import fs from 'node:fs'
import path from 'node:path'
import { Proof } from '../proof.mjs'

const be = n => { const b = Buffer.alloc(4); b.writeUInt32BE(n); return b }
/** The head of an M4A of so many seconds. */
const m4a = (seconds, size = 0) => {
  const b = Buffer.concat([Buffer.from('\0\0\0\x1cftypM4A \0\0\0\0\0\0\0\x6cmvhd\0\0\0\0\0\0\0\0\0\0\0\0', 'latin1'), be(1000), be(seconds * 1000)])
  return Buffer.concat([b, Buffer.alloc(Math.max(0, size - b.length))])
}
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64')
const REFUSED = { refuse_sound: true }, OK = { text: 'OK.' }, WAIT = { poll_mail: { timeout_ms: 60000 } }

export async function setup() {
  return { fixture: { org: { name: 'Heard recordings' }, agents: [
    { name: 'hears', tier: 'astra', grant: 4 }, { name: 'deaf', tier: 'luna', grant: 4 }, { name: 'opener', tier: 'astra', grant: 4 }, { name: 'midway', tier: 'astra', grant: 4 },
    { name: 'reader', tier: 'astra', grant: 4 }, { name: 'peer', tier: 'luna', grant: 4 }, { name: 'report', tier: 'luna', grant: 0, parent: 'reader' },
  ], scenario: { agents: {
    hears: { turns: [{ match: 'STAY', steps: [{ text: 'Working.' }, WAIT, OK] }] },
    reader: { turns: [{ match: 'STAY', steps: [{ text: 'Working.' }, WAIT, OK] }] },
    opener: { turns: [{ steps: [REFUSED, OK] }] },
    midway: { turns: [{ match: 'STAY', times: 1, steps: [{ text: 'Working.' }, WAIT, REFUSED, OK] }, { steps: [REFUSED, OK] }] },
  }, default: { turns: [{ steps: [OK] }] } } } }
}

export default async function (rig) {
  const p = new Proof('heard-recordings')
  const upload = async (agent, name, bytes) => {
    const r = await fetch(`${rig.url}/api/orgs/${rig.org}/nodes/${agent}/upload?name=${encodeURIComponent(name)}`, { method: 'POST', body: bytes, headers: { 'X-Orgtree-Desktop-Token': rig.token } })
    if (!r.ok) throw new Error(`upload ${name}: ${r.status} ${await r.text()}`)
    return (await r.json()).path
  }
  const send = async (agent, text, files) => rig.api('POST', `/api/orgs/${rig.org}/nodes/${agent}/message`, { text, attachments: await Promise.all(Object.entries(files).map(([n, b]) => upload(agent, n, b))) })
  const inputs = (agent, method) => rig.fakeLog(agent).filter(l => l.line?.method === method).map(l => l.line.params)
  const seen = (params) => ({ thread: params.threadId, text: params.input.map(i => i.text ?? '').join(' '), kinds: params.input.map(i => i.type), sounds: params.input.filter(i => i.type === 'audio').map(i => i.url.slice(0, 22)) })
  // the first Codex turn waits a minute for the sign-in helper, which a rig doesn't have
  const given = (agent, method, text, nth = 0) => rig.waitFor(() => inputs(agent, method).map(seen).filter(s => s.text.includes(text))[nth], { what: `${agent} ${method} "${text}" ${nth}`, timeout: 120000 })
  const idle = agent => rig.waitFor(() => !rig.one(`SELECT 1 AS busy FROM ot.turns t JOIN ot.agents a ON a.id=t.agent_id WHERE a.name='${agent}' AND t.ended_at IS NULL`)
    && !rig.one(`SELECT 1 AS waits FROM ot.mail m JOIN ot.agents a ON a.id=m.recipient_agent_id WHERE a.name='${agent}' AND m.state IN ('pending','delivering')`), { what: `${agent} at rest`, timeout: 60000 })
  const errors = agent => rig.sql(`SELECT t.error FROM ot.turns t JOIN ot.agents a ON a.id=t.agent_id WHERE a.name='${agent}' AND t.error IS NOT NULL`).map(r => r.error)
  const session = agent => rig.one(`SELECT session_id FROM ot.agents WHERE name='${agent}'`).session_id
  const transcript = agent => JSON.stringify(rig.sql(`SELECT body FROM ot.convo WHERE agent_id=(SELECT id FROM ot.agents WHERE name='${agent}')`))
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)

  // the model list says who hears; it is read after the engine starts
  await rig.waitFor(() => rig.fakeLog('probe').some(l => l.line?.method === 'model/list'), { what: 'the model list', timeout: 90000 }).catch(e => p.note(e.message))

  await send('hears', 'START of a turn', { 'voice note.m4a': m4a(5) })
  const start = await given('hears', 'turn/start', 'START of a turn')
  p.check('a recording starts a turn as sound', same(start.sounds, ['data:audio/mp4;base64,']) && /given to you as sound with this delivery \(number 1\)/.test(start.text), start)
  await idle('hears')

  await send('hears', 'LONG one', { 'long.m4a': m4a(601), 'big.m4a': m4a(5, 5 * 1024 * 1024 + 1), 'song.flac': Buffer.from('fLaC'), 'short.m4a': m4a(5) })
  const long = await given('hears', 'turn/start', 'LONG one')
  p.check('what is too long, too large or in another format stays a file, and says so', long.sounds.length === 1 && long.text.split('NOT given to you as sound').length === 4, long)
  await idle('hears')

  await rig.userMail('hears', 'STAY for more')
  await given('hears', 'turn/start', 'STAY for more')
  await rig.waitFor(() => rig.fakeLog('hears').some(l => l.kind === 'step' && l.step?.poll_mail), { what: 'the turn to wait', timeout: 60000 })
  await send('hears', 'DURING the turn', { 'photo.png': PNG, 'voice.m4a': m4a(5) })
  const during = await given('hears', 'turn/steer', 'DURING the turn')
  p.check('a running turn takes the picture and the recording', during.kinds.includes('localImage') && during.sounds.length === 1 && /an IMAGE, sent along/.test(during.text), during)
  await idle('hears')
  p.check('no turn failed', errors('hears').length === 0, errors('hears'))
  const shown = transcript('hears')
  p.check('the transcript has what was given as sound and what as a file', shown.includes('"given":"sound"') && shown.includes('"given":"file"') && shown.includes('"given":"picture"') && !shown.includes('data:audio'))

  await rig.op({ op: 'switch_model', node: 'hears', tier: 'sol' })
  await send('hears', 'AFTER the switch', { 'voice.m4a': m4a(5) })
  const after = await given('hears', 'turn/start', 'AFTER the switch')
  await idle('hears')
  p.check('on a model that cannot hear it goes on, with the file', after.sounds.length === 0 && after.text.includes("which you can't hear directly") && errors('hears').length === 0, after)

  await send('deaf', 'CANNOT hear', { 'voice.m4a': m4a(5) })
  const deaf = await given('deaf', 'turn/start', 'CANNOT hear')
  p.check('an agent that cannot hear gets the file and what it can do', deaf.sounds.length === 0 && /can't hear directly\. Transcribe it with something you already have/.test(deaf.text), deaf)

  // refused at the start of a turn
  await rig.userMail('opener', 'FIRST words')
  await given('opener', 'turn/start', 'FIRST words'); await idle('opener')
  const before = session('opener')
  await send('opener', 'REFUSED at once', { 'voice.m4a': m4a(5) })
  const first = await given('opener', 'turn/start', 'REFUSED at once'), again = await given('opener', 'turn/start', 'REFUSED at once', 1)
  await idle('opener')
  const fork = rig.fakeLog('opener').find(l => l.kind === 'thread' && l.action === 'fork')
  p.check('the conversation goes on from before the refused turn', fork?.from === before && session('opener') === fork?.thread && again.thread === fork?.thread && again.thread !== first.thread, { before, fork, now: session('opener'), again: again.thread })
  p.check('the message comes again with its file only, and why', first.sounds.length === 1 && again.sounds.length === 0 && again.text.includes("which you can't hear directly") && again.text.includes('refused a recording'), again)
  await send('opener', 'NEXT recording', { 'voice.m4a': m4a(5) }).then(() => given('opener', 'turn/start', 'NEXT recording'))
  p.check('one failed turn, one repeat', errors('opener').length <= 2 && inputs('opener', 'turn/start').map(seen).filter(s => s.text.includes('REFUSED at once')).length === 2, errors('opener'))
  p.check('the transcript says so once and keeps the message once', transcript('opener').includes('The provider refused a recording given as sound'))
  await idle('opener')

  // refused in the middle of one
  await rig.userMail('midway', 'STAY for more')
  await given('midway', 'turn/start', 'STAY for more')
  await rig.waitFor(() => rig.fakeLog('midway').some(l => l.kind === 'step' && l.step?.poll_mail), { what: 'the turn to wait', timeout: 60000 })
  await send('midway', 'REFUSED midway', { 'voice.m4a': m4a(5) })
  await given('midway', 'turn/steer', 'REFUSED midway')
  const recall = await given('midway', 'turn/start', 'refused a recording')
  await idle('midway')
  p.check('what the stopped turn had been given is repeated', recall.sounds.length === 0 && recall.text.includes('STAY for more') && recall.text.includes('REFUSED midway') && recall.text.includes('already delivered to you'), recall)
  p.check('only the refused turn failed', errors('midway').length === 1, errors('midway'))

  // one agent attaches files for another, with the real tool: the mail shares their paths and holds no copy
  const put = (dir, name, bytes) => { const d = path.join(rig.data, 'scratch', rig.org, dir); fs.mkdirSync(d, { recursive: true }); fs.writeFileSync(path.join(d, name), bytes); return path.join(d, name) }
  const share = async (from, text, files, more = {}) => {
    const r = await rig.tool(from, 'orgtree_message', { metadata: { to: 'reader', attachments: files, ...more }, body: text })
    if (!r.ok) throw new Error(`${from}: ${r.text}`)
  }
  const voice = put('_shared', 'shared voice.m4a', m4a(5)), photo = put('_shared', 'shared photo.png', PNG)
  await share('peer', 'SHARED at rest', [voice, photo])
  const rest = await given('reader', 'turn/start', 'SHARED at rest')
  await idle('reader')
  p.check("another agent's recording and picture start a turn as themselves, and their paths stay", rest.sounds.length === 1 && rest.kinds.includes('localImage')
    && rest.text.includes(`- \`${voice}\``) && rest.text.includes('given to you as sound with this delivery (number 1)'), rest)
  p.check('the mail itself holds no attachment', same(rig.one("SELECT attachments FROM ot.mail WHERE body LIKE 'SHARED at rest%'").attachments, []))

  await rig.userMail('reader', 'STAY for more')
  await given('reader', 'turn/start', 'STAY for more')
  await rig.waitFor(() => rig.fakeLog('reader').some(l => l.kind === 'step' && l.step?.poll_mail), { what: 'the turn to wait', timeout: 60000 })
  await share('peer', 'SHARED while working', [voice, photo])
  const working = await given('reader', 'turn/steer', 'SHARED while working')
  await idle('reader')
  p.check('they join a running turn too', working.sounds.length === 1 && working.kinds.includes('localImage') && /an IMAGE, sent along/.test(working.text), working)

  await share('report', 'FROM a report', [put('report', 'own.m4a', m4a(5))])
  const below = await given('reader', 'turn/start', 'FROM a report')
  await idle('reader')
  p.check("a superior hears a recording in its report's folder", below.sounds.length === 1, below)

  const closed = await rig.tool('peer', 'orgtree_message', { metadata: { to: 'reader', attachments: [put('peer', 'own.m4a', m4a(5))] }, body: 'PRIVATE file' })
  p.check("a recording the recipient can't access is refused (refused-files.mjs)", !closed.ok && /@reader can't access .*own\.m4a/.test(closed.text)
    && rig.sql("SELECT 1 FROM ot.mail WHERE body LIKE 'PRIVATE file%'").length === 0, closed)

  await share('peer', 'CHANGED since', [voice, photo], { notice: true })
  put('_shared', 'shared voice.m4a', m4a(6)); fs.rmSync(photo)
  await rig.userMail('reader', 'WAKE up')
  const changed = await given('reader', 'turn/start', 'CHANGED since')
  await idle('reader')
  p.check('changed or gone since it was sent: its path only', changed.sounds.length === 0 && !changed.kinds.includes('localImage') && changed.text.includes(`- \`${photo}\``), changed)

  const queue = await rig.tool('reader', 'orgtree_project', { action: 'create', name: 'voices', index: 0, settings: { mail_queue: 'round_robin' } })
  const listens = await rig.tool('reader', 'orgtree_watchdog', { action: 'create', name: 'voices', kind: 'fair_queue', target: 'voices' })
  const job = await rig.tool('reader', 'orgtree_message', { metadata: { to: 'voices', attachments: [put('_shared', 'job.m4a', m4a(5))] }, body: 'THROUGH a project' })
  p.check('a project takes the recording', queue.ok && listens.ok && job.ok, [queue.text, listens.text, job.text])
  const handed = await given('reader', 'turn/start', 'THROUGH a project')
  await idle('reader')
  p.check("mail handed on by a project's queue brings it along", handed.sounds.length === 1, handed)
  p.check('no turn of the reader failed', errors('reader').length === 0, errors('reader'))

  p.keep(rig, { agents: ['hears', 'deaf', 'opener', 'midway', 'reader'], grep: /refused recording|ERROR/ })
  return p.summary()
}
