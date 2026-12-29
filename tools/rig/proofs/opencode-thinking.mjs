// Proof: the thinking level of an agent on a model of the user's own server, through the real engine and a real
// OpenCode (user 2026-12-27 mc50afa1b4a2a). The server is a loopback stand-in that records each request; no model, no
// account. See docs/rust-engine/opencode-thinking.md.
//   node tools/rig/rig.mjs run tools/rig/proofs/opencode-thinking.mjs --real-opencode <opencode.exe>
import fs from 'node:fs'
import http from 'node:http'

import { Proof } from '../proof.mjs'

const OFF = 'Thinking is set to Off, but this model still thinks.'
const REFUSED = 'The server refused the thinking level'

/** An OpenAI-compatible server: records what it gets, refuses Max, and can think although it was told not to. */
async function startServer() {
  const seen = []
  const mode = { think: false }
  const server = http.createServer(async (req, res) => {
    const chunks = []
    for await (const c of req) chunks.push(c)
    if (req.method === 'GET') {
      res.writeHead(200, { 'content-type': 'application/json' })
      return res.end(JSON.stringify({ data: [{ id: 'thinker', context_length: 131072 }, { id: 'other', context_length: 131072 }] }))
    }
    const { messages, tools, ...rest } = JSON.parse(Buffer.concat(chunks).toString())
    if (tools?.length) seen.push({ ...rest, text: JSON.stringify(messages) })
    if (rest.reasoning_effort === 'max') {
      res.writeHead(400, { 'content-type': 'application/json' })
      return res.end(JSON.stringify({ error: { message: "reasoning_effort: Input should be 'low' or 'high' SERVER_TEXT_CANARY", type: 'BadRequestError', code: 400 } }))
    }
    const say = (delta, finish_reason = null) => ({ id: 'x', object: 'chat.completion.chunk', model: rest.model, choices: [{ index: 0, delta, finish_reason }] })
    const frames = [...(mode.think ? [say({ role: 'assistant', reasoning_content: 'still thinking' })] : []),
      say({ role: 'assistant', content: 'Done.' }), say({}, 'stop'),
      { id: 'x', object: 'chat.completion.chunk', model: rest.model, choices: [], usage: { prompt_tokens: 10, completion_tokens: 2, total_tokens: 12 } }]
    res.writeHead(200, { 'content-type': 'text/event-stream' })
    res.end(frames.map(f => `data: ${JSON.stringify(f)}\n\n`).join('') + 'data: [DONE]\n\n')
  })
  await new Promise(r => server.listen(0, '127.0.0.1', r))
  return { url: `http://127.0.0.1:${server.address().port}`, seen, mode, stop: () => { server.closeAllConnections(); server.close() } }
}

export async function setup(flags) {
  if (typeof flags['real-opencode'] !== 'string') throw Error('explicit --real-opencode required')
  return { name: 'opencode-thinking', fixture: { org: { name: 'Own server thinking' }, agents: [{ name: 'boss', tier: 'haiku', grant: 40 }] } }
}

export default async function (rig) {
  const p = new Proof('opencode-thinking')
  const llm = await startServer()
  try {
    rig.scenario({ default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] } })
    await rig.waitFor(async () => (await rig.api('GET', '/api/harnesses')).harnesses?.find(h => h.id === 'opencode')?.installed, { what: 'OpenCode discovery' })
    const add = async (label, harness, models) => Object.values((await rig.api('POST', '/api/langservers', {
      preset: 'custom', address: llm.url, base_path: 'v1', harness, label, models: models.map(id => ({ id, context: 131072 })) })).server.models).map(m => m.tier)
    const [thinker, other] = (await add('Mine', 'opencode', ['thinker', 'other'])).sort((a, b) => Number(b.endsWith('thinker')) - Number(a.endsWith('thinker')))
    // the org's own default must never reach these agents
    await rig.api('POST', `/api/orgs/${rig.org}/settings`, { default_effort: 'low' })
    const node = name => `/api/orgs/${rig.org}/nodes/${name}`
    const save = (name, body) => rig.api('POST', `${node(name)}/scope`, body).then(r => ({ ok: true, r }), e => ({ ok: false, e: String(e) }))
    const turn = async (name, text) => {
      const n = rig.turns(name).filter(t => t.ended_at).length, from = llm.seen.length
      await rig.userMail(name, text)
      await rig.waitTurns(name, n + 1)
      const sent = llm.seen.slice(from).find(s => s.text.includes(text))
      return { sent: sent && Object.fromEntries(['reasoning_effort', 'chat_template_kwargs', 'reasoning'].filter(k => k in sent).map(k => [k, sent[k]])),
        error: rig.turns(name).at(-1).error }
    }
    const chat = async name => JSON.stringify(await rig.api('GET', `${node(name)}/chat`))
    const count = (text, what) => text.split(what).length - 1
    const levels = async () => (await rig.api('GET', `/api/orgs/${rig.org}/staffing-options`)).tiers?.find(t => t.tier === thinker)?.efforts
    p.check('the hire form is offered the seven levels', JSON.stringify(await levels()) === JSON.stringify(['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']), await levels())

    await rig.op({ op: 'hire', name: 'quiet', parent: 'boss', tier: thinker, grant: 0, charter: 'Answer.' })
    let r = await turn('quiet', 'NOTHING_PICKED')
    p.check('no level picked: nothing is sent, not even the org default', r.sent && Object.keys(r.sent).length === 0 && !r.error, r)

    const high = await save('quiet', { effort: 'high' })
    r = await turn('quiet', 'HIGH_PICKED')
    p.check('High reaches the server', high.ok && r.sent?.reasoning_effort === 'high' && !('chat_template_kwargs' in r.sent) && !r.error, { high, r })

    // the model's entry in the launch settings names no reasoning capability and no variants: OpenCode must not care
    const own = []
    for (const level of ['minimal', 'low', 'medium', 'xhigh']) {
      await save('quiet', { effort: level })
      own.push((await turn('quiet', `LEVEL_${level}`)).sent?.reasoning_effort ?? null)
    }
    p.check('Minimal to Extra high reach the server under their own names', own.join() === 'minimal,low,medium,xhigh', own)

    const off = await save('quiet', { effort: 'none' })
    r = await turn('quiet', 'OFF_PICKED')
    p.check('Off sends none and the two template switches', off.ok && r.sent?.reasoning_effort === 'none'
      && r.sent.chat_template_kwargs?.enable_thinking === false && r.sent.chat_template_kwargs?.thinking === false && !r.error, { off, r })
    p.check('a server that obeys gives no hint', count(await chat('quiet'), OFF) === 0)
    llm.mode.think = true
    await turn('quiet', 'OFF_IGNORED_1')
    await turn('quiet', 'OFF_IGNORED_2')
    p.check('a server that still thinks: the chat says so once', count(await chat('quiet'), OFF) === 1, count(await chat('quiet'), OFF))
    await save('quiet', { effort: 'low' })
    await turn('quiet', 'LOW_BETWEEN')
    await save('quiet', { effort: 'none' })
    await turn('quiet', 'OFF_AGAIN')
    p.check('and once more after Off is picked again', count(await chat('quiet'), OFF) === 2, count(await chat('quiet'), OFF))
    llm.mode.think = false

    await save('quiet', { effort: 'max' })
    r = await turn('quiet', 'MAX_REFUSED')
    p.check('a refused level is named in the chat, without the server\'s own words', String(r.error).includes(`${REFUSED} "max".`)
      && (await chat('quiet')).includes(REFUSED) && !(await chat('quiet')).includes('SERVER_TEXT_CANARY'), r)
    const cleared = await save('quiet', { effort: '' })
    r = await turn('quiet', 'CLEARED')
    p.check('back to nothing sent, the agent works again', cleared.ok && r.sent && Object.keys(r.sent).length === 0 && !r.error, { cleared, r })
    p.check('a level its server is not offered is refused', !(await save('quiet', { effort: 'persistent' })).ok)

    // a level left over from another model
    await rig.op({ op: 'hire', name: 'mover', parent: 'boss', tier: 'haiku', grant: 0, effort: 'high', charter: 'Answer.' })
    await rig.waitFor(() => rig.turns('mover').every(t => t.ended_at), { what: 'mover idle' })
    const moved = await rig.op({ op: 'switch_model', node: 'mover', tier: thinker })
    r = await turn('mover', 'MOVED_HERE')
    const stored = name => rig.one(`SELECT scope->>'effort' AS effort FROM ot.agents WHERE id = ${rig.agentRow(name).id}`)?.effort ?? null
    p.check('a move to an own-server model clears the old level', r.sent && Object.keys(r.sent).length === 0 && stored('mover') === null, { moved, r })
    await save('mover', { effort: 'medium' })
    await rig.op({ op: 'switch_model', node: 'mover', tier: other })
    r = await turn('mover', 'MOVED_ON')
    p.check('so does a move to another own-server model', r.sent && Object.keys(r.sent).length === 0, r)

    // a level picked while the move waits for a running turn is meant for the new model
    rig.scenario({ default: { turns: [{ match: ['SLOW_TURN'], steps: [{ sleep_ms: 9000 }, { text: 'OK.' }] }, { name: 'default', steps: [{ text: 'OK.' }] }] } })
    for (const [name, pick] of [['later', 'none'], ['stale', null]]) {
      await rig.op({ op: 'hire', name, parent: 'boss', tier: 'haiku', grant: 0, effort: 'high', charter: 'Answer.' })
      await rig.waitFor(() => rig.turns(name).every(t => t.ended_at), { what: `${name} idle` })
      await rig.userMail(name, 'SLOW_TURN')
      await rig.waitFor(() => rig.turns(name).some(t => !t.ended_at), { what: `${name} busy`, every: 100 })
      const queued = await rig.op({ op: 'switch_model', node: name, tier: thinker })
      if (pick) await save(name, { effort: pick })
      await rig.waitFor(() => rig.turns(name).every(t => t.ended_at), { what: `${name} idle again` })
      r = await turn(name, `QUEUED_${name}`)
      p.check(pick ? 'a level picked while the move is queued is kept' : 'without one, the queued move clears the old level',
        queued.queued === true && (r.sent?.reasoning_effort ?? null) === pick, { queued, r })
    }

    // the same server on another harness takes no level
    const before = await rig.api('GET', '/api/langservers').then(d => new Set(d.servers.map(s => s.id)))
    const [claude] = await add('Mine on Claude Code', 'claude-code', ['thinker'])
    const claudeServer = (await rig.api('GET', '/api/langservers')).servers.find(s => !before.has(s.id)).id
    await rig.op({ op: 'hire', name: 'plain', parent: 'boss', tier: claude, grant: 0, charter: 'Answer.' })
    const no = await save('plain', { effort: 'high' })
    p.check('on Claude Code a level is refused, with the reason', !no.ok && no.e.includes('only with OpenCode'), no)
    // the server moves to OpenCode: the tree says so at once, and a level can be picked before the next turn
    const next = async name => {
      const tree = await rig.api('GET', `/api/orgs/${rig.org}`)
      const find = n => n?.id === name ? n : (n?.children ?? []).map(find).find(Boolean)
      return (tree.roots ?? []).map(find).find(Boolean)?.next_harness
    }
    const was = await rig.waitFor(() => next('plain'), { what: 'the tree to show the new agent', timeout: 15000 })
    await rig.api('PATCH', `/api/langservers/${claudeServer}`, { harness: 'opencode', base_path: 'v1' })
    const now = await rig.waitFor(async () => await next('plain') === 'opencode' ? 'opencode' : null, { what: 'the tree to show the new harness', timeout: 15000 }).catch(e => String(e))
    const early = await save('plain', { effort: 'low' })
    p.check('a server moved to OpenCode shows on its agents at once, and takes a level', was === 'claude-code' && now === 'opencode' && early.ok, { was, now, early })
    await save('plain', { effort: '' })
    await rig.api('PATCH', `/api/langservers/${claudeServer}`, { harness: 'claude-code', base_path: 'v1' })
    const seen = await rig.tool('boss', 'orgtree_state_inspect', { nodes: ['quiet', 'plain', 'mover'] })
    p.check('orgtree_state_inspect says nothing is sent', /"source":\s*"nothing sent"/.test(seen.text) && /"source":\s*"unsupported"/.test(seen.text), seen.text.slice(0, 600))
    // the update: a level an own-server agent still carries was never sent, and is cleared once
    await rig.op({ op: 'hire', name: 'keeps', parent: 'boss', tier: 'haiku', grant: 0, effort: 'high', charter: 'Answer.' })
    rig.exec(`UPDATE ot.agents SET scope = scope || '{"effort":"high"}' WHERE id = ${rig.agentRow('quiet').id}`)
    rig.exec(fs.readFileSync(new URL('../../../engine/rs/orgtree-engine/migrations/0121_own_server_effort.sql', import.meta.url), 'utf8'))
    p.check('the update clears a leftover level on own-server models only', stored('quiet') === null && stored('keeps') === 'high', [stored('quiet'), stored('keeps')])
    p.keep(rig, { agents: ['quiet', 'mover'], grep: /OpenCode|thinking/ })
  } catch (e) {
    p.check('ran to the end', false, String(e.stack || e).slice(0, 1500))
  } finally {
    llm.stop()
  }
  return p.summary()
}
