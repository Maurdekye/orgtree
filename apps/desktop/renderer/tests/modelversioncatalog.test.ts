import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { MODEL_VERSIONS } from '../src/canvas/shared'

declare const __SRC_DIR__: string

// The engine's catalog is what a seat actually runs; the renderer's MODEL_VERSIONS is what the pickers say. They
// drifted once (4.14.4: the engine ran Opus and Sonnet 5.6 while the hire dialog offered "latest (5.5)").
test('every tier\'s model versions in the renderer are the engine catalog\'s, in order', () => {
  const source = readFileSync(path.resolve(__SRC_DIR__, '../../../../engine/rs/orgtree-engine/src/providers/shipped_catalog.json'), 'utf8')
  const { tiers } = JSON.parse(source) as { tiers: { tier: string; versions?: { key: string }[] }[] }
  const catalog = Object.fromEntries(tiers.map(t => [t.tier, (t.versions ?? []).map(v => v.key)]))
  assert.ok(Object.keys(catalog).length > 20, 'the catalog table was read')
  // a tier with one version offers no choice, so the renderer may leave it out; a listed tier must match exactly
  const expected = Object.fromEntries(Object.entries(catalog).filter(([tier, v]) => v.length > 1 || tier in MODEL_VERSIONS))
  assert.deepEqual(MODEL_VERSIONS, expected)
})
