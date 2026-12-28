// Proof: Antigravity ACP streamed text never doubles alongside its saved row
// while writing, across tool calls, mid-turn steering, session resume/reset,
// interrupts, leading blank lines, or shared thought/text messageIds, while
// genuine identical answers stay visible with distinct assistant_ids.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-no-double-text.mjs

import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['flow', 'steer', 'resumed', 'cancel', 'edge']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP no-double-text proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

/** Track desktop `convo.ts` live-draft vs committed-row state over real WS frames. */
export function makeStreamTracker() {
  const byNode = new Map()
  const stateOf = node => {
    let s = byNode.get(node)
    if (!s) {
      s = { draft: '', seenText: '', rows: new Map(), frames: [], overlaps: [], textRowCommits: new Map(), lastCommittedText: null }
      byNode.set(node, s)
    }
    return s
  }
  const beginTurn = node => {
    const s = stateOf(node)
    s.lastCommittedText = null
  }
  const onFrame = frame => {
    if (frame?.type !== 'node_stream' || !frame.node) return
    const s = stateOf(frame.node)
    s.frames.push(frame)
    if (Array.isArray(frame.convo_rows)) {
      for (const r of frame.convo_rows) {
        if (r?.row_id) {
          s.rows.set(r.row_id, r)
          if (frame.kind === 'text' && r.role === 'assistant' && typeof r.text === 'string' && r.text.length > 0) {
            s.textRowCommits.set(r.row_id, (s.textRowCommits.get(r.row_id) ?? 0) + 1)
            s.lastCommittedText = { row_id: r.row_id, seq: r.seq, text: r.text }
          }
        }
      }
      if (frame.draft_clear) s.draft = ''
      if (['tool', 'thought', 'steered'].includes(frame.kind)) {
        s.lastCommittedText = null
      }
    }
    if (frame.kind === 'thinking_start') {
      s.lastCommittedText = null
    }
    if (frame.kind === 'delta' && typeof frame.text === 'string') {
      s.draft += frame.text
      s.seenText += frame.text
      // Detect the exact bug: a just-committed saved row already holds this
      // streamed chunk while live draft ALSO displays it (ab71081 emitted
      // `text(convo_rows)` immediately followed by `delta` on every chunk).
      if (s.lastCommittedText && frame.text.trim().length > 0 && s.lastCommittedText.text.includes(frame.text)) {
        s.overlaps.push({
          draft: s.draft.slice(0, 120),
          chunk: frame.text.slice(0, 80),
          savedSeq: s.lastCommittedText.seq,
          savedText: s.lastCommittedText.text.slice(0, 120),
        })
      }
    }
  }
  const rewrittenTextRows = node =>
    [...stateOf(node).textRowCommits.entries()].filter(([, count]) => count > 1)
  return { stateOf, beginTurn, onFrame, rewrittenTextRows }
}

/** Loopback WS proxy injecting the rig desktop token (same pattern as hire-retire-cost.mjs). */
export async function openOrgWs(rig, agents, onFrame) {
  const proxy = http.createServer()
  const connections = new Set()
  proxy.on('upgrade', (req, socket, head) => {
    connections.add(socket)
    socket.on('close', () => connections.delete(socket))
    const upstream = http.request(new URL(`/api/orgs/${rig.org}/ws`, rig.url), {
      headers: { ...req.headers, 'X-Orgtree-Desktop-Token': rig.token },
    })
    upstream.on('upgrade', (res, peer, extra) => {
      connections.add(peer)
      peer.on('close', () => connections.delete(peer))
      socket.write(`HTTP/1.1 101 Switching Protocols\r\n${Object.entries(res.headers).map(([k, v]) => `${k}: ${v}`).join('\r\n')}\r\n\r\n`)
      if (extra.length) socket.write(extra)
      if (head.length) peer.write(head)
      socket.pipe(peer)
      peer.pipe(socket)
      socket.on('close', () => peer.destroy())
      peer.on('error', () => socket.destroy())
    })
    upstream.on('error', () => socket.destroy())
    upstream.on('response', () => socket.destroy())
    upstream.end()
  })
  await new Promise(resolve => proxy.listen(0, '127.0.0.1', resolve))
  const ws = new WebSocket(`ws://127.0.0.1:${proxy.address().port}/`)
  ws.addEventListener('message', e => {
    try { onFrame(JSON.parse(e.data)) } catch {}
  })
  await new Promise((resolve, reject) => {
    const t = setTimeout(() => reject(new Error('ws open timeout')), 10000)
    ws.addEventListener('open', () => { clearTimeout(t); resolve() }, { once: true })
    ws.addEventListener('error', () => { clearTimeout(t); reject(new Error('ws error')) }, { once: true })
  })
  ws.send(JSON.stringify({ type: 'watch', agents }))
  // Give the engine one tick to register the watch room membership.
  await new Promise(r => setTimeout(r, 150))
  return {
    close: async () => {
      try { ws.close() } catch {}
      for (const s of connections) s.destroy()
      await new Promise(resolve => proxy.close(resolve))
    },
  }
}

export default async function (rig) {
  const p = new Proof('agy-acp-no-double-text')
  const tracker = makeStreamTracker()

  rig.scenario({
    agents: {
      flow: {
        turns: [{
          name: 'flow-turn',
          match: 'FLOW-START',
          once: true,
          steps: [
            { text: '\n\nFLOW_BEFORE_TOOL: inspecting the files now.', message_id: 'step-1', chunk: 12, delay_ms: 80 },
            { sleep_ms: 450 },
            { tool: 'run_command', id: 'flow-call-1', args: { CommandLine: 'dir' }, run_ms: 250, result: 'file.txt' },
            { text: '\n\nFLOW_AFTER_TOOL: reviewed file.txt cleanly.', message_id: 'step-2', chunk: 12, delay_ms: 60 },
            { thought: 'Thinking before the final summary.', message_id: 'step-3', chunk: 12 },
            { text: '\n\nFLOW_FINAL_ANSWER: all checks are complete.  \n', message_id: 'step-4', chunk: 12, delay_ms: 80 },
            { sleep_ms: 450 },
          ],
        }],
      },
      steer: {
        turns: [
          {
            name: 'steer-start',
            match: 'STEER-START',
            once: true,
            steps: [
              { text: 'STEER_PRE_TEXT: working on initial plan.', message_id: 'step-1', chunk: 14, delay_ms: 40 },
              { wait_steer_ms: 15000 },
            ],
          },
          {
            name: 'steer-mid',
            match: 'STEER-MID',
            steps: [
              { text: '\n\nSTEER_POST_TEXT: switched to mid-turn objective.', message_id: 'step-2', chunk: 14, delay_ms: 40 },
            ],
          },
        ],
      },
      resumed: {
        turns: [
          { name: 'r1', match: 'RES-TURN-1', once: true, steps: [{ text: 'IDENTICAL_REAL_ANSWER', message_id: 'step-1', chunk: 8, delay_ms: 20 }] },
          { name: 'r2', match: 'RES-TURN-2', once: true, steps: [{ text: 'IDENTICAL_REAL_ANSWER', message_id: 'step-1', chunk: 8, delay_ms: 20 }] },
          { name: 'r3', match: 'RES-TURN-3', once: true, steps: [{ text: 'IDENTICAL_REAL_ANSWER', message_id: 'step-1', chunk: 8, delay_ms: 20 }] },
        ],
      },
      cancel: {
        turns: [{
          name: 'cancel-turn',
          match: 'CANCEL-START',
          once: true,
          steps: [
            { text: 'CANCEL_PARTIAL_TEXT: halfway through writing', message_id: 'step-1', chunk: 12, delay_ms: 30 },
            { sleep_ms: 30000 },
            { text: 'NEVER_AFTER_CANCEL', message_id: 'step-2' },
          ],
        }],
      },
      edge: {
        turns: [{
          name: 'edge-turn',
          match: 'EDGE-START',
          once: true,
          steps: [
            { thought: 'Shared step-28 thought text.', message_id: 'step-28', chunk: 10 },
            { text: 'SAME_TURN_DUP_TEXT', message_id: 'step-28', chunk: 10, delay_ms: 20 },
            { text: '\n\n   \n', message_id: 'step-29', chunk: 3 },
            { tool: 'run_command', id: 'edge-call-1', args: { CommandLine: 'echo edge' }, result: 'edge' },
            { text: 'SAME_TURN_DUP_TEXT', message_id: 'step-30', chunk: 10, delay_ms: 20 },
          ],
        }],
      },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP no-dup ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a)?.id]))
  const setFixture = (name, obj) => {
    const dir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids[name]}`).scratch_dir
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  const convo = name => rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${ids[name]} ORDER BY seq`)
  const chat = name => rig.api('GET', `/api/orgs/${rig.org}/nodes/${name}/chat?last=50`)

  let ws = await openOrgWs(rig, AGENTS, tracker.onFrame)
  try {
    // ---- 1. flow: before-tool, after-tool, final answer, leading blank lines, live mid-turn GET /chat ----
    await rig.userMail('flow', 'FLOW-START: test full writing lifecycle.')
    await rig.waitFor(() => tracker.stateOf('flow').seenText.includes('FLOW_BEFORE_TOOL'), {
      what: 'flow pre-tool draft streaming', timeout: SEED_SETTLE_TIMEOUT, every: 25,
    })
    const flowMidBefore = await chat('flow')
    const flowMidDraftBefore = (flowMidBefore.transient ?? []).filter(r => r.kind === 'draft')
    const flowMidSavedBefore = (flowMidBefore.messages ?? []).filter(m => (m.text ?? '').includes('FLOW_BEFORE_TOOL'))
    p.check('flow: while streaming before tool, GET /chat shows text in transient draft only and NOT yet in saved messages',
      flowMidBefore.busy === true
      && flowMidDraftBefore.length === 1 && flowMidDraftBefore[0].text.includes('FLOW_BEFORE_TOOL')
      && flowMidSavedBefore.length === 0,
      { busy: flowMidBefore.busy, draft: flowMidDraftBefore, savedCount: flowMidSavedBefore.length })

    await rig.waitFor(() => tracker.stateOf('flow').seenText.includes('FLOW_FINAL_ANSWER'), {
      what: 'flow final answer draft streaming', timeout: SEED_SETTLE_TIMEOUT, every: 25,
    })
    const flowMidFinal = await chat('flow')
    const flowMidDraftFinal = (flowMidFinal.transient ?? []).filter(r => r.kind === 'draft')
    const flowMidSavedFinal = (flowMidFinal.messages ?? []).filter(m => (m.text ?? '').includes('FLOW_FINAL_ANSWER'))
    p.check('flow: while streaming final answer, GET /chat shows text in transient draft only and NOT yet in saved messages',
      flowMidFinal.busy === true
      && flowMidDraftFinal.length === 1 && flowMidDraftFinal[0].text.includes('FLOW_FINAL_ANSWER')
      && flowMidSavedFinal.length === 0,
      { busy: flowMidFinal.busy, draft: flowMidDraftFinal, savedCount: flowMidSavedFinal.length })

    const [f1] = await rig.waitTurns('flow', 1, { timeout: SEED_SETTLE_TIMEOUT })
    await rig.waitFor(() => tracker.stateOf('flow').draft === '', { what: 'flow draft_clear WS frame', timeout: 5000, every: 20 }).catch(() => {})
    const flowRows = convo('flow')
    const flowTexts = flowRows.filter(r => r.body?.role === 'assistant' && typeof r.body?.text === 'string' && r.body.text.length > 0)
    const flowTool = flowRows.find(r => (r.body?.tools ?? []).some(t => t.id === 'flow-call-1'))
    const flowThought = flowRows.find(r => r.body?.role === 'assistant' && typeof r.body?.thinking === 'string' && r.body.thinking.length > 0)
    const flowState = tracker.stateOf('flow')
    const flowAfter = await chat('flow')
    p.check('flow: ZERO saved+draft overlap frames during entire turn, each text row written once, draft cleared on commit, and idle GET /chat has no transient draft',
      !f1.error && flowState.overlaps.length === 0 && tracker.rewrittenTextRows('flow').length === 0 && flowState.draft === ''
      && (flowAfter.transient ?? []).filter(r => r.kind === 'draft').length === 0,
      { error: f1.error, overlaps: flowState.overlaps, rewritten: tracker.rewrittenTextRows('flow'), trailingDraft: flowState.draft, afterTransient: flowAfter.transient })
    p.check('flow: exact 3 saved assistant text rows in strict order (before tool < tool < after tool < thought < final) preserving leading blank lines',
      flowTexts.length === 3 && !!flowTool && !!flowThought
      && flowTexts[0].body.text === '\n\nFLOW_BEFORE_TOOL: inspecting the files now.'
      && flowTexts[1].body.text === '\n\nFLOW_AFTER_TOOL: reviewed file.txt cleanly.'
      && flowTexts[2].body.text === '\n\nFLOW_FINAL_ANSWER: all checks are complete.  \n'
      && flowTexts[0].seq < flowTool.seq && flowTool.seq < flowTexts[1].seq
      && flowTexts[1].seq < flowThought.seq && flowThought.seq < flowTexts[2].seq,
      { texts: flowTexts.map(r => ({ seq: r.seq, id: r.body.assistant_id, text: r.body.text })), toolSeq: flowTool?.seq, thoughtSeq: flowThought?.seq })

    // ---- 2. steer: mid-turn mail commits pre-steer text before steered mail, zero doubling ----
    await rig.userMail('steer', 'STEER-START: begin work before mid-turn mail.')
    await rig.waitFor(() => tracker.stateOf('steer').seenText.includes('initial plan.'), {
      what: 'steer pre-mail draft streaming', timeout: SEED_SETTLE_TIMEOUT, every: 25,
    })
    await rig.userMail('steer', 'STEER-MID: mid-turn course change.')
    const [s1] = await rig.waitTurns('steer', 1, { timeout: SEED_SETTLE_TIMEOUT })
    await rig.waitFor(() => tracker.stateOf('steer').draft === '', { what: 'steer draft_clear WS frame', timeout: 5000, every: 20 }).catch(() => {})
    const steerRows = convo('steer')
    const preSteer = steerRows.filter(r => r.body?.role === 'assistant' && (r.body?.text ?? '').includes('STEER_PRE_TEXT'))
    const midMail = steerRows.filter(r => r.body?.role === 'user' && JSON.stringify(r.body).includes('STEER-MID'))
    const postSteer = steerRows.filter(r => r.body?.role === 'assistant' && (r.body?.text ?? '').includes('STEER_POST_TEXT'))
    const steerState = tracker.stateOf('steer')
    p.check('steer: pre-steer text < steered mail < post-steer text, each saved once with ZERO saved+draft overlap',
      !s1.error && steerState.overlaps.length === 0 && steerState.draft === ''
      && preSteer.length === 1 && midMail.length === 1 && postSteer.length === 1
      && preSteer[0].seq < midMail[0].seq && midMail[0].seq < postSteer[0].seq,
      { error: s1.error, overlaps: steerState.overlaps, trailingDraft: steerState.draft,
        seqs: { pre: preSteer.map(r => r.seq), mail: midMail.map(r => r.seq), post: postSteer.map(r => r.seq) } })

    // ---- 3. cancel: mid-stream interrupt saves partial ONCE and clears live draft ----
    await rig.userMail('cancel', 'CANCEL-START: write then sleep.')
    await rig.waitFor(() => tracker.stateOf('cancel').seenText.includes('CANCEL_PARTIAL_TEXT'), {
      what: 'cancel mid-stream draft', timeout: SEED_SETTLE_TIMEOUT, every: 25,
    })
    const cancelMid = await chat('cancel')
    const cancelMidSaved = (cancelMid.messages ?? []).filter(m => (m.text ?? '').includes('CANCEL_PARTIAL_TEXT'))
    const cancelMidDraft = (cancelMid.transient ?? []).filter(r => r.kind === 'draft')
    await rig.tool('boss', 'orgtree_interrupt', { node: 'cancel' })
    const [c1] = await rig.waitTurns('cancel', 1, { timeout: 20000 })
    await rig.waitFor(() => tracker.stateOf('cancel').draft === '', { what: 'cancel draft_clear WS frame', timeout: 5000, every: 20 }).catch(() => {})
    const cancelRows = convo('cancel').filter(r => r.body?.role === 'assistant' && (r.body?.text ?? '').includes('CANCEL_PARTIAL_TEXT'))
    const cancelState = tracker.stateOf('cancel')
    p.check('cancel: mid-stream interrupt persists partial text ONCE (assistant_state=partial, interrupted=true) with ZERO overlap',
      !c1.error && cancelMidSaved.length === 0 && cancelMidDraft.length === 1
      && cancelState.overlaps.length === 0 && cancelState.draft === ''
      && cancelRows.length === 1 && cancelRows[0].body.assistant_state === 'partial' && cancelRows[0].body.interrupted === true,
      { error: c1.error, cancelMidSaved: cancelMidSaved.length, cancelMidDraft, overlaps: cancelState.overlaps,
        trailingDraft: cancelState.draft, saved: cancelRows.map(r => ({ seq: r.seq, state: r.body.assistant_state, interrupted: r.body.interrupted })) })

    // ---- 4. edge: shared thought/text messageId + whitespace-only block + identical same-turn answers ----
    await rig.userMail('edge', 'EDGE-START: run edge cases.')
    const [e1] = await rig.waitTurns('edge', 1, { timeout: SEED_SETTLE_TIMEOUT })
    await rig.waitFor(() => tracker.stateOf('edge').draft === '', { what: 'edge draft_clear WS frame', timeout: 5000, every: 20 }).catch(() => {})
    const edgeRows = convo('edge')
    const edgeThought = edgeRows.filter(r => r.body?.role === 'assistant' && (r.body?.thinking ?? '').includes('Shared step-28 thought'))
    const edgeTexts = edgeRows.filter(r => r.body?.role === 'assistant' && typeof r.body?.text === 'string' && r.body.text.length > 0)
    const edgeBlank = edgeRows.filter(r => r.body?.role === 'assistant' && typeof r.body?.text === 'string' && r.body.text.length > 0 && r.body.text.trim().length === 0)
    const edgeTool = edgeRows.find(r => (r.body?.tools ?? []).some(t => t.id === 'edge-call-1'))
    const edgeState = tracker.stateOf('edge')
    p.check('edge: shared thought/text messageId stays separate & ordered, whitespace-only saves no blank row, and two identical same-turn answers both stay visible with distinct assistant_ids',
      !e1.error && edgeState.overlaps.length === 0 && edgeState.draft === ''
      && edgeThought.length === 1 && edgeBlank.length === 0 && edgeTexts.length === 2 && !!edgeTool
      && edgeTexts[0].body.text === 'SAME_TURN_DUP_TEXT' && edgeTexts[1].body.text === 'SAME_TURN_DUP_TEXT'
      && edgeTexts[0].body.assistant_id !== edgeTexts[1].body.assistant_id
      && edgeThought[0].seq < edgeTexts[0].seq && edgeTexts[0].seq < edgeTool.seq && edgeTool.seq < edgeTexts[1].seq,
      { error: e1.error, overlaps: edgeState.overlaps, thought: edgeThought.map(r => r.seq),
        texts: edgeTexts.map(r => ({ seq: r.seq, id: r.body.assistant_id, text: r.body.text })), blank: edgeBlank.length, toolSeq: edgeTool?.seq })

    // ---- 5. resumed: Turn 1 -> restart + session/resume -> restart + lost_session (identical text + same message_id "step-1") ----
    tracker.beginTurn('resumed')
    await rig.userMail('resumed', 'RES-TURN-1: first identical answer.')
    await rig.waitTurns('resumed', 1, { timeout: SEED_SETTLE_TIMEOUT })
    const sid1 = rig.agentRow('resumed').session_id
    await ws.close()
    ws = null

    await rig.restart()
    ws = await openOrgWs(rig, ['resumed'], tracker.onFrame)
    tracker.beginTurn('resumed')
    await rig.userMail('resumed', 'RES-TURN-2: resumed identical answer.')
    await rig.waitTurns('resumed', 2, { timeout: SEED_SETTLE_TIMEOUT })
    const sid2 = rig.agentRow('resumed').session_id
    await ws.close()
    ws = null

    setFixture('resumed', { resumeFail: true, loadFail: true })
    await rig.restart()
    ws = await openOrgWs(rig, ['resumed'], tracker.onFrame)
    tracker.beginTurn('resumed')
    await rig.userMail('resumed', 'RES-TURN-3: fresh-session identical answer.')
    await rig.waitTurns('resumed', 3, { timeout: SEED_SETTLE_TIMEOUT })
    await rig.waitFor(() => tracker.stateOf('resumed').draft === '', { what: 'resumed draft_clear WS frame', timeout: 5000, every: 20 }).catch(() => {})
    const sid3 = rig.agentRow('resumed').session_id

    const resRows = convo('resumed').filter(r => r.body?.role === 'assistant' && r.body?.text === 'IDENTICAL_REAL_ANSWER')
    const resIds = new Set(resRows.map(r => r.body.assistant_id).filter(Boolean))
    const resState = tracker.stateOf('resumed')
    p.check('resumed: across initial, resumed, and fresh sessions, all 3 identical answers stay saved with 3 distinct assistant_ids and ZERO saved+draft overlap',
      sid1 && sid2 === sid1 && sid3 && sid3 !== sid1
      && resRows.length === 3 && resIds.size === 3
      && resState.overlaps.length === 0 && tracker.rewrittenTextRows('resumed').length === 0 && resState.draft === '',
      { sid1, sid2, sid3, count: resRows.length, ids: [...resIds], overlaps: resState.overlaps, rewritten: tracker.rewrittenTextRows('resumed'), trailingDraft: resState.draft })
  } finally {
    if (ws) await ws.close()
  }

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|ACP|steer|draft/ })
  return p.summary()
}
