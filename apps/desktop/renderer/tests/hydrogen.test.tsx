// hydrogen.test.tsx — Gemini 4 Hydrogen, a legacy model like Gemini 3.8 Flash since USER 2026-12-22 m6d3676ab0671
// ("also please mark hydrogen as legacy"); Gemini Helium took its place.
//
// USER 2026-11-12 m6b3dbb2cfa71: add gemini-4-hydrogen; Flash moves behind the legacy-models toggle.
// USER 2026-11-13 md16909f83245: Flash goes behind the toggle NOW; Hydrogen's price is shown as an estimate.
// USER 2026-11-13 m6258781910ea: "make hydrogen always available unconditionally regardless of the check".
// USER 2026-11-12 m7941d5c20ccc: colour "Near-white / pale silver".
//
//   §1 the rule: Hydrogen and Flash are opt-in legacy; neither waits on a list
//   §2 the hire chips and the hire sheet: both only with the toggle, marked, and then without any payload row
//   §3 an agent already on Flash or Hydrogen keeps its own tier in the switch, its token and its colour
//   §4 the colour: near-white on every tier surface, with a dark backing on the light themes' hire button
//   §5 the spend badge marks a total that includes an estimated turn
import { FakeServer, flush, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import {
  ANTIGRAVITY_TIERS, ANTIGRAVITY_TIERS_LISTED, ANTIGRAVITY_TIER_SEAT, antigravityTierOffer,
  CONDITIONAL_ANTIGRAVITY_TIERS, conditionalTierHidden, legacyMark, optInLegacyDisplayNames, OPT_IN_LEGACY_TIERS, optInLegacyHidden,
  setOfferedConditionalTiers, setShowLegacyModelsOn, TIER_LETTER, USER,
} from '../src/canvas/shared'
import type { CanvasNode, HireState } from '../src/canvas/shared'
import { NodeSquare } from '../src/canvas/cards'
import { HireSheet } from '../src/canvas/OrgCanvas'
import { NodeConfig } from '../src/canvas/modals'
import { SpendBadge } from '../src/canvas/desk'
import type { OpResult, ProviderInfo, TreePayload, TurnStat } from '../src/types'

declare const __SRC_DIR__: string
const noop = () => {}
const SEATS = { haiku: 1, sonnet: 2, opus: 4, fable: 10, 'gpt-reserve': 0.2,
  luna: 0.1, terra: 1, sol: 2, astra: 10, flash: 1, hydrogen: 1, pro: 2 }
const ON: HireState = { enabled: true, installed: true, reason: null }
/** an Antigravity whose payload rows list NOTHING: an account whose `agy models` has no Gemini 4 model at all */
const BARE: HireState = { ...ON, offeredTiers: [] }

function fresh(t: TestContext) {
  localStorage.clear()
  installFetch(new FakeServer())
  setOfferedConditionalTiers([])
  setShowLegacyModelsOn(false)
  t.after(() => { setOfferedConditionalTiers([]); setShowLegacyModelsOn(false); localStorage.clear() })
}

function agent(tier = 'haiku'): CanvasNode {
  return {
    id: 'agent', title: 'agent', state: 'live', tier, model_id: tier,
    parent: USER, children: [], seat: 1, grant: 10, free: 10,
    scope: { permission_mode: 'acceptEdits', add_dirs: [], tools: {
      bash: true, web: true, edit: true, subagents: true, mcp: [],
    }, org_visibility: 'team' },
    charter: '', team_charter: '', turns: [], audiences_held: [], lineage: [],
  } as unknown as CanvasNode
}

const hasClass = (el: Element, c: string) => el.className.split(/\s+/).includes(c)

/* ── §1 the rule ─────────────────────────────────────────────────────────── */

test('§1 hydrogen and flash are opt-in legacy tiers and wait on no list', (t: TestContext) => {
  fresh(t)
  assert.ok(ANTIGRAVITY_TIERS.includes('hydrogen'))
  assert.equal(CONDITIONAL_ANTIGRAVITY_TIERS.includes('hydrogen'), false, 'Hydrogen waits on no list')
  assert.equal(TIER_LETTER.hydrogen, 'H')
  assert.equal(ANTIGRAVITY_TIER_SEAT.hydrogen, 1, 'the $1.5 input band, like Flash')
  // right after Flash in the default order; Helium, right after it, is the one a default takes
  assert.equal(ANTIGRAVITY_TIERS.indexOf('hydrogen'), ANTIGRAVITY_TIERS.indexOf('flash') + 1)
  // cheapest, listed last but for Helium (USER 2026-12-18 m95b52e782358), its seat-1 peer declared after it
  assert.deepEqual(ANTIGRAVITY_TIERS_LISTED.slice(-2), ['hydrogen', 'helium'], 'cheapest, listed last with Helium')
  // hidden by default, back with the toggle, marked legacy like Gemini Pro
  assert.deepEqual(OPT_IN_LEGACY_TIERS, ['pro', 'flash', 'argon', 'carbon', 'hydrogen']) // Carbon: USER 2026-12-18 m4d51625d1e65
  assert.deepEqual(optInLegacyDisplayNames(), ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon', 'Gemini Hydrogen'], 'the setting names them')
  for (const tier of ['flash', 'hydrogen']) {
    setShowLegacyModelsOn(false)
    assert.equal(conditionalTierHidden(tier), false, tier)
    assert.equal(optInLegacyHidden(tier), true, tier)
    assert.equal(antigravityTierOffer(ON, tier), 'hide', tier)
    assert.equal(legacyMark(tier), ' · legacy', tier)
    setShowLegacyModelsOn(true)
    assert.equal(optInLegacyHidden(tier), false, tier)
    // offered with no payload evidence at all, where the conditional tiers hide
    assert.equal(antigravityTierOffer(ON, tier), 'offer', tier)
    assert.equal(antigravityTierOffer(BARE, tier), 'offer', tier)
    // the family verdict still applies: a legacy tier with no harness is hidden, not greyed
    assert.equal(antigravityTierOffer({ ...BARE, userEnabled: false }, tier), 'hide', tier)
  }
  assert.equal(antigravityTierOffer(BARE, 'carbon'), 'hide', 'control: a conditional tier needs its row')
})

/* ── §2 the hire surfaces ───────────────────────────────────────────────── */

function card(node: CanvasNode, antigravityHire: HireState) {
  return mountView(
    <NodeSquare node={node as Parameters<typeof NodeSquare>[0]['node']}
      pos={{ x: 0, y: 0 }} lod="norm" focused={false}
      dragging={false} isDrop={false} seats={SEATS}
      map={new Map()} op={() => Promise.resolve({} as never)} slug="org"
      toast={noop} pxc={1} zoom={1}
      onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop}
      onConfig={noop} onInbox={noop} onLineage={noop} onOpenDoc={noop} onWorkLink={noop}
      onRecenter={noop} onJump={noop} cascadeAlloc
      maxTop={100} onMailLink={noop}
      onDragStart={noop} onDragMove={noop} onDragEnd={noop}
      onDragCancel={noop}
      claudeHire={ON} codexHire={ON} antigravityHire={antigravityHire} onNoHarness={noop} />,
    (el) => el)
}

test('§2 canvas hire chips: a Hydrogen and a Flash chip only with the toggle, then with no payload row', async (t: TestContext) => {
  fresh(t)
  const chip = (el: HTMLElement, tier: string) =>
    [...el.querySelectorAll<HTMLButtonElement>('.hsof button')].find((b) => hasClass(b, 't-' + tier))
  const off = await card(agent(), BARE)
  for (const tier of ['hydrogen', 'flash']) assert.equal(Boolean(chip(off.el, tier)), false, `a ${tier} chip rendered with "show legacy models" off`)
  await off.unmount()
  setShowLegacyModelsOn(true)
  const on = await card(agent(), BARE)
  t.after(() => on.unmount())
  for (const [tier, letter] of [['hydrogen', 'H'], ['flash', 'F']] as const) {
    const c = chip(on.el, tier)
    assert.equal(Boolean(c), true, `no ${tier} chip with "show legacy models" on`)
    assert.equal(c!.disabled, false)
    assert.equal(c!.textContent, letter)
    assert.equal(hasClass(c!, 'legacy'), true, `the ${tier} chip is not marked legacy`)
  }
})

test('§2 hire sheet: a Hydrogen and a Flash button only with the toggle, labelled legacy', async (t: TestContext) => {
  fresh(t)
  const btn = (tier: string) => [...document.querySelectorAll<HTMLButtonElement>('.hs-tier')]
    .find((b) => hasClass(b, 't-' + tier))
  const sheet = () => mountView(
    <HireSheet anchor={agent()} seats={SEATS} defaultGrant={0}
      claudeHire={ON} codexHire={ON} antigravityHire={BARE}
      onHire={noop} onClose={noop} />, (el) => el)
  const off = await sheet()
  await flush()
  for (const tier of ['hydrogen', 'flash']) assert.equal(Boolean(btn(tier)), false, `the sheet offered ${tier} with the toggle off`)
  await off.unmount()
  setShowLegacyModelsOn(true)
  const on = await sheet()
  t.after(() => on.unmount())
  await flush()
  for (const tier of ['hydrogen', 'flash']) {
    assert.equal(Boolean(btn(tier)), true, `the sheet did not offer ${tier} with the toggle on`)
    assert.equal(btn(tier)!.disabled, false)
    assert.match(btn(tier)!.title, /legacy/)
  }
})

/* ── §3 an agent already on Flash ───────────────────────────────────────── */

for (const [tier, letter] of [['flash', 'F'], ['hydrogen', 'H']] as const) test(`§3 an agent already on ${tier} keeps its own tier in the switch and its ${letter} token`, async (t: TestContext) => {
  fresh(t)
  const tree = { slug: 'org', dirs: [], tiers: SEATS, max_top_grant: 100,
    default_effort: '', effort_default: 'high', cascade_hire: true } as unknown as TreePayload
  const google: ProviderInfo = { id: 'google', label: 'Antigravity', cli: 'agy',
    tiers: [{ tier: 'helium', provider: 'google', seat: 1, model: 'gemini-helium', letter: 'E' }],
    status: { installed: true, connected: true, kind: 'google' }, hire_enabled: true, reason: null } as unknown as ProviderInfo
  const node = agent(tier)
  const cfg = await mountView(
    <NodeConfig node={node} map={new Map([[node.id, node]])} tree={tree} slug="org"
      op={() => Promise.resolve({} as OpResult)} toast={noop}
      codexProvider={null} antigravityProvider={google} close={noop} />, (el) => el)
  const sel = cfg.el.querySelector<HTMLSelectElement>('.model-switch')!
  const values = [...sel.options].map((o) => o.value)
  assert.equal(values.includes(tier), true, `a ${tier} agent's own tier left its settings`)
  assert.equal(sel.value, tier)
  assert.equal(values.includes(tier === 'flash' ? 'hydrogen' : 'flash'), false, 'the other legacy model is no choice for it')
  await cfg.unmount()
  const v = await card(agent(tier), BARE)
  t.after(() => v.unmount())
  const token = [...v.el.querySelectorAll('.tier.t-' + tier)].find((e) => !e.closest('.hsof'))
  assert.equal(Boolean(token), true, `the card has no t-${tier} tier token`)
  assert.equal(token!.textContent, letter)
})

/* ── §4 the colour ──────────────────────────────────────────────────────── */

test('§4 Hydrogen is near-white on every tier surface, with a dark backing on light themes', () => {
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  const hex = /--tier-hydrogen:\s*(#[0-9a-f]{6});/i.exec(css)?.[1] ?? ''
  assert.equal(hex.toLowerCase(), '#f7fff0')
  // near-white: every channel in the top tenth
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16))
  assert.equal(Math.min(r!, g!, b!) >= 230, true, `${hex} is not near-white`)
  // every class family krypton has, hydrogen has too (chips, cards, mini, desk, badges, hire buttons)
  for (const sel of ['.chip.agents b.t-hydrogen', '.sq.tier-hydrogen', '.sq.mini.tier-hydrogen',
    '.sq.prov-google.desk.tier-hydrogen', '.tier.t-hydrogen', '.hsof button.t-hydrogen']) {
    assert.equal(css.includes(sel + ' {'), true, `no "${sel}" rule`)
  }
  // a near-white letter on the light themes' white hire buttons would vanish: the dark backing Wonder Full uses
  assert.match(css, /:root:is\(\.contrast-light, \.contrast-solarized-light\) \.hsof button\.t-hydrogen \{\s*color: var\(--tier-hydrogen\); background: #313131;\s*\}/)
})

/* ── §5 the estimate mark ───────────────────────────────────────────────── */

const turn = (over: Partial<TurnStat> = {}): TurnStat => ({
  at: '2026-11-13T10:00:00Z', cost: 0, ms: 1200, denials: 0, ...over,
} as TurnStat)

test('§5 a spend total that includes an estimated turn says est.; a measured one does not', async () => {
  const badge = async (node: Parameters<typeof SpendBadge>[0]['node']) => {
    const view = await mountView(<SpendBadge node={node} />, (el) => el)
    const span = view.el.querySelector<HTMLElement>('span.badge')
    return { view, text: span?.textContent ?? '', title: span?.getAttribute('title') ?? '' }
  }
  const est = await badge({ cost_usd: 0.42, turns: [turn({ cost: 0.3, cost_source: 'priced', estimated: true }), turn({ cost: 0.12, cost_source: 'priced' })] })
  try {
    assert.equal(est.text, '$0.42 est.')
    assert.match(est.title, /\$0\.30 est\. · priced/)
    assert.match(est.title, /est\.: priced from an estimate; this model has no published price yet/)
  } finally { await est.view.unmount() }
  const measured = await badge({ cost_usd: 0.42, turns: [turn({ cost: 0.42, cost_source: 'priced' })] })
  try {
    assert.equal(measured.text, '$0.42')
    assert.doesNotMatch(measured.title, /est\./)
  } finally { await measured.view.unmount() }
})
