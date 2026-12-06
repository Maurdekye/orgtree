// OT-4a / OT-4b (4.9.1 hands-on, @touch-neon): a thread preset's links in words, fed the REAL shapes: what
// threadPresetPreview hands the Save as template dialog, and what the engine's /api/templates/resolve sends the
// template picker (http/templates.rs: `json!(t.thread_presets)`, hub_thread_ops::ThreadPreset: binder and
// more_binders as plain names, weak as plain names, no id).
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import type { HubThread } from '../src/types'
import type { TemplatePlan } from '../src/api'
import { presetLinksWords, threadPresetPreview } from '../src/canvas/hubthreads'
import { TemplatePicker } from '../src/shell/templatepicker'

const PEER = '@net:fixture.peer'
// as the feed sends a thread: `binder` is the first of `binders`
const th = (t: Partial<HubThread>): HubThread => ({ peer: PEER, name: 'auth-fix', open: true, known: true, weak: [], listening: true,
  binder: t.binders?.[0] ?? null, ...t } as HubThread)

test('OT-4a the save preview names every saved binder, the 2nd+ with their kind', () => {
  const pair = th({ name: 'auth-fix', binders: [{ name: 'scout', kind: 'agent' }, { name: 'lee', kind: 'agent' }] } as Partial<HubThread>)
  const mixed = th({ name: 'triage', binders: [{ name: 'scout', kind: 'agent' }, { name: 'intake', kind: 'project' }], weak: [{ name: 'kid' }] } as Partial<HubThread>)
  const one = th({ name: 'solo', binders: [{ name: 'scout', kind: 'agent' }] } as Partial<HubThread>)
  const { presets } = threadPresetPreview({ threads: [pair, mixed, one] }, () => true)
  // exactly what templates.tsx draws: each row as threadPresetPreview made it
  assert.deepEqual(Object.fromEntries(presets.map((p) => [p.name, presetLinksWords(p)])), {
    'auth-fix': '→ scout and lee',
    triage: '→ scout and project intake, weak links: kid',
    solo: '→ scout',
  })
  // what the engine saves is unchanged: the first leads, the others ride more_binders by name
  assert.deepEqual(presets.find((p) => p.name === 'triage')?.more_binders, ['intake'])
})

// the engine's JSON for a template's presets, as http/templates.rs:95 writes it
const ENGINE_PRESETS = [
  { name: 'auth-fix', binder: 'scout', more_binders: ['lee'] },
  { name: 'auth-fix', binder: 'scout', weak: ['kid'] },
  { name: 'outage', binder_missing: true, weak: ['kid', 'lee'] },
  { name: 'watch', weak: ['kid'] },
]

test('OT-4b the engine\'s preset JSON in words: plain-name binders, more_binders, weak names, a left-out binder', () => {
  assert.deepEqual(ENGINE_PRESETS.map((p) => presetLinksWords(p)), [
    '→ scout and lee',
    '→ scout, weak links: kid',
    'its binder was left out, weak links: kid, lee',
    'no binder, weak links: kid',
  ])
})

test('OT-4b the template picker draws the engine\'s presets: every binder, one row each, no key warning', async () => {
  const plan = { id: 'layout', name: 'Layout', ok: true, blocked: [], org_md: false, top_grant: 1, offered: [], agents: [{
    slot: 'scout', name: 'scout', parent: null, depth: 0, tier: 'sol', requested_tier: 'sol', note: null, account: 'primary', provider: 'openai', seat: 1, grant: 1, charter: 'text', team_charter: null, kickoff: false, blocked: false, dirs_dropped: [],
  }], thread_presets: ENGINE_PRESETS } as TemplatePlan
  globalThis.fetch = (async () => new Response(JSON.stringify({ templates: [], loading: false }), { status: 200, headers: { 'Content-Type': 'application/json' } })) as typeof fetch
  const errors: string[] = []
  const was = console.error
  console.error = (...a: unknown[]) => { errors.push(a.map(String).join(' ')) }
  const view = await mountView(<TemplatePicker choice={{ id: 'layout', overrides: {}, removed: [], kickoff: false }} onChange={() => {}} plan={plan} onPlan={() => {}} orgName="Fixture" dirs={[]} />, e => e)
  try {
    await inAct(async () => { await flush(2) })
    const rows = [...view.el.querySelectorAll('.tp-threads .tp-thread')].map((r) => r.textContent)
    assert.deepEqual(rows, [
      'auth-fix → scout and lee',
      'auth-fix → scout, weak links: kid',
      'outage its binder was left out, weak links: kid, lee',
      'watch no binder, weak links: kid',
    ])
    assert.deepEqual(errors.filter((e) => /same key|unique "key"/.test(e)), [], 'no duplicate or missing React keys')
  } finally { console.error = was; await view.unmount() }
})
