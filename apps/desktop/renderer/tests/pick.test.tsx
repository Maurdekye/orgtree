// pick.test.tsx — THE SEARCHABLE PICKER (USER 2026-12-04 13:01Z, 4.9.0-alpha.1, on a plain dropdown of every agent):
//   "these dropdowns get super unwieldly to work with when there are many agents, make it a "searchable" custom
//    dropdwon component that works somewhat like the @ mention list: show only the top 10 most relevant entries, and
//    allow typing to filter it down. do this for all locations in the app where an agent may be selected."
//   13:34Z, on the contact list of the new-thread form: "same rework for this contact selection menu".
//
//   §1 the top ten, most recently active first; typing narrows; a name that begins with what was typed leads
//   §2 the arrow keys stop at the ends
//   §3 mounted, a choice: a button that opens as a search box; typing filters; Enter or a click picks; Escape closes
//   §4 mounted, free text: the typed text is the value and the list only suggests
//   §5 the Threads tab's node choices carry each node's tier and its latest activity
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs pick
import { inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { useState } from 'react'
import { PICK_MAX, pickMatches, pickMoreLine, pickStep } from '../src/canvas/pick'
import type { PickOption } from '../src/canvas/pick'
import { PickField } from '../src/canvas/pickfield'
import { threadContactOptions, threadNodeOptions } from '../src/canvas/hubthreadsui'

const W = () => document.defaultView!
const many: PickOption[] = Array.from({ length: 25 }, (_, i) => ({ id: `agent-${String(i).padStart(2, '0')}`, kind: 'agent' as const, tier: 'opus', at: i }))

test('§1 the top ten, most recent first; typing narrows; a name that begins with what was typed leads', () => {
  assert.equal(PICK_MAX, 10)
  const all = pickMatches(many, '')
  assert.deepEqual(all.shown.map((o) => o.id), ['agent-24', 'agent-23', 'agent-22', 'agent-21', 'agent-20', 'agent-19', 'agent-18', 'agent-17', 'agent-16', 'agent-15'])
  assert.equal(all.more, 15)
  assert.equal(pickMoreLine(all.more), '15 more: type to narrow')
  assert.equal(pickMoreLine(0), '')
  // typing narrows to what holds every typed word, in the label, the id or the hint
  assert.deepEqual(pickMatches(many, '-07'), { shown: [many[7]], more: 0 })
  assert.deepEqual(pickMatches(many, 'agent 1').shown.length, 10, 'ten of the twelve with a 1 in them (01, 10 to 19, 21)')
  assert.equal(pickMatches(many, 'agent 1').more, 2)
  assert.deepEqual(pickMatches(many, 'nothing-like-it'), { shown: [], more: 0 })
  // begins-with comes before contains, whatever the recency; then the most recent; then the caller's order
  const mixed: PickOption[] = [
    { id: 'threads-fable', at: 9 }, { id: 'fable-a', at: 1 }, { id: 'fable-b', at: 5 }, { id: 'zed', label: 'Fable Zed', at: 0 }, { id: 'opus', hint: 'fable team', at: 100 },
  ]
  assert.deepEqual(pickMatches(mixed, 'fable').shown.map((o) => o.id), ['fable-b', 'fable-a', 'zed', 'opus', 'threads-fable'])
  // entries with no known time keep the caller's order
  assert.deepEqual(pickMatches([{ id: 'b' }, { id: 'a' }, { id: 'c' }], '').shown.map((o) => o.id), ['b', 'a', 'c'])
  // a contact is found by its name or its address
  const contacts: PickOption[] = [{ id: 'alex.3f9c2a', label: 'Alex', hint: 'alex.3f9c2a', kind: 'net' }, { id: 'sam.77aa01', kind: 'net' }]
  assert.deepEqual(pickMatches(contacts, '3f9').shown.map((o) => o.id), ['alex.3f9c2a'])
  assert.deepEqual(pickMatches(contacts, '@net:sam').shown.map((o) => o.id), ['sam.77aa01'])
  // the full form of an address leads to its contact first, as the bare address does (review 2026-12-04: among
  // twelve contacts that all contain the typed text, the qualified form left the one that begins with it out)
  const twelve: PickOption[] = [...Array.from({ length: 11 }, (_, i) => ({ id: `team.zed${i}.aaaaaa`, kind: 'net' as const, at: 50 + i })), { id: 'zed.3f9c2a', kind: 'net' as const, at: 0 }]
  assert.equal(pickMatches(twelve, 'zed').shown[0]!.id, 'zed.3f9c2a', 'POSITIVE CONTROL: the bare prefix')
  assert.equal(pickMatches(twelve, '@net:zed').shown[0]!.id, 'zed.3f9c2a')
  assert.equal(pickMatches(twelve, '@zed').shown[0]!.id, 'zed.3f9c2a')
  assert.equal(pickMatches(twelve, 'net:zed.3f').shown[0]!.id, 'zed.3f9c2a')
})

test('§2 the arrow keys stop at the ends', () => {
  assert.equal(pickStep(0, 'ArrowDown', 3), 1)
  assert.equal(pickStep(2, 'ArrowDown', 3), 2)
  assert.equal(pickStep(0, 'ArrowUp', 3), 0)
  assert.equal(pickStep(-1, 'ArrowDown', 3), 0)
  assert.equal(pickStep(-1, 'ArrowUp', 3), 2)
  assert.equal(pickStep(0, 'ArrowDown', 0), -1)
})

const typeInto = async (el: HTMLInputElement, value: string) => {
  await inAct(() => {
    Object.getOwnPropertyDescriptor(W().HTMLInputElement.prototype, 'value')!.set!.call(el, value)
    el.dispatchEvent(new (W().Event)('input', { bubbles: true }))
  })
}
const key = async (el: Element, k: string) => {
  const ev = new (W().KeyboardEvent)('keydown', { key: k, bubbles: true, cancelable: true })
  await inAct(() => { el.dispatchEvent(ev) })
  return ev
}
const down = async (el: Element) => { await inAct(() => { el.dispatchEvent(new (W().MouseEvent)('mousedown', { bubbles: true, cancelable: true })) }) }
const list = () => document.querySelector('.pick-list')
const names = () => [...document.querySelectorAll('.pick-list .agent-mention-item .agent-mention-name')].map((b) => b.textContent)
const marked = (sel: string) => list()!.querySelector(`${sel} .agent-mention-name`)?.textContent

test('§3 a choice: a button that opens as a search box; typing filters; Enter or a click picks; Escape closes', async (t) => {
  const picked: string[] = []
  function Here() {
    const [v, setV] = useState('')
    return <PickField label="Binder" none="no binder" value={v} options={many} onPick={(o) => { picked.push(o.id); setV(o.id) }} />
  }
  const view = await mountView(<Here />, (el) => el)
  t.after(() => view.unmount())
  const trigger = () => view.el.querySelector<HTMLButtonElement>('button.pick-trigger')
  assert.equal(trigger()!.textContent, 'no binder▾', 'POSITIVE CONTROL: nothing is chosen, and no list is drawn')
  assert.equal(list(), null)
  await inAct(() => { trigger()!.click() })
  const box = () => view.el.querySelector<HTMLInputElement>('input.pick-input')!
  assert.ok(box(), 'opened, the button is a search box')
  assert.equal(box().getAttribute('aria-label'), 'Binder')
  assert.deepEqual(names().slice(0, 3), ['no binder', 'agent-24', 'agent-23'], 'the entry that chooses nothing leads, then the most recent')
  assert.equal(names().length, 11, 'ten entries and the one that chooses nothing')
  assert.match(list()!.querySelector('.pick-more')!.textContent ?? '', /^15 more/)
  assert.ok(list()!.querySelector('.agent-mention-item .tier'), 'an agent wears its tier chip, as in the @ list')
  // typing narrows, and the first match is the marked one
  await typeInto(box(), '07')
  assert.deepEqual(names(), ['agent-07'])
  assert.equal(list()!.querySelector('.pick-more'), null)
  assert.equal(marked('[aria-selected="true"]'), 'agent-07')
  const enter = await key(box(), 'Enter')
  assert.equal(enter.defaultPrevented, true, 'Enter picks; it never submits the form around the picker')
  assert.deepEqual(picked, ['agent-07'])
  assert.equal(list(), null, 'picking closes the list')
  assert.equal(trigger()!.querySelector('.pick-trigger-name')!.textContent, 'agent-07', 'the button names what is chosen')
  assert.equal(document.activeElement, trigger(), 'Enter closed it: the button has the keyboard again')
  // the arrows move the mark, a click (mouse down) picks, and the chosen entry is marked in the list
  await inAct(() => { trigger()!.click() })
  await typeInto(box(), 'agent-0')
  assert.deepEqual(names(), ['agent-09', 'agent-08', 'agent-07', 'agent-06', 'agent-05', 'agent-04', 'agent-03', 'agent-02', 'agent-01', 'agent-00'])
  assert.equal(marked('.pick-chosen'), 'agent-07')
  await key(box(), 'ArrowDown')
  assert.equal(marked('[aria-selected="true"]'), 'agent-08')
  await down(list()!.querySelectorAll('.agent-mention-item')[3]!)
  assert.deepEqual(picked, ['agent-07', 'agent-06'])
  assert.notEqual(document.activeElement, trigger(), 'the mouse picked: focus is not moved for it')
  // Escape closes the list and goes no further (the window around it stays); nothing is picked
  await inAct(() => { trigger()!.click() })
  let reached = false
  const outer = () => { reached = true }
  document.addEventListener('keydown', outer)
  t.after(() => document.removeEventListener('keydown', outer))
  const esc = await key(box(), 'Escape')
  assert.equal(esc.defaultPrevented, true)
  assert.equal(reached, false, 'the key stops at the picker')
  assert.equal(list(), null)
  assert.equal(document.activeElement, trigger(), 'Escape closed it: the button has the keyboard again')
  assert.deepEqual(picked, ['agent-07', 'agent-06'])
  // nothing matches: it says so, and Enter picks nothing
  await inAct(() => { trigger()!.click() })
  await typeInto(box(), 'zzz')
  assert.equal(list()!.querySelector('.pick-empty')!.textContent, 'Nothing matches')
  assert.equal((await key(box(), 'Enter')).defaultPrevented, true)
  assert.deepEqual(picked, ['agent-07', 'agent-06'])
})

test('§4 free text: what is typed is the value, and the list only suggests', async (t) => {
  const contacts: PickOption[] = [{ id: 'alex.3f9c2a', label: 'Alex', hint: 'alex.3f9c2a', kind: 'net' }, { id: 'sam.77aa01', kind: 'net' }]
  const texts: string[] = []
  function Here() {
    const [text, setText] = useState('')
    return <PickField label="Contact" options={contacts} onPick={() => {}} free={{ text, onText: (s) => { texts.push(s); setText(s) }, placeholder: 'contact (hub address)' }} />
  }
  const view = await mountView(<Here />, (el) => el)
  t.after(() => view.unmount())
  const box = view.el.querySelector<HTMLInputElement>('input.pick-input')!
  assert.equal(box.placeholder, 'contact (hub address)')
  assert.equal(list(), null, 'POSITIVE CONTROL: closed until the field is used')
  await inAct(() => { box.focus() })
  assert.deepEqual(names(), ['Alex', 'sam.77aa01'])
  assert.equal(list()!.querySelector('.pick-hint')!.textContent, 'alex.3f9c2a', 'a contact shows its name, then its address')
  assert.equal(list()!.querySelector('.agent-mention-item')!.getAttribute('data-streamer-field'), 'external', 'streamer mode hides a contact here as everywhere')
  // an address nobody lists may be typed in full: Enter is left to the form
  await typeInto(box, 'new.abc123')
  assert.equal(texts.at(-1), 'new.abc123')
  assert.equal(list(), null, 'nothing to suggest: no list')
  assert.equal((await key(box, 'Enter')).defaultPrevented, false)
  // a suggestion is taken with the arrows and Enter, or a click, and becomes the text
  await typeInto(box, 'al')
  assert.deepEqual(names(), ['Alex'])
  assert.equal(list()!.querySelector('[aria-selected="true"]'), null, 'nothing is marked until an arrow marks it')
  await key(box, 'ArrowDown')
  assert.equal((await key(box, 'Enter')).defaultPrevented, true)
  assert.equal(texts.at(-1), 'alex.3f9c2a')
  assert.equal(box.value, 'alex.3f9c2a')
})

test('§5 the Threads tab offers each node with its tier and its latest activity', () => {
  const nodes = [
    { id: 'scout', state: 'live', tier: 'opus', created: '2026-12-01T00:00:00Z', last_status: { at: '2026-12-04T10:00:00Z' } },
    { id: 'queue', state: 'live', kind: 'project', created: '2026-12-02T00:00:00Z' },
    { id: 'kid', state: 'live', tier: 'sol' },
  ]
  const got = threadNodeOptions([{ id: 'kid', project: false }, { id: 'queue', project: true }, { id: 'scout', project: false }], nodes)
  assert.deepEqual(got, [
    { id: 'kid', kind: 'agent', tier: 'sol', hint: undefined, at: 0 },
    { id: 'queue', kind: 'project', tier: 'project', hint: 'project', at: Date.parse('2026-12-02T00:00:00Z') },
    { id: 'scout', kind: 'agent', tier: 'opus', hint: undefined, at: Date.parse('2026-12-04T10:00:00Z') },
  ])
  assert.deepEqual(pickMatches(got, '').shown.map((o) => o.id), ['scout', 'queue', 'kid'], 'the one that worked last leads')
  // contacts: the one the org exchanged mail with last leads; with no mail at all, by address as before
  const people = [{ address: 'alex.3f9c2a', name: 'Alex' }, { address: 'bo.111111', name: null }, { address: 'sam.77aa01', name: null }]
  const recent = threadContactOptions(people, new Map([['sam.77aa01', 20], ['bo.111111', 10]]))
  assert.deepEqual(recent[0], { id: 'alex.3f9c2a', kind: 'net', label: 'Alex', hint: 'alex.3f9c2a', at: 0 })
  assert.deepEqual(pickMatches(recent, '').shown.map((o) => o.id), ['sam.77aa01', 'bo.111111', 'alex.3f9c2a'])
  assert.deepEqual(pickMatches(threadContactOptions(people, new Map()), '').shown.map((o) => o.id), ['alex.3f9c2a', 'bo.111111', 'sam.77aa01'], 'POSITIVE CONTROL: no mail known')
})

test('§6 the arrow keys keep the marked entry in view', async (t) => {
  const view = await mountView(<PickField label="Agent" options={many} onPick={() => {}} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(() => { view.el.querySelector<HTMLButtonElement>('button.pick-trigger')!.click() })
  const box = view.el.querySelector<HTMLInputElement>('input.pick-input')!
  const el = list() as HTMLElement
  // jsdom lays nothing out: give the list a height of three entries of 20 px
  Object.defineProperty(el, 'clientHeight', { value: 60, configurable: true })
  ;[...el.querySelectorAll<HTMLElement>('.agent-mention-item')].forEach((b, i) => {
    Object.defineProperty(b, 'offsetTop', { value: i * 20, configurable: true })
    Object.defineProperty(b, 'offsetHeight', { value: 20, configurable: true })
  })
  assert.equal(el.scrollTop, 0, 'POSITIVE CONTROL: at the top, the first entry marked')
  for (let i = 0; i < 5; i++) await key(box, 'ArrowDown')
  assert.equal(marked('[aria-selected="true"]'), 'agent-19')
  assert.equal(el.scrollTop, 60, 'the sixth entry ends at 120 px: the list shows 60 to 120')
  for (let i = 0; i < 5; i++) await key(box, 'ArrowUp')
  assert.equal(el.scrollTop, 0, 'and back up with it')
  // the mouse marking an entry never scrolls the list under itself
  await key(box, 'ArrowDown'); await key(box, 'ArrowDown'); await key(box, 'ArrowDown')
  assert.equal(el.scrollTop, 20)
  await inAct(() => { el.querySelectorAll('.agent-mention-item')[0]!.dispatchEvent(new (W().MouseEvent)('mouseover', { bubbles: true })) })
  assert.equal(el.scrollTop, 20)
})
