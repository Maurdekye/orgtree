// titanium.test.tsx — Gemini Titanium is a conditional Antigravity tier: no chooser offers it until the payload's
// Antigravity rows list it, which the engine does only while agy lists a Titanium model (USER 2026-12-16
// m1a4cebc3624c, meaf051b9b61a "Conditional tier now"). Same rendering as the other Gemini tiers.
import { FakeServer, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import {
  ANTIGRAVITY_TIERS, ANTIGRAVITY_TIER_SEAT, antigravityTierOffer,
  CONDITIONAL_ANTIGRAVITY_TIERS, conditionalTierHidden, setOfferedConditionalTiers,
  TIER_LETTER, USER, isOptInLegacy,
} from '../src/canvas/shared'
import type { CanvasNode, HireState } from '../src/canvas/shared'
import { NodeSquare } from '../src/canvas/cards'

declare const __SRC_DIR__: string
const noop = () => {}
const SEATS = { haiku: 1, sonnet: 2, opus: 4, fable: 10, 'gpt-reserve': 0.2,
  luna: 0.1, terra: 2, sol: 2, astra: 10, hydrogen: 1, pro: 2, titanium: 4 }
const ON: HireState = { enabled: true, installed: true, reason: null }
const google = (titanium: boolean): HireState =>
  ({ ...ON, offeredTiers: titanium ? ['hydrogen', 'titanium'] : ['hydrogen'] })

function fresh(t: TestContext) {
  localStorage.clear()
  installFetch(new FakeServer())
  setOfferedConditionalTiers([])
  t.after(() => setOfferedConditionalTiers([]))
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

test('titanium is a conditional Antigravity tier at Carbon\'s seat', (t: TestContext) => {
  fresh(t)
  assert.ok(ANTIGRAVITY_TIERS.includes('titanium'))
  assert.ok(CONDITIONAL_ANTIGRAVITY_TIERS.includes('titanium'))
  assert.equal(TIER_LETTER.titanium, 'T')
  assert.equal(ANTIGRAVITY_TIER_SEAT.titanium, ANTIGRAVITY_TIER_SEAT.carbon, 'Carbon\'s seat, an estimate')
  assert.equal(antigravityTierOffer(null, 'titanium'), 'hide')
  assert.equal(antigravityTierOffer(google(false), 'titanium'), 'hide')
  assert.equal(antigravityTierOffer(google(true), 'titanium'), 'offer')
  assert.equal(antigravityTierOffer({ ...google(true), enabled: false }, 'titanium'), 'disable')
  assert.equal(conditionalTierHidden('titanium'), true)
  setOfferedConditionalTiers([{ tier: 'titanium' }])
  assert.equal(conditionalTierHidden('titanium'), false)
  assert.equal(isOptInLegacy('titanium'), false)
})

function card(node: CanvasNode, antigravityHire: HireState) {
  return mountView(
    <NodeSquare node={node as Parameters<typeof NodeSquare>[0]['node']}
      pos={{ x: 0, y: 0 }} lod="norm" focused={false}
      dragging={false} isDrop={false} seats={SEATS}
      map={new Map()} op={() => Promise.resolve({} as never)} slug="org"
      toast={noop} pxc={1} zoom={1}
      onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop}
      onConfig={noop} onInbox={noop} onLineage={noop} onOpenDoc={noop}
      onRecenter={noop} onJump={noop} cascadeAlloc
      maxTop={100} onMailLink={noop}
      onDragStart={noop} onDragMove={noop} onDragEnd={noop}
      onDragCancel={noop}
      claudeHire={ON} codexHire={ON} antigravityHire={antigravityHire} onNoHarness={noop} />,
    (el) => el)
}

test('canvas hire chips: no Titanium chip until the payload offers it', async (t: TestContext) => {
  fresh(t)
  const chip = (el: HTMLElement, tier: string) =>
    [...el.querySelectorAll<HTMLButtonElement>('.hsof button')].find((b) => hasClass(b, 't-' + tier))
  const off = await card(agent(), google(false))
  t.after(() => off.unmount())
  assert.ok(chip(off.el, 'hydrogen'), 'positive control: the Antigravity row rendered')
  assert.equal(Boolean(chip(off.el, 'titanium')), false)
  await off.unmount()
  const on = await card(agent(), google(true))
  t.after(() => on.unmount())
  const ti = chip(on.el, 'titanium')
  assert.ok(ti, 'no Titanium chip once the payload offers it')
  assert.equal(ti!.textContent, 'T')
})

test('Titanium has a colour on every Gemini surface', () => {
  const sheet = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  assert.match(sheet, /--tier-titanium:\s*#a7b0b9;/i)
  for (const sel of ['.chip.agents b.t-titanium', '.sq.tier-titanium', '.sq.mini.tier-titanium',
    '.sq.prov-google.desk.tier-titanium', '.tier.t-titanium', '.hsof button.t-titanium']) {
    assert.ok(sheet.includes(sel + ' {'), `missing ${sel}`)
  }
  assert.match(sheet, /:root:is\(\.contrast-light, \.contrast-solarized-light\) \.hsof button\.t-titanium \{\s*color: var\(--tier-titanium\); background: #313131;\s*\}/,
    'its own colour on the dark backing of the light themes')
})
