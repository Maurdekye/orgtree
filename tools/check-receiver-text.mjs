// Offline fixture check only. These inputs use arrays, strings and nulls.
// The engine adapter must use Mail hub's shared wire implementation.
import assert from 'node:assert/strict';
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync } from 'node:fs';

const dir = new URL('../engine/rs/orgtree-engine/src/net/', import.meta.url);
const read = name => readFileSync(new URL(name, dir), 'utf8');
const sha = input => createHash('sha256').update(input).digest('hex');
const { config, recipe, cases } = JSON.parse(read('receiver-text-v1.json'));
const wire = JSON.parse(read('routing-wire-v1.json'));
const { from, to, pins } = config;

function signed(key, bytes, signature) {
  const pub = createPublicKey({ format: 'jwk', key: { kty: 'OKP', crv: 'Ed25519', x: key } });
  return verify(null, Buffer.from(bytes), pub, Buffer.from(signature, 'base64url'));
}
for (const reference of [wire.fact, wire.rotation]) {
  assert.equal(JSON.stringify(reference.input), reference.canonical);
  assert(signed(reference.public_key, reference.canonical, reference.signature));
}

// Keep the disposable org and peer in sync with cancel_recipient_tests.rs.
const world = read('cancel_recipient_tests.rs');
for (const [role, party] of [['SENDER', from], ['RECIPIENT', to]]) {
  const value = field => world.match(new RegExp(`const ${role}_${field}: &str = "([^"]+)"`))[1];
  assert.equal(value('SLUG'), party.slug);
  assert.equal(sha(`orgtree-picture-owner-v1\0${party.slug}\0${sha(value('SECRET'))}`), party.owner);
}

assert.equal(pins.length, 2);
assert.notEqual(pins[0].hub_id, pins[1].hub_id);
assert.notEqual(pins[0].public_key, pins[1].public_key);
assert.deepEqual(cases.map(c => c.body_bytes), [65536, 65537]);
for (const [index, sample] of cases.entries()) {
  const { envelope: m, copies } = sample;
  assert.equal(m.from, from.slug);
  assert.equal(m.to, to.slug);
  assert.deepEqual(m.attachments, []);
  assert.equal(m.conversation, index ? 'thread:review' : 'main');
  assert.equal(m.thread, index ? 'review' : undefined);
  assert.equal(m.thread_id, index ? m.thread : 'opaque-main');
  assert.deepEqual(copies.map(c => c.thread_ref), index ? ['42', '83'] : [undefined, undefined]);
  const text = recipe.repeat.repeat(recipe.count) + sample.suffix;
  const bytes = Buffer.from(text);
  assert.equal(bytes.length, sample.body_bytes);
  assert.equal(sha(bytes), sample.body_sha256);
  const digest = (body, opaque) => sha(JSON.stringify([
    'mailhub/content/v1', from.owner, to.owner, m.conversation, m.id, m.kind,
    m.sent_at, opaque, m.reply_to ?? null, m.meta ?? null, sha(body), [],
  ]));
  const opaque = m.thread ? null : m.thread_id;
  assert.equal(digest(bytes, opaque), m.content_digest);
  assert.notEqual(digest(bytes, index ? m.thread_id : null), m.content_digest);
  const preview = [...text].slice(0, 20000).join('');
  assert.notEqual(digest(preview, opaque), m.content_digest);
  const altered = Buffer.from(bytes);
  altered[altered.length - 1] ^= 1;
  assert.notEqual(digest(altered, opaque), m.content_digest);
  for (const [i, { fact: f }] of copies.entries()) {
    const pin = pins[i];
    assert.equal(f.hub_id, pin.hub_id);
    assert.equal(f.key_version, pin.key_version);
    assert.equal(f.id, m.id);
    assert.equal(f.from_owner, from.owner);
    assert.equal(f.to_owner, to.owner);
    assert.equal(f.content_digest, m.content_digest);
    const input = JSON.stringify(['mailhub/fact/v1', f.hub_id, f.name, f.id,
      f.from_owner, f.to_owner, f.content_digest, f.accepted_at, f.key_version]);
    assert(signed(pin.public_key, input, f.signature));
    assert(!signed(pins[1 - i].public_key, input, f.signature));
  }
}
console.log('Verified two text bodies, four holder signatures, frozen fact and rotation, and negative controls.');
