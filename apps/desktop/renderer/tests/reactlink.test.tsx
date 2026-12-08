// reactlink.test.tsx — an orgtree_react tool row links to the message it reacts to (USER 2026-12-08 16:53:33Z
// mf69622e58745 "orgtree_react tool calls should have an inline link to the message they're reacting to"; docket
// transcript-orgtree-react-tool-rows-link-inline-t). The id becomes the app's one mail link (MailRefChip), resolved in the
// reacting agent's mailbox, else the org mailbox, with the emoji beside it; an id neither box holds stays plain text.
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs reactlink

import test from 'node:test'
import assert from 'node:assert/strict'
import { flush, inAct, mountView } from './harness'
import { ToolChip } from '../src/canvas/desk'
import type { ToolChip as ToolEvent } from '../src/types'

let seq = 0
/** mail lookups answer from `boxes` ("node:<agent>" or "org"), "not found" otherwise */
function backend(t: test.TestContext, boxes: Record<string, Record<string, unknown>>) {
  const saved = globalThis.fetch, asked: string[] = []
  globalThis.fetch = (async input => {
    const url = new URL(String(input), 'http://test')
    const m = /\/mail\/(user|org|node)\/([^/?]+)/.exec(url.pathname)
    const key = m ? (m[1] === 'node' ? `node:${url.searchParams.get('node')}` : m[1]) : ''
    if (m) asked.push(key)
    const mail = m ? boxes[key] : undefined
    return new Response(JSON.stringify(mail && mail.id === decodeURIComponent(m![2]) ? { found: true, mail } : { found: false, mail: null }), { status: 200 })
  }) as typeof fetch
  t.after(() => { globalThis.fetch = saved })
  return asked
}
const result = (id: string, emoji: string, active = true) =>
  JSON.stringify({ ok: true, message_id: id, emoji, active, changed: true, reactions: [] }) + 'execution time: 11.404ms'
async function row(t: test.TestContext, tool: ToolEvent) {
  const opened: unknown[] = []
  const v = await mountView(<ToolChip t={tool} slug="org" nid="reactor" onMailLink={m => opened.push(m)} />, el => el)
  t.after(() => v.unmount())
  await inAct(async () => { await flush(10) })
  return { el: v.el, opened }
}

test('§1 a reaction on a message in the agent\'s own mailbox shows the mail link and the emoji', async t => {
  const id = 'mreact' + ++seq
  backend(t, { 'node:reactor': { id, from: 'boss', at: '2026-12-08T16:00:00Z', body: 'Integrated the switchboard change', kind: 'message' } })
  const { el, opened } = await row(t, { id: 'r1', name: 'mcp__orgtree__orgtree_react', arg: id, result: result(id, '👍') })
  const chip = el.querySelector<HTMLElement>('.ref-chip.ref-mail')
  assert.ok(chip, 'the message id is the mail link')
  assert.equal(chip!.textContent, 'Integrated the switc…', 'named by the message, like every mail link')
  assert.equal(el.querySelector('.targ')?.textContent?.includes(id) ?? false, false, 'the raw id is not also shown')
  assert.equal(el.querySelector('.react-emoji')?.textContent, '👍', 'the emoji beside the link')
  await inAct(async () => { chip!.click(); await flush(2) })
  assert.deepEqual(opened, [{ id, to: 'reactor' }], 'opens the message in the reacting agent\'s mailbox')
})

test('§2 an org-mailbox message resolves in the org mailbox; a removal links the same way', async t => {
  const id = 'mreact' + ++seq
  backend(t, { org: { id, from: '@net:someone', at: '2026-12-08T16:00:00Z', body: 'Outside hello there friend', kind: 'message' } })
  const { el, opened } = await row(t, { id: 'r2', name: 'orgtree_react', arg: id, result: result(id, '👀', false) })
  const chip = el.querySelector<HTMLElement>('.ref-chip.ref-mail')
  assert.ok(chip, 'the org mailbox holds it: linked'); assert.ok(!chip!.classList.contains('ref-absent'))
  assert.equal(el.querySelector('.react-emoji')?.textContent, '👀')
  await inAct(async () => { chip!.click(); await flush(2) })
  assert.equal(opened.length, 1); assert.equal((opened[0] as { id: string }).id, id)
  assert.ok(String((opened[0] as { to: string }).to).startsWith('@'), 'routed to the org mailbox')
})

test('§3 an id no box holds stays plain text, as before', async t => {
  const id = 'mreact' + ++seq
  backend(t, {})
  const { el } = await row(t, { id: 'r3', name: 'mcp__orgtree__orgtree_react', arg: id, result: result(id, '👍') })
  assert.equal(el.querySelector('.ref-chip.ref-mail'), null, 'no link to nothing')
  assert.ok(el.querySelector('.targ')?.textContent?.includes(id), 'the id as plain text')
})

test('§4 other tools and failed reactions are unchanged', async t => {
  const id = 'mreact' + ++seq
  const asked = backend(t, { 'node:reactor': { id, from: 'boss', at: '2026-12-08T16:00:00Z', body: 'x', kind: 'message' } })
  const failed = await row(t, { id: 'r4', name: 'orgtree_react', arg: id, error: 'no such message' })
  assert.equal(failed.el.querySelector('.ref-chip.ref-mail'), null)
  const other = await row(t, { id: 'r5', name: 'orgtree_inbox', arg: id })
  assert.equal(other.el.querySelector('.ref-chip.ref-mail'), null)
  assert.deepEqual(asked, [], 'no lookups for rows that are not successful reactions')
})

// build-sol bounce me527afbb2e55: the row's line is the input's FIRST string, so {"emoji":"👍","message_id":…} gives the line
// "👍". The fallback is the result's id, never that line, and the emoji shows once.
test('§5 an emoji-first call whose message no box holds keeps the result\'s id as plain text, emoji once', async t => {
  const id = 'mreact' + ++seq
  const asked = backend(t, {})
  const { el } = await row(t, { id: 'r6', name: 'mcp__orgtree__orgtree_react', arg: '👍', result: result(id, '👍') })
  assert.equal(el.querySelector('.ref-chip.ref-mail'), null)
  assert.equal(el.querySelector('.targ')?.textContent?.trim(), id, 'the id the result names, not the summary line')
  assert.equal([...(el.querySelector('.tline')?.textContent ?? '').matchAll(/👍/g)].length, 1, 'the emoji once')
  assert.ok(asked.every(box => box === 'node:reactor' || box === 'org') && asked.length >= 1, JSON.stringify(asked))
})

test('§6 an emoji-first call with no result to read is not taken for an id', async t => {
  const asked = backend(t, {})
  const { el } = await row(t, { id: 'r7', name: 'orgtree_react', arg: '👍' })
  assert.equal(el.querySelector('.ref-chip.ref-mail'), null)
  assert.deepEqual(asked, [], 'the emoji is never looked up as a message')
})
