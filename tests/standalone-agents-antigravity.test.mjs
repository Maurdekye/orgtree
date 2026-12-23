// The agents image pins its Antigravity CLI (standalone/agents/Dockerfile). Orgtree talks to it
// over ACP only from a minimum version on; below it every Gemini agent in the image falls back to
// stream-json, without sound, pictures or compacting. 4.13.0 raised that minimum and the image
// stayed at 1.5.9 until 4.15.0. The pin and the engine's own minimums must agree.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'

const read = file => fs.readFileSync(fileURLToPath(new URL(`../${file}`, import.meta.url)), 'utf8').replace(/\r/g, '')
const dockerfile = read('standalone/agents/Dockerfile')
const arg = name => {
  const found = [...dockerfile.matchAll(new RegExp(`^ARG ${name}=(.*)$`, 'gm'))]
  assert.equal(found.length, 1, `one ARG ${name} with a default`)
  return found[0][1].trim()
}
const parts = version => {
  assert.match(version, /^\d+\.\d+\.\d+$/, `a plain version: ${version}`)
  return version.split('.').map(Number)
}
const below = (a, b) => { for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i] < b[i]; return false }
const minimum = (file, name) => {
  const found = [...read(file).matchAll(new RegExp(`const ${name}: \\(u64, u64, u64\\) = \\((\\d+), (\\d+), (\\d+)\\);`, 'g'))]
  assert.equal(found.length, 1, `${file} has one ${name}`)
  return found[0].slice(1).map(Number)
}

test('the agents image pins an Antigravity that the engine runs over ACP', () => {
  const pinned = arg('AGY_VERSION')
  for (const [file, name] of [
    ['engine/rs/orgtree-engine/src/runtime/agy_acp.rs', 'MIN_AGY_ACP_VERSION'],
    ['engine/rs/orgtree-engine/src/providers/agy_auth.rs', 'MIN_AGY_MULTI_ACCOUNT_VERSION'],
  ]) {
    const min = minimum(file, name)
    assert.ok(!below(parts(pinned), min), `standalone/agents/Dockerfile pins Antigravity ${pinned}, below ${name} ${min.join('.')}: raise AGY_VERSION and AGY_SHA256`)
  }
})

test('the Antigravity pin has a SHA-256, and its comment names the same version', () => {
  assert.match(arg('AGY_SHA256'), /^[0-9a-f]{64}$/)
  assert.ok(dockerfile.includes(`# agy ${arg('AGY_VERSION')}, agy_cli_linux_x64.tar.gz`), 'the comment above the pin names the pinned version')
})