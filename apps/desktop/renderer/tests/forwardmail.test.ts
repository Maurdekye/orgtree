// What the renderer reads of a forwarded mail (canvas/forwardmail.ts): the pure rules.
// USER 2026-11-29 14:39:28Z mb59e62f8fe56; rulings 14:57:14Z m350d24bf7543.
//
// Run:  node apps/desktop/renderer/tests/run.mjs forwardmail

import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import {
  FORWARD_MAX_MESSAGES, forwardBrief, forwardCopyText, forwardedFiles, forwardParty, forwardTargetOf,
  mailForward, ownFiles,
} from '../src/canvas/forwardmail'
import * as forwardModule from '../src/canvas/forwardmail'
import { mailRowCopyText } from '../src/canvas/copytext'

const item = (extra: Record<string, unknown> = {}) =>
  ({ id: 'm1', box: 'user', from: 'lead', to: '@user', at: '2026-11-20T10:00:00.000Z', kind: 'message', text: 'The plan is ready.', files: 0, ...extra })

test('a mail row carries a forward only when it holds messages; anything else is an ordinary mail', () => {
  assert.equal(mailForward(null), null)
  assert.equal(mailForward({}), null)
  assert.equal(mailForward({ forward: 'yes' }), null)
  assert.equal(mailForward({ forward: { note: 'x', items: [] } }), null, 'a mark without messages')
  assert.equal(mailForward({ forward: { note: 'x', items: [{ id: 'm1' }, 7, null] } }), null, 'nothing in it is a message')
  assert.deepEqual(mailForward({ forward: { items: [item(), { nope: true }] } }), { note: '', items: [item()] }, 'a missing note is no note')
  assert.deepEqual(mailForward({ forward: { note: 'see this', items: [item()] } }), { note: 'see this', items: [item()] })
})

test('a forwarded file belongs to its message by index; the rest are the mail\'s own', () => {
  const m = { forward: { note: '', items: [item(), item({ id: 'm2' })] },
    attachments: [{ name: 'a.md', forward: 0 }, { name: 'b.png', forward: 1 }, { name: 'c.txt', forward: 0 }, { name: 'mine.txt' }] }
  assert.deepEqual(forwardedFiles(m, 0).map(a => a.name), ['a.md', 'c.txt'])
  assert.deepEqual(forwardedFiles(m, 1).map(a => a.name), ['b.png'])
  assert.deepEqual(forwardedFiles(m, 2), [])
  assert.deepEqual(ownFiles(m).map(a => a.name), ['mine.txt'])
  // on an ordinary mail every file is its own, whatever a stray index says
  assert.deepEqual(ownFiles({ attachments: [{ name: 'a.md', forward: 0 }, { name: 'b.md' }] }).map(a => a.name), ['a.md', 'b.md'])
  assert.deepEqual(ownFiles({}), [])
})

test('a list row and a quote say the note, or what is forwarded; never the frame an agent reads', () => {
  assert.equal(forwardBrief({}), null, 'an ordinary mail keeps its own line')
  assert.equal(forwardBrief({ forward: { note: 'see this', items: [item()] } }), 'see this')
  assert.equal(forwardBrief({ forward: { note: '  ', items: [item()] } }), 'Forwarded: The plan is ready.')
  assert.equal(forwardBrief({ forward: { note: '', items: [item({ text: '' }), item({ id: 'm2', text: ' second ' })] } }), 'Forwarded: second')
  assert.equal(forwardBrief({ forward: { note: '', items: [item({ text: '' })] } }), 'Forwarded message')
  assert.equal(forwardBrief({ forward: { note: '', items: [item({ text: '' }), item({ id: 'm2', text: '' })] } }), '2 forwarded messages')
})

test('Copy gives each forwarded message under who wrote it, its references, then the note', () => {
  assert.equal(forwardCopyText({}), null)
  const m = { body: '[FORWARDED BY THE USER — the frame]', forward: { note: 'what do you think?', items: [
    item({ refs: ['@ticket:mine/fix-login'] }),
    item({ id: 's1', from: '@user', to: 'worker', at: '2026-11-20T10:02:00.000Z', text: 'thanks' }),
    item({ id: 'ask:q1', label: 'Question', at: '', text: 'Ship it?\n- Yes\n- No' }),
    item({ id: 'n1', from: '@system', text: 'lead was hired' }),
  ] } }
  const text = 'Forwarded from lead (2026-11-20T10:00:00.000Z):\nThe plan is ready.\n@ticket:mine/fix-login\n\n'
    + 'Forwarded from you to worker (2026-11-20T10:02:00.000Z):\nthanks\n\n'
    + 'Question from lead:\nShip it?\n- Yes\n- No\n\n'
    + 'Forwarded from Orgtree (2026-11-20T10:00:00.000Z):\nlead was hired\n\n'
    + 'what do you think?'
  assert.equal(forwardCopyText(m), text)
  // the mail row's Copy is this, not its body
  assert.equal(mailRowCopyText(m), text)
  assert.equal(mailRowCopyText({ body: 'plain' }), 'plain')
  assert.equal(forwardCopyText({ forward: { note: '', items: [item()] } }), 'Forwarded from lead (2026-11-20T10:00:00.000Z):\nThe plan is ready.')
  assert.deepEqual(['@user', 'user', '@system', 'system', 'lead'].map(forwardParty), ['you', 'you', 'Orgtree', 'Orgtree', 'lead'])
})

test('what can be forwarded: a stored message and a question, by identity', () => {
  assert.deepEqual(forwardTargetOf({ mail: { id: 'm1' } }), { kind: 'mail', id: 'm1' })
  assert.equal(forwardTargetOf({ mail: { id: '' } }), null, 'not stored yet')
  assert.equal(forwardTargetOf({ mail: { id: 'm1', retracted: true } }), null, 'taken back')
  assert.equal(forwardTargetOf({ mail: { id: 'm1' } }, { local: true }), null, 'still being sent')
  assert.equal(forwardTargetOf({ mail: { id: 'm1' } }, { moving: true }), null, 'its files are still arriving')
  assert.equal(forwardTargetOf({}), null)
  // a request: only one that asks a question
  assert.deepEqual(forwardTargetOf({ ask: { id: 'q1', question: 'Ship it?' } }), { kind: 'ask', id: 'q1' })
  assert.deepEqual(forwardTargetOf({ ask: { id: 'q2', tabs: [{ kind: 'credits' }, { kind: 'question' }] } }), { kind: 'ask', id: 'q2' })
  assert.deepEqual(forwardTargetOf({ ask: { id: 'q3', questions: [{}] } }), { kind: 'ask', id: 'q3' })
  assert.equal(forwardTargetOf({ ask: { id: 'c1', tabs: [{ kind: 'credits' }, { kind: 'scope' }] } }), null, 'a credit or access request is not forwarded')
  assert.equal(forwardTargetOf({ ask: { id: 'q4', question: 'x' } }, { moving: true }), null)
  // the engine's limits, said before it is asked
  assert.equal(FORWARD_MAX_MESSAGES, 20)
  // a forward goes to any number of chats, one message each (USER 2026-11-30 mfad42ee7fd6e)
  assert.equal('FORWARD_MAX_CHATS' in forwardModule, false)
})
