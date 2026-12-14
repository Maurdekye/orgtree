// Proof: Antigravity ACP mail-ordering regression mirroring tools/rig/proofs/agy-mail-order.mjs
// over native ACP steering (zero PostInvocation/PreInvocation steering hooks).
// Verifies all 8 ordering & custody checks:
//   1. original tool is active before the first mail
//   2. pre-mail tool < delivered mail < new post-mail tool
//   3. in-flight tool completes exactly once on its original pre-mail row
//   4. first post-mail tool < second delivery < final tool
//   5. all four tools retain one completed result
//   6. both deliveries stay in the original turn with their notice flags
//   7. both mails arrive via native ACP steering (zero steering hooks)
//   8. no interruption, error or extra turn
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-mail-order.mjs

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const toolStart = (id, label) => ({
  update: {
    sessionUpdate: 'tool_call',
    toolCallId: id,
    name: 'run_command',
    args: { CommandLine: `echo ${label}` },
    status: 'in_progress',
    kind: 'execute',
    title: `echo ${label}`,
    rawInput: { CommandLine: `echo ${label}` },
  },
})

const toolDone = (id, label, result) => ({
  update: {
    sessionUpdate: 'tool_call_update',
    toolCallId: id,
    name: 'run_command',
    args: { CommandLine: `echo ${label}` },
    status: 'completed',
    kind: 'execute',
    title: `echo ${label}`,
    rawInput: { CommandLine: `echo ${label}` },
    rawOutput: { output: result, exit_code: 0 },
    content: [{ type: 'content', content: { type: 'text', text: result } }],
  },
})

export default async function (rig) {
  const p = new Proof('agy-acp-mail-order')
  const name = 'acp-order'
  rig.scenario({
    agents: {
      [name]: {
        turns: [
          {
            name: 'ordered',
            match: 'ORDER-START',
            once: true,
            steps: [
              { tool: 'run_command', id: 'acp-call-100', args: { CommandLine: 'echo order-100' }, result: 'before mail' },
              toolStart('acp-call-101', 'order-101'),
              { wait_steer_ms: 20000 },
              { wait_steer_ms: 20000, wait_more: true },
            ],
          },
          {
            name: 'mail1',
            match: 'ORDER-MAIL-1',
            steps: [
              { tool: 'run_command', id: 'acp-call-102', args: { CommandLine: 'echo order-102' }, result: 'after first mail' },
              toolDone('acp-call-101', 'order-101', 'original tool completed after mail'),
            ],
          },
          {
            name: 'mail2',
            match: 'ORDER-MAIL-2',
            steps: [
              { tool: 'run_command', id: 'acp-call-103', args: { CommandLine: 'echo order-103' }, result: 'after second mail' },
            ],
          },
        ],
      },
    },
    default: { turns: [{ steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })

  await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: 'ACP mail ordering proof' })
  const id = rig.agentRow(name).id
  const before = rig.one(`SELECT coalesce(max(seq), 0) AS seq FROM ot.convo WHERE agent_id = ${id}`).seq
  const rows = () => rig.sql(`SELECT seq, body FROM ot.convo WHERE agent_id = ${id} AND seq > ${before} ORDER BY seq`)
  const chips = rs => rs.flatMap(r => (r.body.tools ?? []).map(chip => ({ seq: r.seq, ...chip })))
  const chip = (rs, cid) => chips(rs).filter(c => c.id === cid)
  const mail = (rs, marker) => rs.filter(r => r.body.role === 'user' && JSON.stringify(r.body).includes(marker))
  const log = kind => rig.fakeLog(name).filter(x => x.kind === kind)

  await rig.userMail(name, 'ORDER-START: begin the synthetic ACP tool stream.')
  await rig.waitFor(() => log('step').some(x => x.step?.wait_steer_ms), { what: 'acp-order waiting for steer 1', timeout: SEED_SETTLE_TIMEOUT })
  const active = await rig.waitFor(() => {
    const found = chip(rows(), 'acp-call-101')[0]
    return found && !found.ended_at ? found : null
  }, { what: 'original tool active before mail' })
  p.check('original tool is active before the first mail', !active.ended_at, active)

  await rig.userMail(name, 'ORDER-MAIL-1: waking mid-turn delivery.')
  const middle = await rig.waitFor(() => {
    const rs = rows()
    return chip(rs, 'acp-call-101')[0]?.ended_at && chip(rs, 'acp-call-102')[0]?.ended_at && mail(rs, 'ORDER-MAIL-1').length ? rs : null
  }, { what: 'first delivery and both completed tools', timeout: 25000 })
  const firstMail = mail(middle, 'ORDER-MAIL-1')
  const pre = chip(middle, 'acp-call-100'), held = chip(middle, 'acp-call-101'), post = chip(middle, 'acp-call-102')
  p.check('pre-mail tool < delivered mail < new post-mail tool',
    pre.length === 1 && firstMail.length === 1 && post.length === 1
    && pre[0].seq < firstMail[0].seq && firstMail[0].seq < post[0].seq,
    { pre: pre[0]?.seq, mail: firstMail[0]?.seq, post: post[0]?.seq })
  p.check('in-flight tool completes exactly once on its original pre-mail row',
    held.length === 1 && held[0].seq === active.seq && held[0].seq < firstMail[0]?.seq
    && held[0].started_at === active.started_at && held[0].ended_at
    && held[0].result === 'original tool completed after mail' && !held[0].error, held)

  await rig.userMail(name, 'ORDER-MAIL-2: passive mid-turn notice.', { notice: true })
  const turns = await rig.waitTurns(name, 1, { timeout: 25000 })
  const final = rows()
  const secondMail = mail(final, 'ORDER-MAIL-2'), last = chip(final, 'acp-call-103')
  p.check('first post-mail tool < second delivery < final tool',
    post.length === 1 && secondMail.length === 1 && last.length === 1
    && post[0].seq < secondMail[0].seq && secondMail[0].seq < last[0].seq,
    { post: post[0]?.seq, mail: secondMail[0]?.seq, last: last[0]?.seq })
  p.check('all four tools retain one completed result', ['acp-call-100', 'acp-call-101', 'acp-call-102', 'acp-call-103'].every(cid => {
    const found = chip(final, cid)
    return found.length === 1 && found[0].ended_at && found[0].result && !found[0].error
  }), chips(final))

  const deliveries = rig.sql(`SELECT state, turn_id, notice FROM ot.mail WHERE recipient_agent_id = ${id} AND body LIKE 'ORDER-MAIL-%' ORDER BY id`)
  p.check('both deliveries stay in the original turn with their notice flags',
    deliveries.length === 2 && deliveries.every(m => m.state === 'delivered' && m.turn_id === turns[0].id)
    && deliveries[0].notice === false && deliveries[1].notice === true, deliveries)

  const hooksInstalled = log('hooks')[0]?.hooks ?? []
  const steerApplies = log('steer_apply')
  p.check('both mails arrived via native ACP steering with zero steering hooks installed',
    ['ORDER-MAIL-1', 'ORDER-MAIL-2'].every(m => steerApplies.some(x => x.text?.includes(m)))
    && !hooksInstalled.some(h => h.event === 'PostInvocation' || h.event === 'PreInvocation'),
    { steerApplies: steerApplies.length, hooksInstalled })
  p.check('no interruption, error or extra turn',
    rig.turns(name).length === 1 && !turns[0].error && !turns[0].killed, turns)

  p.keep(rig, { agents: [name], grep: /agy|acp|steer/ })
  return p.summary()
}
