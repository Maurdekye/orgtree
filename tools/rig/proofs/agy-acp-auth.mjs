// Proof: Antigravity ACP sign-in / auth refusal paths (background auth stays forbidden).
//   autherr:  session/new returns auth_required (-32000) -> sign-in required refusal, no fallback to stream-json.
//   outprmt:  stdout emits interactive sign-in prompt -> mapped to sign-in required (NOT transient malformed JSON).
//   errprmt:  stderr emits split unterminated sign-in prompt -> aborted and mapped to sign-in required.
//   All seats: authenticate and session/list are NEVER called.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-auth.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['autherr', 'outprmt', 'errprmt']

export default async function (rig) {
  const p = new Proof('agy-acp-auth')
  rig.scenario({
    agents: {},
    default: { turns: [{ name: 'default', steps: [{ text: 'NEVER-SHOULD-RUN' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })

  const setFixture = (name, obj) => {
    const id = rig.agentRow(name).id
    const dir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${id}`).scratch_dir
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  const latchFile = path.join(rig.data, 'diagnostics', 'agy-auth-latch.json')
  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)

  // Note: agy_auth refuses on the shared primary login latch (persisted at
  // diagnostics/agy-auth-latch.json), so we hire & test each seat sequentially,
  // halt the tested seat, clear the persisted latch, and restart between cases.
  // ---- 1. auth_required on session/new ----
  await rig.op({ op: 'hire', name: 'autherr', parent: 'boss', tier: 'flash', title: 'ACP auth autherr' })
  setFixture('autherr', { authRequired: true })
  await rig.userMail('autherr', 'AUTH-1: trigger auth_required.')
  const err1 = await rig.waitFor(() => rig.agentRow('autherr')?.last_error, { what: 'autherr refusal', timeout: SEED_SETTLE_TIMEOUT }).catch(() => null)
  const latch1 = fs.existsSync(latchFile)
  p.check('autherr: session/new auth_required becomes sign-in required refusal and latches without falling back to stream-json',
    /sign-in required/i.test(err1 ?? '')
    && latch1
    && log('autherr', 'start').length >= 1
    && log('autherr', 'start').every(l => l.mode === 'agy_acp')
    && log('autherr', 'authenticate_called').length === 0
    && log('autherr', 'session_list_called').length === 0,
    { err1, latch1, starts: log('autherr', 'start') })
  await rig.tool('boss', 'orgtree_halt', { node: 'autherr' })

  // Clear persisted + in-memory latch before testing stdout prompt.
  fs.rmSync(latchFile, { force: true })
  await rig.restart()
  await rig.op({ op: 'hire', name: 'outprmt', parent: 'boss', tier: 'flash', title: 'ACP auth outprmt' })
  setFixture('outprmt', { stdout_prompt: 'Enter the authorization code:', stdout_prompt_newline: false })
  await rig.userMail('outprmt', 'AUTH-2: trigger stdout prompt.')
  const err2 = await rig.waitFor(() => rig.agentRow('outprmt')?.last_error, { what: 'outprmt refusal', timeout: SEED_SETTLE_TIMEOUT }).catch(() => null)
  const latch2 = fs.existsSync(latchFile)
  p.check('outprmt: stdout sign-in prompt becomes sign-in required (not malformed JSON or fallback)',
    /sign-in required/i.test(err2 ?? '')
    && latch2
    && !/malformed JSON/i.test(err2 ?? '')
    && log('outprmt', 'start').length >= 1
    && log('outprmt', 'start').every(l => l.mode === 'agy_acp')
    && log('outprmt', 'authenticate_called').length === 0,
    { err2, latch2, starts: log('outprmt', 'start') })
  await rig.tool('boss', 'orgtree_halt', { node: 'outprmt' })

  // Clear persisted + in-memory latch before testing split stderr prompt.
  fs.rmSync(latchFile, { force: true })
  await rig.restart()
  await rig.op({ op: 'hire', name: 'errprmt', parent: 'boss', tier: 'flash', title: 'ACP auth errprmt' })
  setFixture('errprmt', { stderr_prompt: 'Enter the authorization code:', stderr_prompt_split: true })
  await rig.userMail('errprmt', 'AUTH-3: trigger split stderr prompt.')
  const err3 = await rig.waitFor(() => rig.agentRow('errprmt')?.last_error, { what: 'errprmt refusal', timeout: SEED_SETTLE_TIMEOUT }).catch(() => null)
  const latch3 = fs.existsSync(latchFile)
  p.check('errprmt: split unterminated stderr sign-in prompt aborts cleanly as sign-in required',
    /sign-in required/i.test(err3 ?? '')
    && latch3
    && log('errprmt', 'start').length >= 1
    && log('errprmt', 'start').every(l => l.mode === 'agy_acp')
    && log('errprmt', 'authenticate_called').length === 0,
    { err3, latch3, starts: log('errprmt', 'start') })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|auth|sign-in/ })
  return p.summary()
}
