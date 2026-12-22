// USER 2026-12-01 09:15:44Z m01c92487688f "mark argon as permanently legacy"; 09:16:17Z mc5d4db0ad799 "also dont
// show legacy models that are permanently disabled in the disabled hire tokens when the associated provider
// harness isnt signed in" (@ticket:orgtree/argon-permanently-legacy-legacy-tiers-hidden-not). A legacy tier whose
// harness cannot hire (not signed in, not enabled) LEAVES the hire tokens even with "Show legacy models" on; a
// current tier keeps its greyed token, and so does a legacy tier greyed only because its accounts are spent.
// the harness gives the window its localStorage, where the "Show legacy models" switch lives: without it the
// switch always reads off, and every hide below would pass for the wrong reason
import { installFetch, FakeServer } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import {
  antigravityTierOffer, hireTierChoices, modelTierOffer, setOfferedConditionalTiers, setShowLegacyModelsOn,
} from '../src/canvas/shared'
import type { HireState } from '../src/canvas/shared'
import { QUICK_MODEL_PREFERENCE } from '../src/quickchat'

const offered = (...tiers: string[]) => setOfferedConditionalTiers(tiers.map(tier => ({ tier })))
function legacyOn(t: TestContext) {
  localStorage.clear()
  installFetch(new FakeServer())
  setShowLegacyModelsOn(true)
  assert.equal(localStorage.getItem('orgtree-show-legacy-models'), '1', 'POSITIVE CONTROL: the switch is on')
  offered('argon', 'krypton', 'carbon')
  t.after(() => { offered(); setShowLegacyModelsOn(false) })
}

test('signed out, with "Show legacy models" on: the legacy Gemini tokens are hidden, current ones greyed', (t) => {
  legacyOn(t)
  const h: HireState = { enabled: false, installed: true, reason: 'sign in to Antigravity', signedOut: true,
    previewTiers: ['flash', 'helium', 'pro', 'argon', 'krypton', 'carbon'], offeredTiers: [] }
  for (const legacy of ['flash', 'pro', 'argon', 'carbon']) assert.equal(antigravityTierOffer(h, legacy), 'hide', legacy)
  for (const current of ['helium', 'krypton']) assert.equal(antigravityTierOffer(h, current), 'disable', `POSITIVE CONTROL: ${current}`)
  const listed = hireTierChoices({ antigravityHire: h }).map(c => c.tier)
  assert.deepEqual(['flash', 'pro', 'argon', 'carbon'].filter(x => listed.includes(x)), [], 'the shared hire choices agree')
  assert.ok(listed.includes('helium'), 'POSITIVE CONTROL: a current tier stays, greyed')
})

test('a harness installed but not enabled: legacy tokens hidden there too, by the shared verdict', (t) => {
  legacyOn(t)
  const h: HireState = { enabled: false, installed: true, reason: 'not enabled', offeredTiers: ['argon', 'krypton', 'carbon', 'helium'] }
  for (const legacy of ['flash', 'pro', 'argon', 'carbon']) assert.equal(modelTierOffer('antigravity', h, legacy), 'hide', legacy)
  assert.equal(modelTierOffer('antigravity', h, 'helium'), 'disable', 'POSITIVE CONTROL: current stays greyed')
})

test('POSITIVE CONTROL: a signed-in harness still offers the legacy tiers with the checkbox on', (t) => {
  legacyOn(t)
  const h: HireState = { enabled: true, installed: true, reason: null, offeredTiers: ['argon', 'krypton'] }
  for (const legacy of ['flash', 'pro', 'argon']) assert.equal(antigravityTierOffer(h, legacy), 'offer', legacy)
})

test('Quick chat never defaults to Argon: a legacy tier is no default', () => {
  assert.equal(QUICK_MODEL_PREFERENCE.includes('argon'), false)
})

// USER 2026-12-18 m4d51625d1e65 "mark carbon as legacy again, fully this time, like argon"
test('Quick chat never defaults to Carbon either: a legacy tier is no default', () => {
  assert.equal(QUICK_MODEL_PREFERENCE.includes('carbon'), false)
})
