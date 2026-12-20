// Offline fixture check only. Digest inputs use arrays, strings, small integers and nulls.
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
  checkFacts(m, copies, pins);
}

function checkFacts(m, copies, trusted) {
  assert.equal(copies.length, 2);
  for (const [i, { fact: f }] of copies.entries()) {
    const pin = trusted[i];
    assert.equal(f.hub_id, pin.hub_id);
    assert.equal(f.key_version, pin.key_version);
    assert.equal(f.id, m.id);
    assert.equal(f.from_owner, from.owner);
    assert.equal(f.to_owner, to.owner);
    assert.equal(f.content_digest, m.content_digest);
    const input = JSON.stringify(['mailhub/fact/v1', f.hub_id, f.name, f.id,
      f.from_owner, f.to_owner, f.content_digest, f.accepted_at, f.key_version]);
    assert(signed(pin.public_key, input, f.signature));
    assert(!signed(trusted[1 - i].public_key, input, f.signature));
  }
}

// A body GET precedes file downloads. Only the ordered file descriptors
// enter the file array. Equal descriptors can have one or two local handles.
const mixed = JSON.parse(read('receiver-files-v1.json'));
assert.equal(mixed.pins.length, 2);
assert.equal(new Set([...pins, ...mixed.pins].map(p => p.hub_id)).size, 4);
assert.deepEqual(mixed.samples.map(s => s.files), [[1], [0, 1, 2, 1]]);
const payloads = mixed.payloads.map(({ name, base64url }) => {
  const bytes = Buffer.from(base64url, 'base64url');
  assert.equal(bytes.toString('base64url'), base64url);
  return [name, bytes.length, sha(bytes)];
});
assert.equal(payloads[0][0], 'message.txt');
assert.deepEqual(payloads[0].slice(1), wire.input.at(-1)[0].slice(1));
assert.equal(payloads[2][1], 0);
for (const [index, sample] of mixed.samples.entries()) {
  const { envelope, copies, body_sha256 } = cases[index];
  const { id, files, content_digest, holders } = sample;
  const bodyHash = index ? body_sha256 : sha('');
  const digest = rows => sha(JSON.stringify([
    'mailhub/content/v1', from.owner, to.owner, envelope.conversation, id, envelope.kind,
    envelope.sent_at, index ? null : envelope.thread_id, null, null, bodyHash, rows,
  ]));
  const rows = files.map(k => payloads[k]);
  assert.equal(digest(rows), content_digest);
  assert.notEqual(digest(rows.slice(0, -1)), content_digest);
  if (index) {
    assert.notEqual(digest([...rows].reverse()), content_digest);
    assert.notEqual(digest([['message.txt', cases[index].body_bytes, bodyHash], ...rows]), content_digest);
    const changed = rows.map(row => [...row]);
    changed[1][2] = sha(Buffer.alloc(changed[1][1]));
    assert.notEqual(digest(changed), content_digest);
  }
  const seen = new Set();
  const expanded = holders.map(({ handles, signature }, i) => {
    assert.equal(handles.length, rows.length);
    const local = new Map();
    for (const [j, handle] of handles.entries()) {
      assert.match(handle, /^[a-f0-9]{32}$/);
      assert(!seen.has(handle));
      if (local.has(handle)) assert.deepEqual(local.get(handle), rows[j]);
      local.set(handle, rows[j]);
    }
    assert.equal(local.size, index ? 3 + i : 1);
    for (const handle of local.keys()) seen.add(handle);
    assert.equal(digest(handles.map(h => local.get(h))), content_digest);
    const { hub_id, key_version } = mixed.pins[i];
    return { fact: { ...copies[i].fact, hub_id, key_version, id, content_digest, signature } };
  });
  checkFacts({ id, content_digest }, expanded, mixed.pins);
}
console.log('Verified two text and two file cases, eight direct signatures, frozen fact and rotation, and negative controls.');
