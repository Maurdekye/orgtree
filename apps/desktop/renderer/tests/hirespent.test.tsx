// hirespent.test.tsx: at-limit signed-in accounts keep hire tiles enabled with warnings.
//
// USER RULING 2026-12-08 ("All hires go through, agents too"): a hire refuses
// for lack of an account ONLY when no compatible account is signed in. When
// every signed-in account is at its limit for a model, the hire tile stays
// offered (clickable) and carries a structured limit warning naming account ID,
// window, percent, and local reset time (never owner email). Signed-out
// harnesses still disable with their sign-in remedy.
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs hirespent

import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { hireTierChoices, hireTierDisabledReason, hireTierOffer, type HireState } from '../src/canvas/shared'
import { invalidateStaffingOptions, prefetchStaffingOptions, resetStaffingOptionsForTests, spentHireTiers } from '../src/canvas/staffingoptions'
import { fmtWhen, setDisplayZone } from '../src/timefmt'

type Warn = { account: string; window?: string | null; percent?: number | null; resets_at?: string | null; source?: string | null; detail?: string | null }
type Row = { value: string; kind?: 'subscription' | 'apikey'; ambient?: boolean; limit_warning?: Warn }
type Tier = {
  tier: string; provider: string; default_ok: boolean; native_ok?: boolean; by_room?: string[];
  accounts: Row[]; native_limit_warning?: Warn; limit_warnings?: Warn[]
}

/** the organization's warm staffing answer, as the engine gives it */
const realFetch = globalThis.fetch
function staffing(t: { after: (fn: () => void) => void }, tiers: Tier[], more: Record<string, unknown> = {}) {
  globalThis.fetch = async () => new Response(JSON.stringify({
    tiers: tiers.map((tier) => ({ seat: 10, efforts: ['low', 'high'], ...tier,
      accounts: tier.accounts.map((a) => ({ kind: 'subscription', ambient: false, ...a, id: a.value, provider: tier.provider })) })),
    at: 1, stale: false, errors: [], loading: false, generation: 1, ...more,
  }), { headers: { 'Content-Type': 'application/json' } })
  t.after(() => { globalThis.fetch = realFetch; resetStaffingOptionsForTests(); setDisplayZone(null) })
  return prefetchStaffingOptions('acme')
}

/** Claude as the providers answer has it while something of it is signed in */
const signedIn: HireState = { enabled: true, installed: true, reason: null, userEnabled: true, offeredTiers: ['opus', 'sonnet', 'haiku'] }
const choiceWarning = (tier: string): string | null =>
  ((hireTierChoices({ claudeHire: signedIn }).find((c) => c.tier === tier) as { warning?: string | null } | undefined)?.warning) ?? null

test('every signed-in account is at its limit for the model: the tile stays offered and warns with local reset', async (t) => {
  setDisplayZone('Asia/Jerusalem')
  const reset = '2026-12-10T07:46:18Z'
  const opusWarn: Warn = { account: 'claude/primary', window: 'weekly', percent: 100, resets_at: reset, source: 'usage' }
  const haikuWarn: Warn = { account: 'claude-1', window: '5 h', percent: 100, resets_at: reset, source: 'usage' }
  await staffing(t, [
    { tier: 'opus', provider: 'claude', default_ok: true, native_ok: false, by_room: ['claude/primary'],
      accounts: [], native_limit_warning: opusWarn, limit_warnings: [opusWarn] },
    { tier: 'sonnet', provider: 'claude', default_ok: true, native_ok: true, by_room: ['claude/primary'], accounts: [] },
    { tier: 'haiku', provider: 'claude', default_ok: false, native_ok: false, by_room: ['claude-1'],
      accounts: [{ value: 'claude-1', limit_warning: haikuWarn }], limit_warnings: [haikuWarn] },
  ], { spent: [], limit_warnings: { opus: [opusWarn], haiku: [haikuWarn] } })
  assert.deepEqual(spentHireTiers(), [])
  assert.equal(hireTierOffer('claude', signedIn, 'opus'), 'offer')
  assert.equal(hireTierOffer('claude', signedIn, 'haiku'), 'offer')
  assert.equal(hireTierOffer('claude', signedIn, 'sonnet'), 'offer')
  const choices = hireTierChoices({ claudeHire: signedIn })
  assert.equal(choices.find((c) => c.tier === 'opus')?.offer, 'offer')
  assert.equal(choices.find((c) => c.tier === 'haiku')?.offer, 'offer')
  assert.equal(choices.find((c) => c.tier === 'sonnet')?.offer, 'offer')
  const wOpus = choiceWarning('opus') ?? ''
  assert.match(wOpus, /claude\/primary/)
  assert.match(wOpus, /weekly/)
  assert.match(wOpus, /100%/)
  assert.ok(wOpus.includes(fmtWhen(reset)), `expected local reset ${fmtWhen(reset)} in: ${wOpus}`)
  assert.ok(!wOpus.includes(reset), `must not render raw UTC ISO timestamp: ${wOpus}`)
  assert.equal(choiceWarning('sonnet'), null)
})

test('usage nobody has read is usable, and a signed-out provider stays disabled with its sign-in sentence', async (t) => {
  await staffing(t, [
    { tier: 'opus', provider: 'claude', default_ok: false, native_ok: false, by_room: ['claude-2'], accounts: [{ value: 'claude-2' }] },
    { tier: 'haiku', provider: 'claude', default_ok: false, native_ok: false, by_room: [], accounts: [{ value: 'claude-key', kind: 'apikey' }] },
  ], { spent: [] })
  assert.deepEqual(spentHireTiers(), [])
  assert.equal(hireTierOffer('claude', signedIn, 'opus'), 'offer')
  assert.equal(hireTierOffer('claude', signedIn, 'haiku'), 'offer')
  assert.equal(choiceWarning('opus'), null)
  // not signed in at all is still disabled with its sign-in remedy
  const signedOut: HireState = { ...signedIn, enabled: false, signedOut: true }
  assert.equal(hireTierOffer('claude', signedOut, 'opus'), 'disable')
  assert.match(hireTierDisabledReason('opus', signedOut, 'Claude'), /isn't signed in/)
})

test('a legacy engine sending spent or native_ok=false still keeps hire tiles offered with a warning', async (t) => {
  await staffing(t, [
    { tier: 'opus', provider: 'claude', default_ok: true, native_ok: false, by_room: [], accounts: [] },
    { tier: 'haiku', provider: 'claude', default_ok: true, native_ok: false, accounts: [{ value: 'primary', ambient: true }] },
    { tier: 'sonnet', provider: 'claude', default_ok: true, native_ok: false, by_room: ['claude-5'], accounts: [{ value: 'claude-5' }] },
    { tier: 'fable', provider: 'claude', default_ok: true, accounts: [] },
  ])
  assert.equal(hireTierOffer('claude', signedIn, 'opus'), 'offer')
  assert.equal(hireTierOffer('claude', signedIn, 'haiku'), 'offer')
  assert.equal(hireTierOffer('claude', signedIn, 'sonnet'), 'offer')
  assert.equal(hireTierOffer('claude', signedIn, 'fable'), 'offer')
  assert.ok(choiceWarning('opus'), 'legacy spent tier must carry a warning instead of disabling')
  assert.ok(choiceWarning('haiku'), 'legacy ambient-only spent tier must carry a warning')
  assert.equal(choiceWarning('sonnet'), null)
  assert.equal(choiceWarning('fable'), null)
})

test('no limit warning before an answer, while loading, or after switching organizations', async (t) => {
  const warn: Warn = { account: 'claude/primary', window: 'weekly', percent: 100, source: 'usage' }
  assert.equal(choiceWarning('opus'), null)
  assert.equal(hireTierOffer('claude', signedIn, 'opus'), 'offer')
  await staffing(t, [], { limit_warnings: { opus: [warn] }, loading: true })
  assert.equal(choiceWarning('opus'), null, 'an answer given while sign-ins are being checked concludes nothing')
  await staffing(t, [], { limit_warnings: { opus: [warn] } })
  resetStaffingOptionsForTests()
  await staffing(t, [], { limit_warnings: { opus: [warn] } })
  assert.equal(hireTierOffer('claude', signedIn, 'opus'), 'offer')
  assert.match(choiceWarning('opus') ?? '', /claude\/primary/)
  // availability moved for this organization: warnings stay until the next answer replaces them
  invalidateStaffingOptions('acme')
  assert.match(choiceWarning('opus') ?? '', /claude\/primary/)
  // another organization opens: everything held is dropped
  invalidateStaffingOptions()
  assert.equal(choiceWarning('opus'), null)
})

test('an answer that comes late, after its organization was left or asked again, changes nothing', async (t) => {
  const warn: Warn = { account: 'claude/primary', window: 'weekly', percent: 100, source: 'usage' }
  const answer = (limit_warnings: Record<string, Warn[]>) => new Response(
    JSON.stringify({ tiers: [], spent: [], limit_warnings, at: 1, stale: false, errors: [], loading: false, generation: 1 }),
    { headers: { 'Content-Type': 'application/json' } },
  )
  const waiting: ((r: Response) => void)[] = []
  globalThis.fetch = (() => new Promise<Response>((resolve) => { waiting.push(resolve) })) as typeof fetch
  t.after(() => { globalThis.fetch = realFetch; resetStaffingOptionsForTests() })
  const asked = async (org: string) => {
    const index = waiting.length
    const promise = prefetchStaffingOptions(org)
    for (let i = 0; i < 20 && waiting.length === index; i++) await new Promise((r) => setTimeout(r, 0))
    assert.equal(waiting.length, index + 1, 'the request went out')
    return { promise, give: (lw: Record<string, Warn[]>) => waiting[index](answer(lw)) }
  }
  const left = await asked('acme')
  invalidateStaffingOptions()
  const here = await asked('other')
  here.give({}); await here.promise
  left.give({ opus: [warn] }); await left.promise
  assert.equal(choiceWarning('opus'), null, 'the organization that was left says nothing about this one')
  invalidateStaffingOptions('other')
  const older = await asked('other')
  invalidateStaffingOptions('other')
  const newer = await asked('other')
  newer.give({}); await newer.promise
  older.give({ opus: [warn] }); await older.promise
  assert.equal(choiceWarning('opus'), null, 'the answer nobody holds any more does not undo the newer one')
  invalidateStaffingOptions('other')
  const last = await asked('other')
  last.give({ opus: [warn] }); await last.promise
  assert.match(choiceWarning('opus') ?? '', /claude\/primary/)
})
