// ownservereffort.test.tsx — THE THINKING LEVEL OF AN AGENT THAT TAKES ONLY ITS OWN (user 2026-12-27 mc50afa1b4a2a:
// a model of the user's own server, and an OpenRouter model, that OpenCode runs). "Nothing sent" is the default and
// "off" is a choice of its own; the organization's default never shows, because it is never sent.
import './harness'
import { createElement, inAct, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { EffortBar } from '../src/canvas/effortbar'
import { effortChangeToast, EffortLevelBadge, OrgDefaultEffort } from '../src/canvas/effort'
import { DEFAULT_EFFORT_LEVELS, levelName, OWN_SERVER_LEVELS } from '../src/canvas/effortlevels'
import { AgentEffortButton, EffortButton } from '../src/canvas/desk'
import { ownEffort, seatEffortLevels, seatHarness } from '../src/canvas/staffingoptions'
import { readQuickChat, rememberEffort, rememberHire } from '../src/quickchat'
import type { CanvasNode } from '../src/canvas/shared'

const bar = (props: Record<string, unknown>) =>
  mountView(createElement(EffortBar, { levels: OWN_SERVER_LEVELS, own: true, inheritLabel: 'Organization default', onSet: () => {}, ...props } as never), (el) => el)

test('with no level picked the bar says that nothing is sent, not the organization default', async (t: TestContext) => {
  const v = await bar({ value: '', level: 'high' })
  t.after(async () => { await v.unmount() })
  assert.equal(v.el.querySelector('.effort-bar-label')!.textContent, 'Nothing sent')
  assert.equal(v.el.querySelector('.effort-bar-pip'), null, 'no level is marked')
  assert.equal(v.el.querySelector('.effort-bar-track')!.getAttribute('aria-valuetext'), 'Nothing sent')
})

test('off is a level of its own, and pressing it again goes back to nothing sent', async (t: TestContext) => {
  const sets: string[] = []
  const v = await bar({ value: 'none', level: 'high', onSet: (l: string) => { sets.push(l) } })
  t.after(async () => { await v.unmount() })
  assert.equal(v.el.querySelector('.effort-bar-label')!.textContent, 'Effort (off)')
  await inAct(async () => {
    const w = v.el.ownerDocument.defaultView as unknown as { KeyboardEvent: typeof KeyboardEvent }
    v.el.querySelector('.effort-bar-track')!.dispatchEvent(new w.KeyboardEvent('keydown', { key: 'Delete', bubbles: true, cancelable: true }))
  })
  assert.deepEqual(sets, [''])
})

test('the bar of every other agent is unchanged', async (t: TestContext) => {
  const v = await bar({ value: '', level: 'high', own: false, levels: DEFAULT_EFFORT_LEVELS })
  t.after(async () => { await v.unmount() })
  assert.equal(v.el.querySelector('.effort-bar-label')!.textContent, 'Organization default (high)')
  assert.equal(levelName('none'), 'none', "a harness's own name stays")
})

test('the message box button shows no inherited level', async (t: TestContext) => {
  const button = (own: boolean, value = '') => mountView(createElement(OrgDefaultEffort.Provider, { value: 'max' },
    createElement(EffortButton, { value, levels: [...OWN_SERVER_LEVELS], own, onSet: () => {} })), (el) => el)
  const [mine, other, off] = [await button(true), await button(false), await button(true, 'none')]
  t.after(async () => { await mine.unmount(); await other.unmount(); await off.unmount() })
  const said = (v: typeof mine) => [v.el.querySelector('.cc-eff-label')!.textContent, v.el.querySelector('button')!.title]
  assert.equal(said(mine)[0], 'effort')
  assert.match(said(mine)[1]!, /^Thinking effort: nothing sent\. /)
  assert.equal(said(other)[0], 'max', 'control: another agent shows the org default')
  assert.equal(said(off)[0], 'off')
})

test('the card tag and the message after a change use the same words', async (t: TestContext) => {
  const v = await mountView(createElement(EffortLevelBadge, { node: { id: 'a', scope: { effort: 'none' } } as unknown as CanvasNode,
    effortLevels: OWN_SERVER_LEVELS, own: true }), (el) => el)
  t.after(async () => { await v.unmount() })
  assert.equal(v.el.querySelector('[data-effort-level]')!.textContent, 'off')
  const next = { effort_delivery: { delivery: 'next_turn', effort: '' } }
  assert.equal(effortChangeToast('a', '', next, true), 'a thinking effort: nothing sent — applies from its next turn')
  assert.equal(effortChangeToast('a', 'none', next, true), 'a thinking effort: off — applies from its next turn')
})

test('which agents take only their own level, and which levels, follows the harness', () => {
  assert.deepEqual(seatEffortLevels('o', 'ls-mine-qwen', null, 'opencode'), ['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'])
  assert.deepEqual(seatEffortLevels('o', 'ls-mine-qwen', null, 'claude-code'), [])
  assert.deepEqual(seatEffortLevels('o', 'or-some-model', null, 'opencode'), ['none', 'low', 'medium', 'high', 'xhigh', 'max'])
  assert.deepEqual(seatEffortLevels('o', 'or-some-model', null, 'claude-code'), ['low', 'medium', 'high', 'xhigh', 'max'], 'no off on another harness')
  assert.equal(ownEffort('o', 'ls-mine-qwen', 'claude-code'), true)
  assert.equal(ownEffort('o', 'or-some-model', 'opencode'), true)
  assert.equal(ownEffort('o', 'or-some-model', 'codex-cli'), false)
  assert.equal(ownEffort('o', 'opus', 'claude-code'), false)
})

test('a harness change counts at once, before the next turn', async (t: TestContext) => {
  const show = (next: string | null, tier = 'ls-mine-qwen') => mountView(createElement(OrgDefaultEffort.Provider, { value: 'max' },
    createElement(AgentEffortButton, { slug: 'o', toast: () => {}, node: { id: 'a', tier, scope: {}, native_tool_harness: 'claude-code',
      next_harness: next } as unknown as CanvasNode })), (el) => el)
  const [before, after, router] = [await show('claude-code'), await show('opencode'), await show('opencode', 'or-some-model')]
  t.after(async () => { await before.unmount(); await after.unmount(); await router.unmount() })
  assert.equal(before.el.querySelector('button'), null, 'control: no level on Claude Code')
  assert.match(after.el.querySelector('button')!.title, /nothing sent/)
  assert.match(router.el.querySelector('button')!.title, /nothing sent/, 'not the organization default')
  assert.equal(seatHarness({ native_tool_harness: 'codex-cli' }), 'codex-cli', 'an engine without the field')
})

test('Quick chat knows which model a remembered level was picked for', () => {
  localStorage.clear()
  rememberEffort('o', 'high', 'opus')
  assert.equal(readQuickChat('o').effort_tier, undefined, 'a level picked for Opus is no own level')
  rememberHire('o', { tier: 'ls-mine-qwen', superior: null, effort: 'none' })
  assert.deepEqual([readQuickChat('o').effort, readQuickChat('o').effort_tier], ['none', 'ls-mine-qwen'])
  rememberEffort('o', 'low')
  assert.equal(readQuickChat('o').effort_tier, undefined, 'a level with no model named belongs to none')
})
