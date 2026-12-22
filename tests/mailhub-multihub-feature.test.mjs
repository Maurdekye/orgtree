// Orgtree starts its mail hub with HUB_MULTIHUB=1 unless the user turned it off, and a hub built
// without the `multihub` feature refuses that. Every build recipe here is a plain
// `cargo build --release` in engine/mailhub, so the pinned hub must have the feature by default.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'

test('the pinned mail hub is built with multi-hub delivery by default', () => {
  const toml = fs.readFileSync(new URL('../engine/mailhub/hub/Cargo.toml', import.meta.url), 'utf8')
  const list = /^default\s*=\s*\[([^\]]*)\]/m.exec(toml)?.[1] ?? ''
  assert.match(list, /"multihub"/)
})
