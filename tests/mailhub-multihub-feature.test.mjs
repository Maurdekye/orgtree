// Delivery through several hubs is always available in this computer's hub (user 2026-12-25 m6375615f9f38).
// Orgtree passes no setting for it, and every build recipe here is a plain `cargo build --release` in
// engine/mailhub: the pinned hub either has it without a `multihub` feature, or has that feature by default.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'

test('the pinned mail hub is built with multi-hub delivery', () => {
  const toml = fs.readFileSync(new URL('../engine/mailhub/hub/Cargo.toml', import.meta.url), 'utf8')
  const list = /^default\s*=\s*\[([^\]]*)\]/m.exec(toml)?.[1] ?? ''
  if (/^multihub\s*=/m.test(toml)) assert.match(list, /"multihub"/)
})
