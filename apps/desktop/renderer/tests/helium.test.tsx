// helium.test.tsx — Gemini Helium is a light conditional Antigravity tier: no chooser offers it until the payload's
// Antigravity rows list it, which the engine does only while agy lists `gemini-helium` (USER 2026-12-18
// m95b52e782358 "light hydrogen tier model. it likely replaces hydrogen, but dont replace it yet. only wben listed").
// Hydrogen's seat, and since USER 2026-12-22 m6d3676ab0671 ("also please mark hydrogen as legacy") its successor. Same rendering as the other Gemini tiers.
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
  luna: 0.1, terra: 2, sol: 2, astra: 10, hydrogen: 1, pro: 2, krypton: 2, helium: 1 }
const ON: HireState = { enabled: true, installed: true, reason: null }
const google = (helium: boolean): HireState =>
  ({ ...ON, offeredTiers: helium ? ['krypton', 'helium'] : ['krypton'] })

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

test('helium is a conditional Antigravity tier at the seat of Hydrogen, and replaces it', (t: TestContext) => {
  fresh(t)
  assert.ok(ANTIGRAVITY_TIERS.includes('helium'))
  assert.ok(CONDITIONAL_ANTIGRAVITY_TIERS.includes('helium'))
  assert.equal(ANTIGRAVITY_TIERS.indexOf('helium'), ANTIGRAVITY_TIERS.indexOf('hydrogen') + 1, 'right after Hydrogen')
  assert.equal(TIER_LETTER.helium, 'E')
  assert.equal(ANTIGRAVITY_TIER_SEAT.helium, ANTIGRAVITY_TIER_SEAT.hydrogen, 'the seat of Hydrogen: the same $1.50 input price')
  assert.equal(antigravityTierOffer(null, 'helium'), 'hide')
  assert.equal(antigravityTierOffer(google(false), 'helium'), 'hide')
  assert.equal(antigravityTierOffer(google(true), 'helium'), 'offer')
  assert.equal(antigravityTierOffer({ ...google(true), enabled: false }, 'helium'), 'disable')
  assert.equal(conditionalTierHidden('helium'), true)
  setOfferedConditionalTiers([{ tier: 'helium' }])
  assert.equal(conditionalTierHidden('helium'), false)
  assert.equal(isOptInLegacy('helium'), false)
  // Hydrogen is legacy now; it still waits on no list
  assert.ok(!CONDITIONAL_ANTIGRAVITY_TIERS.includes('hydrogen'))
  assert.equal(isOptInLegacy('hydrogen'), true)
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

test('canvas hire chips: no Helium chip until the payload offers it', async (t: TestContext) => {
  fresh(t)
  const chip = (el: HTMLElement, tier: string) =>
    [...el.querySelectorAll<HTMLButtonElement>('.hsof button')].find((b) => hasClass(b, 't-' + tier))
  const off = await card(agent(), google(false))
  t.after(() => off.unmount())
  assert.ok(chip(off.el, 'krypton'), 'positive control: the Antigravity row rendered')
  assert.equal(Boolean(chip(off.el, 'hydrogen')), false, 'Hydrogen does not stand in for it')
  assert.equal(Boolean(chip(off.el, 'helium')), false)
  await off.unmount()
  const on = await card(agent(), google(true))
  t.after(() => on.unmount())
  const he = chip(on.el, 'helium')
  assert.ok(he, 'no Helium chip once the payload offers it')
  assert.equal(he!.textContent, 'E')
  assert.equal(Boolean(chip(on.el, 'hydrogen')), false, 'legacy Hydrogen is not beside it')
})

test('Helium has a colour on every Gemini surface', () => {
  const sheet = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  assert.match(sheet, /--tier-helium:\s*#ffb6c1;/i)
  for (const sel of ['.chip.agents b.t-helium', '.sq.tier-helium', '.sq.mini.tier-helium',
    '.sq.prov-google.desk.tier-helium', '.tier.t-helium', '.hsof button.t-helium']) {
    assert.ok(sheet.includes(sel + ' {'), `missing ${sel}`)
  }
  assert.match(sheet, /:root:is\(\.contrast-light, \.contrast-solarized-light\) \.hsof button\.t-helium \{\s*color: var\(--tier-helium\); background: #313131;\s*\}/,
    'its own colour on the dark backing of the light themes')
})
