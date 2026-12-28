// Proof: OpenCode text over ACP shows once while it is written and is saved once per block, in order with
// the tools around it; identical answers all stay; interrupted text is partial; a refused save loses nothing.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/opencode-no-double-text.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'
import { setup as keysSetup } from './openrouter-keys.mjs'
import { makeStreamTracker, openOrgWs } from './agy-acp-no-double-text.mjs'
import { refuseSaves } from './agy-acp-save-fails.mjs'

export async function setup() { return { ...(await keysSetup()), name: 'opencode-no-double-text' } }

const say = (text, delayMs = 60) => text.match(/[\s\S]{1,10}/g).map(t => ({ text: t, delayMs }))
const tool = (id, done = false) => ({ kind: 'tool', id, done, delayMs: 60 })

export default async function (rig) {
  const p = new Proof('opencode-no-double-text')
  await rig.waitFor(async () => (await rig.api('GET', '/api/harnesses')).harnesses?.find(h => h.id === 'opencode')?.installed,
    { what: 'ACP entrypoint discovery', timeout: 30000 })
  await rig.api('PUT', '/api/openrouter/keys/openrouter-1', { harness: 'opencode' })
  await rig.op({ op: 'hire', name: 'acp', parent: 'boss', tier: 'or-rig-fake-model', grant: 1, title: 'ACP fixture' })
  await rig.userMail('acp', 'First turn')
  await rig.waitTurns('acp', 1, { timeout: SEED_SETTLE_TIMEOUT })
  const { id } = rig.agentRow('acp')
  const scratch = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id=${id}`).scratch_dir
  const chat = () => rig.api('GET', `/api/orgs/${rig.org}/nodes/acp/chat?last=50`)
  let from = 0
  const rows = () => rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${id} AND seq > ${from} ORDER BY seq`)
  const texts = () => rows().filter(r => r.body.role === 'assistant' && (r.body.text ?? '').length > 0)
  const chip = name => rows().find(r => (r.body.tools ?? []).some(t => t.id === name))
  const brief = () => rows().map(r => [Number(r.seq), r.body.role, r.body.assistant_state ?? null, String(r.body.text ?? '').slice(0, 50),
    (r.body.thinking ?? '').slice(0, 20), (r.body.tools ?? []).map(t => `${t.id} ${t.ended_at ? 'done' : 'open'}`).join()])

  const tracker = makeStreamTracker()
  const ws = await openOrgWs(rig, ['acp'], tracker.onFrame)
  const state = tracker.stateOf('acp')
  /** Start a turn on this script; the caller looks at it while it runs, then waits for its end. */
  const start = async stream => {
    from = Number(rig.one(`SELECT coalesce(max(seq), 0) AS n FROM ot.convo WHERE agent_id = ${id}`).n)
    fs.writeFileSync(path.join(scratch, 'acp-fixture.json'), JSON.stringify({ stream }))
    state.seenText = ''; state.overlaps = []; state.textRowCommits.clear()
    tracker.beginTurn('acp')
    const n = rig.turns('acp').length
    await rig.userMail('acp', 'Next turn')
    return async () => {
      try { return (await rig.waitTurns('acp', n + 1, { timeout: 25000 })).at(-1) } catch (e) { return { error: `the turn stayed open: ${e.message}` } }
    }
  }
  const seen = text => rig.waitFor(() => state.seenText.includes(text), { what: `live text ${text}`, timeout: 20000, every: 20 })
  try {
    // ---- writing, with a tool that ends in the middle of the next text ----
    let end = await start([{ kind: 'thinking', text: 'A thought.', delayMs: 60 }, ...say('Before the tool, some text.'), tool('t1'),
      ...say('After the tool, '), tool('t1', true), ...say('still one text.', 120)])
    await seen('Before the tool')
    const mid = await chat()
    const drafts = (mid.transient ?? []).filter(r => r.kind === 'draft'), saved = (mid.messages ?? []).filter(m => (m.text ?? '').includes('Before'))
    p.check('while it is written, the text is there once: live, not saved yet', drafts.length === 1 && drafts[0].text.includes('Before') && saved.length === 0,
      { drafts, saved: saved.length })
    let t = await end()
    await rig.waitFor(() => state.draft === '', { what: 'the frame that clears the live text', timeout: 5000, every: 20 }).catch(() => {})
    p.check('no piece ever shows live next to its own saved row, and each row is written once',
      !t.error && state.overlaps.length === 0 && tracker.rewrittenTextRows('acp').length === 0 && state.draft === '',
      { error: t.error, overlaps: state.overlaps.length, rewritten: tracker.rewrittenTextRows('acp'), draft: state.draft })
    let r = texts()
    const thought = rows().find(x => x.body.thinking === 'A thought.')
    p.check('thought, text, tool and next text are saved in that order, and a tool ending mid-sentence does not cut the text',
      r.length === 2 && r[0].body.text === 'Before the tool, some text.' && r[1].body.text === 'After the tool, still one text.' && !!thought && !!chip('t1')
      && Number(thought.seq) < Number(r[0].seq) && Number(r[0].seq) < Number(chip('t1').seq) && Number(chip('t1').seq) < Number(r[1].seq)
      && r.every(x => !x.body.assistant_state) && !!chip('t1').body.tools[0].ended_at, brief())

    // ---- the same answer twice in a turn and again in the next one ----
    const ids = []
    end = await start([...say('Same answer.'), tool('t2'), tool('t2', true), ...say('Same answer.')])
    t = await end()
    ids.push(...texts().map(x => x.body.assistant_id))
    end = await start(say('Same answer.'))
    const t2 = await end()
    ids.push(...texts().map(x => x.body.assistant_id))
    const shown = ((await chat()).messages ?? []).filter(m => m.text === 'Same answer.').length
    p.check('three identical answers all stay, each under an ID of its own', !t.error && !t2.error && ids.length === 3 && new Set(ids).size === 3 && shown === 3, { ids, shown })

    // ---- interrupted ----
    end = await start([...say('Halfway through'), ...Array.from({ length: 30 }, () => ({ text: '.', delayMs: 1000 }))])
    await seen('through')
    await rig.api('POST', `/api/orgs/${rig.org}/nodes/acp/interrupt`, {})
    t = await end()
    r = texts()
    p.check('interrupted text is saved once, as partial', r.length === 1 && r[0].body.text.startsWith('Halfway through')
      && r[0].body.assistant_state === 'partial' && r[0].body.interrupted === true && state.overlaps.length === 0, { error: t.error, rows: brief() })

    // ---- refused saves ----
    refuseSaves(rig, [id])
    end = await start([...say('Before SAVEFAIL2 text.'), tool('t3'), tool('t3', true), ...say('After it.')])
    t = await end()
    r = texts()
    p.check('text refused twice is saved once and whole, the tool call and the end of the turn still happen',
      !t.error && r.length === 2 && r.some(x => x.body.text === 'Before SAVEFAIL2 text.') && r.some(x => x.body.text === 'After it.')
      && r.every(x => !x.body.assistant_state) && !!chip('t3')?.body.tools[0].ended_at, { error: t.error, rows: brief() })
  } finally { await ws.close() }
  p.keep(rig, { agents: ['acp'], grep: /ACP|OpenCode|acp|saved/ })
  return p.summary()
}
