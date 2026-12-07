import { FakeServer, flush, installFetch, mountView, inAct } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { mailCardContent } from './mailcard.fixture'
import { DeskChat } from '../src/canvas/desk'
import { resetConvos, addPending } from '../src/convo'
import type { CanvasNode } from '../src/canvas/shared'
import type { OpResult } from '../src/types'

test('pending user, agent and notice cards retain their transcript styling and attachments', async t => {
  const server = new FakeServer(); installFetch(server)
  const makeRows = (prefix: string) => ['@user', 'peer', '@system'].map((from, i) => ({
    id: `${prefix}-${i}`, from, kind: i === 2 ? 'notice' : 'message',
    body: `**Message ${i}**`, at: '2026-09-10T12:00:00Z',
    attachments: [{name:'file.txt',path:'outbox/file.txt'}],
  }))
  server.pending_mail.push(...makeRows('pend'))
  server.messages.push({role:'user',text:'',seq:1,segments:[{kind:'mail',rows:makeRows('done')}]})
  const node = {id:'worker',state:'live',tier:'haiku',children:[],seat:1,grant:0,free:0,
    scope:{tools:{},add_dirs:[]},model_id:'haiku'} as CanvasNode
  const view = await mountView(<DeskChat node={node} map={new Map([[node.id,node]])}
    op={() => Promise.resolve({} as OpResult)} slug='pending-style' toast={() => {}} bare />, el => el)
  t.after(async () => {await view.unmount();resetConvos()})
  await inAct(async () => {await flush()})
  const pending = [...view.el.querySelectorAll('.pendrow .turn-mail')]
  const delivered = [...view.el.querySelectorAll('.typed-input .turn-mail')]
  assert.equal(pending.length,3);assert.equal(delivered.length,3)
  for(let i=0;i<3;i++) {
    assert.equal(pending[i].className,delivered[i].className)
    // React's accessibility IDs are unique per mounted instance. The pending
    // chrome (delivery receipt / retract ✕, riding the metadata strip since
    // 2026-09-10) and checked display:contents selection boundaries are set
    // aside before the exact comparison of all card content and styling.
    const canonical = (el: Element) => {
      const clone = mailCardContent(el)
      return clone.innerHTML.replace(/:r[0-9a-z]+:/g, ':react-id:')
    }
    assert.equal(canonical(pending[i]),canonical(delivered[i]))
    assert.ok(pending[i].querySelector('header.turn-mail-head'))
    assert.ok(pending[i].querySelector('.attach-row a[download="file.txt"]'))
  }
  assert.equal(view.el.querySelectorAll('.pendrow button[title="retract (undelivered)"]').length,3)
  assert.ok(pending[2].classList.contains('passive'))
  await inAct(async () => {addPending('pending-style','worker','Local send');await flush()})
  const ghost = view.el.querySelector('.pendghost .turn-mail')
  assert.ok(ghost?.querySelector('header.turn-mail-head'))
  assert.match(ghost?.textContent ?? '', /Local send/)
  assert.ok(view.el.querySelector('.pendghost .ghost-acts button'))
})

test('typed and legacy pending and delivered mail all use the Message card', async t => {
  const server = new FakeServer(); installFetch(server)
  const body = 'this is not the same.'
  const row = { id:'mt', from:'@user', kind:'message', body, at:'2026-09-10T13:19:58Z' }
  const ev = { v:1, variant:'ordinary.message', actor:{kind:'user', id:'@user'},
    object:null, engine_authored:false, body }
  server.pending_mail.push({ ...row, id:'mp', ev } as never)
  server.messages.push({ role:'user', text:'', seq:1, segments:[{kind:'mail', rows:[row]}] } as never)
  // Typed delivery is the reference appearance from the user's screenshots.
  server.messages.push({ role:'user', text:'', seq:2,
    segments:[{kind:'mail', rows:[{ ...row, id:'mc', ev }]}] } as never)
  const node = {id:'worker',state:'live',tier:'haiku',children:[],seat:1,grant:0,free:0,
    scope:{tools:{},add_dirs:[]},model_id:'haiku'} as CanvasNode
  const view = await mountView(<DeskChat node={node} map={new Map([[node.id,node]])}
    op={() => Promise.resolve({} as OpResult)} slug='pending-typed' toast={() => {}} bare />, el => el)
  t.after(async () => {await view.unmount();resetConvos()})
  await inAct(async () => {await flush()})
  const pend = view.el.querySelector('.pendrow .turn-mail[data-mail-id="mp"]')
  const done = view.el.querySelector('.typed-input .turn-mail[data-mail-id="mt"]')
  const control = view.el.querySelector('.typed-input .turn-mail[data-mail-id="mc"]')
  assert.ok(pend && done && control, 'all three cards rendered')
  assert.ok(control!.classList.contains('event-card'),
    'CONTROL: a typed ev really does dress a card — otherwise this test is vacuous')
  assert.ok(pend!.classList.contains('event-card'), 'pending keeps the Message card')
  assert.equal(pend!.className, done!.className)
  const canonical = (el: Element) => {
    const clone = mailCardContent(el)
    // Transport provenance attributes differ; the card DOM and paint do not.
    for (const c of clone.querySelectorAll('[data-actor-kind]')) c.removeAttribute('data-actor-kind')
    for (const c of clone.querySelectorAll('strong[title^="Recorded mail kind:"]')) c.removeAttribute('title')
    return clone.innerHTML.replace(/:r[0-9a-z]+:/g, ':react-id:').replace(/data-mail-id="m[ptc]"/g, '')
  }
  assert.equal(done!.getAttribute('data-event-variant'), null, 'legacy is never labelled typed')
  assert.equal(control!.getAttribute('data-event-variant'), 'ordinary.message', 'typed positive control')
  assert.equal(canonical(pend!), canonical(done!))
  assert.equal(canonical(pend!), canonical(control!))
  // Mutation controls on the real rendered card: transparent normalization
  // must not excuse a layout box, missing selection boundary or changed text.
  const changed = control!.cloneNode(true) as HTMLElement
  const surface = changed.querySelector<HTMLElement>('.selection-source')
  assert.ok(surface, 'typed delivery retains a selectable body')
  surface.style.display = 'block'
  assert.throws(() => canonical(changed), /selection wrapper must remain layout-transparent/)
  surface.style.display = 'contents'
  surface.removeAttribute('data-selection-source')
  assert.throws(() => canonical(changed), /selection wrapper keeps its source marker/)
  surface.setAttribute('data-selection-source', '')
  const prose = changed.querySelector('.event-prose')
  assert.ok(prose, 'typed body content exists')
  prose.textContent = 'different body'
  assert.notEqual(canonical(pend!), canonical(changed), 'body changes still break parity')
})
