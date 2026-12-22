// Proof: a file received through a mail hub plays and shows by the name it was sent
// under. A loopback fake hub serves generated files (silent recordings, a test
// picture); the engine downloads them its real way (uploads/<org>/@org-inbox/<id>/<n>.part)
// and the real file route answers for them. With a renderer bundle, the players are
// opened in the agent's transcript and its Inbox tab. (The org mailbox lists files by name only.) The agent's own turn gets the picture as a picture.
// The org's slug is `rig`, because the rig's hub-mail route stores for an org of that name.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/received-media.mjs [--ui <bundle>] [--ffmpeg <exe>]
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { Proof } from '../proof.mjs'
import { runDesktop } from '../desktop.mjs'

const SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90"><rect width="160" height="90" fill="#2a7"/></svg>'
const MEDIA = {
  'voice-note-1797931311126.m4a': ['audio/mp4', '-c:a', 'aac'], 'note.mp3': ['audio/mpeg', '-c:a', 'libmp3lame'],
  'note.wav': ['audio/wav'], 'note.ogg': ['audio/ogg', '-c:a', 'libopus'], 'note.aac': ['audio/aac', '-c:a', 'aac'],
  'note.flac': ['audio/flac'],
}
const VIDEO = { 'clip.mp4': ['video/mp4', '-c:v', 'libx264', '-pix_fmt', 'yuv420p'], 'clip.webm': ['video/webm', '-c:v', 'libvpx'] }

export async function setup() {
  return { fixture: { org: { name: 'Rig' }, agents: [{ name: 'rhea', tier: 'luna', grant: 4 }],
    scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig, { flags }) {
  const proof = new Proof('received-media')
  const made = path.join(proof.dir, 'files'); fs.mkdirSync(made, { recursive: true })
  const run = (name, args) => {
    const r = spawnSync(typeof flags.ffmpeg === 'string' ? flags.ffmpeg : 'ffmpeg', ['-v', 'error', '-y', ...args, path.join(made, name)], { encoding: 'utf8', windowsHide: true })
    if (r.status !== 0) throw new Error(`ffmpeg ${name}: ${r.stderr || r.error}`)
  }
  for (const [name, [, ...codec]] of Object.entries(MEDIA)) run(name, ['-f', 'lavfi', '-i', 'anullsrc=r=48000:cl=mono', '-t', '2', ...codec])
  for (const [name, [, ...codec]] of Object.entries(VIDEO)) run(name, ['-f', 'lavfi', '-i', 'testsrc=size=320x180:rate=10', '-t', '2', ...codec])
  run('picture.png', ['-f', 'lavfi', '-i', 'testsrc=size=160x90', '-frames:v', '1'])
  fs.writeFileSync(path.join(made, 'drawing.svg'), SVG)
  fs.writeFileSync(path.join(made, 'page.html'), '<script>document.title="ran"</script>')
  fs.writeFileSync(path.join(made, 'paper.pdf'), '%PDF-1.4\n%%EOF\n')
  const names = [...Object.keys(MEDIA), ...Object.keys(VIDEO), 'picture.png', 'drawing.svg', 'page.html', 'paper.pdf']
  const bytes = Object.fromEntries(names.map(n => [n, fs.readFileSync(path.join(made, n))]))

  const server = http.createServer((req, res) => {
    const file = bytes[names[Number(/\/api\/attachments\/f(\d+)$/.exec(req.url ?? '')?.[1])]]
    if (!file) { res.writeHead(404).end(); return }
    res.writeHead(200, { 'content-length': file.length, etag: '"synthetic"' }).end(file)
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  const call = args => rig.api('POST', '/api/rig/hub-mail', { org: rig.org, op: 'transfer', address: `http://127.0.0.1:${server.address().port}`, ...args })
  const get = (file, query = '', headers = {}) => fetch(`${rig.url}/api/orgs/${rig.org}/nodes/rhea/file?path=${encodeURIComponent(file)}${query}`,
    { headers: { 'X-Orgtree-Desktop-Token': rig.token, ...headers } })
  try {
    await call({ action: 'receive', message: { id: 'received-media', from: 'peer.rig', body: 'Files from the hub', sent_at: new Date().toISOString(),
      attachments: names.map((name, i) => ({ id: `f${i}`, name, bytes: bytes[name].length })) } })
    await call({ action: 'workers' })
    const row = await rig.waitFor(() => rig.one("SELECT attachments FROM ot.org_inbox WHERE net_id='received-media' AND dir='in'"), { what: 'the message to arrive', timeout: 60000 })
    const files = typeof row.attachments === 'string' ? JSON.parse(row.attachments) : row.attachments
    const at = name => files.find(f => f.name === name).path
    proof.check('every file is kept as <n>.part under the org inbox', files.length === names.length && files.every((f, i) => /@org-inbox[\\/][^\\/]+[\\/]\d+\.part$/.test(f.path) && f.name === names[i]), files)

    for (const [name, [mime]] of Object.entries({ ...MEDIA, ...VIDEO })) {
      const whole = await get(at(name), '&media=true'), body = Buffer.from(await whole.arrayBuffer())
      const part = await get(at(name), '&media=true', { Range: 'bytes=2-9' }), eight = Buffer.from(await part.arrayBuffer())
      proof.check(`${name} plays as ${mime}, whole and by range`, whole.status === 200 && whole.headers.get('content-type') === mime && body.equals(bytes[name])
        && whole.headers.get('x-content-type-options') === 'nosniff' && part.status === 206 && eight.equals(bytes[name].subarray(2, 10))
        && part.headers.get('content-range') === `bytes 2-9/${bytes[name].length}`, { status: whole.status, type: whole.headers.get('content-type'), range: part.status })
    }
    for (const name of ['page.html', 'paper.pdf', 'picture.png', 'drawing.svg']) proof.check(`${name} is never served as media`, (await get(at(name), '&media=true')).status === 415)
    proof.check('the page cannot name the format', (await get(at('page.html'), '&media=true&name=x.mp4&type=video/mp4')).status === 415)
    for (const [name, mime] of [['picture.png', 'image/png'], ['drawing.svg', 'image/svg+xml'], ['page.html', 'application/octet-stream'], ['paper.pdf', 'application/octet-stream'], ['note.mp3', 'application/octet-stream']]) {
      const r = await get(at(name)), h = r.headers
      proof.check(`${name} downloads under its own name as ${mime}`, r.status === 200 && h.get('content-type') === mime && (h.get('content-disposition') ?? '').includes(`filename="${name}"`)
        && Buffer.from(await r.arrayBuffer()).equals(bytes[name]), { type: h.get('content-type'), disposition: h.get('content-disposition') })
    }
    proof.check('an SVG opened by itself is sandboxed', /sandbox/.test((await get(at('drawing.svg'))).headers.get('content-security-policy') ?? ''))
    const voice = 'voice-note-1797931311126.m4a'
    await rig.api('POST', `/api/orgs/${rig.org}/settings`, { org_inbox_enabled: false })
    proof.check('with the org inbox off, a received recording is refused as before', (await get(at(voice), '&media=true')).status === 403)
    await rig.api('POST', `/api/orgs/${rig.org}/settings`, { org_inbox_enabled: true })

    const turn = await rig.waitFor(() => rig.fakeLog('rhea').filter(l => l.line?.method === 'turn/start').map(l => ({ prompt: l.line.params.input.map(x => x.text ?? '').join(' '), images: l.line.params.input.filter(x => x.type === 'localImage').map(x => x.path) })).find(t => t.prompt.includes('Files from the hub')), { what: 'the turn with the files', timeout: 60000 }).catch(e => { proof.note(e.message); return null })
    proof.check('the picture is in the turn as a picture, and no other file is', turn?.images?.length === 1 && turn.images[0] === at('picture.png'), turn?.images)
    proof.check('the message says what each file was sent as', names.every(n => turn?.prompt.includes(`sent as ${n}`)), turn?.prompt?.match(/\[ATTACHED FILE[^\]]*\]/g))

    if (rig.run.ui) {
      await rig.waitFor(() => rig.one("SELECT 1 AS yes FROM ot.mail WHERE net_id='received-media' AND state='delivered'"), { what: 'the message in the agent\'s transcript', timeout: 60000 }).catch(e => proof.note(e.message))
      const ui = await runDesktop(rig, path.join(path.dirname(fileURLToPath(import.meta.url)), '../desktop/received-media.cjs'),
        { out: path.join(proof.dir, 'desktop'), preset: 'tall', timeout: 120000, args: { voice, media: [...Object.keys(MEDIA), ...Object.keys(VIDEO)], pictures: ['picture.png', 'drawing.svg'] } })
      proof.file('desktop-result.json', ui)
      proof.check('the transcript and the Inbox tab show working players and pictures', ui.ok, ui.error ?? ui.value)
    }

    // a message that gave up its hub ID to a verified copy loses its download record; its mail still names the file
    rig.exec("DELETE FROM ot.net_incoming WHERE net_id='received-media'")
    const kept = await get(at(voice), '&media=true')
    proof.check('a received recording without its download record still plays', kept.status === 200 && kept.headers.get('content-type') === 'audio/mp4', kept.status)
    proof.keep(rig, { agents: ['rhea'], grep: /ERROR/ })
    return proof.summary()
  } finally { server.closeAllConnections(); await new Promise(resolve => server.close(resolve)) }
}
