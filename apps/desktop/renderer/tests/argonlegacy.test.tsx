// USER 2026-11-19 me5cc210883ca: Argon permanently legacy.
// USER 2026-12-18 13:55:18Z m4d51625d1e65 "mark carbon as legacy again, fully this time, like argon" (supersedes
// 2026-12-13 m07b40268a72a): Carbon is permanently legacy like Argon, behind "Show legacy models"; Neon stays current.
import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import {
  antigravityTierOffer, hireTierChoices, isOptInLegacy, legacyMark, optInLegacyHidden,
  setOfferedConditionalTiers, setShowLegacyModelsOn, showLegacyModelsOn,
  SUCCEEDED_LEGACY_TIERS, TIER_LETTER, USER, useShowLegacyModels,
} from '../src/canvas/shared'
import type { CanvasNode, HireState } from '../src/canvas/shared'
import { AccountsPanel } from '../src/canvas/accounts'
import { NodeSquare } from '../src/canvas/cards'
import { HireSheet } from '../src/canvas/OrgCanvas'
import { NodeConfig } from '../src/canvas/modals'
import { LineagePanel } from '../src/canvas/desk'
import type { LineageEntry, OpResult, ProviderInfo, TreePayload } from '../src/types'

const noop = () => {}
const SEATS = {
  haiku: 1, sonnet: 2, opus: 4, fable: 8, 'gpt-reserve': 0.2,
  luna: 0.1, terra: 1, sol: 2, astra: 8, helium: 1, pro: 2, argon: 2, krypton: 2, neon: 3, carbon: 4,
}
const ON: HireState = { enabled: true, installed: true, reason: null }
const hire = (...offeredTiers: string[]): HireState => ({
  enabled: true, installed: true, reason: null, offeredTiers,
})
const offered = (...tiers: string[]) => setOfferedConditionalTiers(tiers.map(tier => ({ tier })))
const hasClass = (el: Element, c: string) => el.className.split(/\s+/).includes(c)
const agyRows = (...tiers: string[]) => tiers.map((tier) => ({
  tier, provider: 'google', seat: SEATS[tier as keyof typeof SEATS] ?? 2,
  model: `gemini-4-${tier}`, letter: TIER_LETTER[tier] ?? tier[0]!.toUpperCase(),
  name: tier[0]!.toUpperCase() + tier.slice(1),
}))

function agent(tier = 'helium', lineage: LineageEntry[] = []): CanvasNode {
  return {
    id: 'agent', title: 'agent', state: 'live', tier, model_id: tier,
    parent: USER, children: [], seat: 1, grant: 20, free: 20,
    scope: { permission_mode: 'acceptEdits', add_dirs: [], tools: {
      bash: true, web: true, edit: true, subagents: true, mcp: [],
    }, org_visibility: 'team' },
    charter: '', team_charter: '', turns: [], audiences_held: [], lineage,
  } as unknown as CanvasNode
}

function fresh(t: TestContext) {
  localStorage.clear()
  installFetch(new FakeServer())
  setShowLegacyModelsOn(false)
  offered()
  t.after(() => { offered(); setShowLegacyModelsOn(false); localStorage.clear() })
}

test('Carbon is legacy like Argon: hidden with the checkbox off while Neon is offered', (t) => {
  fresh(t)
  offered('argon', 'carbon', 'neon')
  const h = hire('helium', 'argon', 'carbon', 'neon')
  assert.equal('carbon' in SUCCEEDED_LEGACY_TIERS, false)
  assert.equal(isOptInLegacy('carbon'), true)
  assert.equal(optInLegacyHidden('carbon'), true)
  assert.equal(legacyMark('carbon'), ' · legacy')
  assert.equal(antigravityTierOffer(h, 'carbon'), 'hide')
  assert.equal(antigravityTierOffer(h, 'neon'), 'offer')
  const tiers = hireTierChoices({ antigravityHire: h }).map(c => c.tier)
  assert.equal(tiers.includes('carbon'), false, 'shared hire choices leave legacy Carbon out')
  assert.equal(tiers.includes('neon'), true, 'shared hire choices must include Neon')
  assert.equal(tiers.includes('argon'), false, 'Argon stays hidden while legacy is off')
})

test('Carbon is left out of the hire, model switch, rehire and settings pickers with legacy off; Neon stays', async (t) => {
  fresh(t)
  offered('argon', 'carbon', 'neon')
  const googleHire = hire('helium', 'argon', 'carbon', 'neon')

  // 1. Canvas hire chips
  const chipView = await mountView(
    <NodeSquare node={agent() as Parameters<typeof NodeSquare>[0]['node']}
      pos={{ x: 0, y: 0 }} lod="norm" focused={false}
      dragging={false} isDrop={false} seats={SEATS}
      map={new Map()} op={() => Promise.resolve({} as never)} slug="org"
      toast={noop} pxc={1} zoom={1}
      onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop}
      onConfig={noop} onInbox={noop} onLineage={noop} onOpenDoc={noop}
      onRecenter={noop} onJump={noop} cascadeAlloc
      maxTop={100} onMailLink={noop} onWorkLink={noop}
      onDragStart={noop} onDragMove={noop} onDragEnd={noop}
      onDragCancel={noop}
      claudeHire={ON} codexHire={ON} antigravityHire={googleHire} onNoHarness={noop} />,
    el => el)
  t.after(() => chipView.unmount())
  const chip = (tier: string) =>
    [...chipView.el.querySelectorAll<HTMLButtonElement>('.hsof button')].find(b => hasClass(b, 't-' + tier))
  assert.equal(Boolean(chip('carbon')), false, 'canvas hire chips leave legacy Carbon out')
  assert.ok(chip('neon'), 'canvas hire chips must show Neon')
  assert.equal(Boolean(chip('argon')), false, 'Argon stays hidden with legacy off')
  await chipView.unmount()

  // 2. Hire sheet
  const sheetView = await mountView(
    <HireSheet anchor={agent()} seats={SEATS} defaultGrant={0}
      claudeHire={ON} codexHire={ON} antigravityHire={googleHire}
      onHire={noop} onClose={noop} />, el => el)
  t.after(() => sheetView.unmount())
  await flush()
  const sheetBtn = (tier: string) =>
    [...document.querySelectorAll<HTMLButtonElement>('.hs-tier')].find(b => hasClass(b, 't-' + tier))
  assert.equal(Boolean(sheetBtn('carbon')), false, 'hire sheet leaves legacy Carbon out')
  assert.ok(sheetBtn('neon'), 'hire sheet must show Neon')
  assert.equal(Boolean(sheetBtn('argon')), false, 'hire sheet keeps Argon hidden with legacy off')
  await sheetView.unmount()

  // 3. Agent settings model switch
  const tree = { slug: 'org', dirs: [], tiers: SEATS, max_top_grant: 100,
    default_effort: '', effort_default: 'high', cascade_hire: true } as unknown as TreePayload
  const agyProvider: ProviderInfo = { id: 'google', label: 'Antigravity', cli: 'agy',
    tiers: agyRows('helium', 'argon', 'neon', 'carbon'),
    status: { installed: true, connected: true, kind: 'google' },
    hire_enabled: true, user_enabled: true, reason: null } as unknown as ProviderInfo
  const node = agent('helium')
  const cfgView = await mountView(
    <NodeConfig node={node} map={new Map([[node.id, node]])} tree={tree} slug="org"
      op={() => Promise.resolve({} as OpResult)} toast={noop}
      codexProvider={null} antigravityProvider={agyProvider} close={noop} />,
    el => el)
  t.after(() => cfgView.unmount())
  const switchOpt = (tier: string) =>
    [...cfgView.el.querySelectorAll<HTMLOptionElement>('.model-switch option')].find(o => o.value === tier)
  assert.equal(Boolean(switchOpt('carbon')), false, 'model switch leaves legacy Carbon out')
  assert.ok(switchOpt('neon'), 'model switch must list Neon')
  assert.equal(Boolean(switchOpt('argon')), false, 'model switch keeps Argon hidden with legacy off')
  await cfgView.unmount()

  // 4. Lineage rehire list
  const linNode = agent('helium', [{ id: 'agent@1', generation: 1, state: 'archived',
    bearer_state: 'knowledge', tier: 'helium' } as LineageEntry])
  const linView = await mountView(
    <LineagePanel node={linNode} slug="org" close={noop}
      op={() => Promise.resolve({} as OpResult)} />, el => el)
  t.after(() => linView.unmount())
  const linOpt = (tier: string) =>
    [...linView.el.querySelectorAll<HTMLOptionElement>('.lin-row select option')].find(o => o.value === tier)
  assert.equal(Boolean(linOpt('carbon')), false, 'rehire list leaves legacy Carbon out')
  assert.ok(linOpt('neon'), 'rehire list must offer Neon')
  assert.equal(Boolean(linOpt('argon')), false, 'rehire list keeps Argon hidden with legacy off')
  await linView.unmount()

  // 5. App settings Providers model tier list
  const baseFetch = globalThis.fetch
  globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
    const p = new URL(String(url), 'http://localhost').pathname
    if (p === '/api/providers') {
      return { ok: true, status: 200, headers: new Headers(), json: async () => ({ providers: [agyProvider] }) } as Response
    }
    return baseFetch(url, init)
  }) as typeof fetch
  const settingsView = await mountView(<AccountsPanel toast={noop} close={noop} />, el => el)
  t.after(() => settingsView.unmount())
  await inAct(async () => { await flush(10) })
  const tierEls = [...settingsView.el.querySelectorAll<HTMLElement>('[aria-label="Antigravity model tiers"] .acct-provider-tier')]
  const tierNames = tierEls.map(el => el.querySelector('.acct-provider-tier-name')?.textContent ?? '')
  assert.equal(tierNames.some(n => n.includes('Carbon')), false, `Providers tier list leaves legacy Carbon out: ${JSON.stringify(tierNames)}`)
  assert.ok(tierNames.includes('Neon'), `Providers tier list must include Neon: ${JSON.stringify(tierNames)}`)
  assert.equal(tierNames.some(n => n.includes('Argon')), false, 'Providers tier list keeps Argon hidden with legacy off')
})

test('Carbon is offered and marked legacy with the checkbox on; Neon stays unmarked', (t) => {
  fresh(t)
  offered('argon', 'carbon', 'neon')
  setShowLegacyModelsOn(true)
  assert.equal(antigravityTierOffer(hire('argon', 'carbon', 'neon'), 'carbon'), 'offer')
  assert.equal(legacyMark('carbon'), ' · legacy')
  assert.equal(legacyMark('neon'), '')
  assert.equal(legacyMark('argon'), ' · legacy')
  assert.equal(antigravityTierOffer(hire('neon'), 'carbon'), 'hide', 'Carbon still needs its own offer')
})

test('Carbon is legacy whether or not Neon is offered: no successor condition', (t) => {
  fresh(t)
  offered('argon', 'carbon')
  assert.equal(antigravityTierOffer(hire('argon', 'carbon'), 'carbon'), 'hide')
  assert.equal(legacyMark('carbon'), ' · legacy')
  assert.equal('carbon' in SUCCEEDED_LEGACY_TIERS, false, 'permanent, not a successor rule')
})

test('signed-out Antigravity keeps Neon greyed while legacy Argon and Carbon leave the tokens', (t) => {
  fresh(t)
  setShowLegacyModelsOn(true)
  offered('argon', 'carbon', 'neon')
  const h: HireState = {
    enabled: false, installed: true, reason: 'sign in to Antigravity', signedOut: true,
    previewTiers: ['helium', 'argon', 'neon', 'carbon'], offeredTiers: [],
  }
  assert.equal(antigravityTierOffer(h, 'carbon'), 'hide')
  assert.equal(antigravityTierOffer(h, 'neon'), 'disable')
  assert.equal(antigravityTierOffer(h, 'argon'), 'hide')
})

test('Argon is hidden with the checkbox off whether or not Carbon is offered', (t) => {
  fresh(t)
  for (const tiers of [['argon'], ['argon', 'carbon']]) {
    offered(...tiers)
    assert.equal(optInLegacyHidden('argon'), true)
    assert.equal(antigravityTierOffer(hire(...tiers), 'argon'), 'hide')
  }
})

test('Argon is offered and marked legacy when the checkbox is on, even without Carbon', (t) => {
  fresh(t)
  offered('argon')
  setShowLegacyModelsOn(true)
  assert.equal(antigravityTierOffer(hire('argon'), 'argon'), 'offer')
  assert.equal(legacyMark('argon'), ' · legacy')
})

test('SUCCEEDED_LEGACY_TIERS mechanism remains intact; Carbon is hidden by the permanent list instead', async (t) => {
  fresh(t)
  offered('carbon', 'neon')
  assert.equal(optInLegacyHidden('carbon'), true)

  // Verify the SUCCEEDED_LEGACY_TIERS mechanism still works for any configured entry
  SUCCEEDED_LEGACY_TIERS.krypton = 'neon'
  t.after(() => { delete SUCCEEDED_LEGACY_TIERS.krypton })
  offered('krypton')
  let renders = 0
  function Probe() {
    const on = useShowLegacyModels()
    renders++
    return <span>{String(on)}:{String(optInLegacyHidden('krypton'))}</span>
  }
  const v = await mountView(<Probe />, el => el.textContent)
  t.after(() => v.unmount())
  const before = renders
  await inAct(() => { offered('krypton', 'neon') })
  assert.equal(showLegacyModelsOn(), false)
  assert.ok(renders > before, 'a configured successor entry must notify legacy subscribers')
  assert.equal(v.last(), 'false:true')
  const withSuccessor = renders
  await inAct(() => { offered('krypton') })
  assert.ok(renders > withSuccessor)
  assert.equal(v.last(), 'false:false')
  const withoutSuccessor = renders
  await inAct(() => { offered('krypton', 'carbon') })
  assert.equal(renders, withoutSuccessor, 'unrelated conditional tiers should not notify legacy subscribers')
})

test('the legacy toggle names Pro, Flash, Argon, Carbon and Hydrogen, with or without Neon', async (t) => {
  fresh(t)
  offered('argon', 'carbon')
  const v = await mountView(<AccountsPanel toast={noop} close={noop} />, el => el)
  t.after(() => v.unmount())
  await inAct(async () => { await flush(10) })
  const label = () => [...v.el.querySelectorAll('label')]
    .find(el => el.textContent?.includes('Show legacy models'))?.textContent ?? ''
  assert.match(label(), /Show legacy models \(Gemini Pro, Gemini Flash, Gemini Argon, Gemini Carbon, Gemini Hydrogen\)/)
  await inAct(() => { offered('argon', 'carbon', 'neon') })
  assert.match(label(), /Show legacy models \(Gemini Pro, Gemini Flash, Gemini Argon, Gemini Carbon, Gemini Hydrogen\)/)
})
