// listenerpreview.test.tsx - the Mail tab listeners' Mail and Ack previews are one line, so their link's hover carries the
// whole text (docket project-desk-listeners-tab-table-rows-bunch-up-a): before the hover's fresh read as the native title,
// and during it as the first line the read keeps (data-mail-action-label, objecttooltip.ts).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs listenerpreview
import test from 'node:test'
import assert from 'node:assert/strict'
import { flush, inAct, mountView } from './harness'
import { MailListenersView } from '../src/canvas/maillisteners'
import type { FinishedJob, WorkingJob } from '../src/canvas/maillisteners'
import { DeskDogsProvider } from '../src/canvas/deskdogs'
import { mailListenerState } from '../src/canvas/listeners'
import type { CanvasNode, OpResult } from '../src/canvas/shared'
import type { Watchdog } from '../src/types'

const noop = () => {}
const node = (id: string): CanvasNode => ({ id, title: id, parent: id === 'iq' ? 'boss' : id === 'boss' ? null : 'iq', state: 'live',
  tier: id === 'iq' ? 'project' : 'haiku', kind: id === 'iq' ? 'project' : 'agent', model_id: '', children: [], seat: 0, grant: 0,
  free: 0, scope: { tools: {}, add_dirs: [] }, configured_scope: { tools: {}, add_dirs: [] } } as unknown as CanvasNode)
const map = new Map<string, CanvasNode>(['boss', 'iq', 'integrator-7'].map((id) => [id, node(id)]))
const dog = { id: 'integrator-7/take-jobs', owner: 'integrator-7', name: 'take-jobs', kind: 'fair_queue', target: 'iq', interval_s: 5,
  state: 'armed', at: '2026-12-04T07:00:00.000Z', fired: 3, once: false, spent: false } as Watchdog
const fq = { id: 'integrator-7/take-jobs', owner: 'integrator-7', name: 'take-jobs', kind: 'fair_queue' as const, once: false, state: 'armed', gone: false }
const JOB = 'INTEGRATION JOB item: @item:orgtree/project-desk-listeners-tab-table-rows-bunch-up-a implementer: @desk-parity-opus'
const ACK = 'ACK GREEN hand-in for the inherited audience badges, receipt verification.json'
const working: WorkingJob[] = [{ mail: 'm1', gist: JOB, copy: 'c1', agent: 'integrator-7', dog: fq, attempts: 1,
  waited_from: '2026-12-04T07:55:00.000Z', held_at: '2026-12-04T08:00:00.000Z' }]
const finished: FinishedJob[] = [{ id: 2, mail: 'm2', gist: JOB, agent: 'integrator-7', dog: fq, how: 'acked', attempt: 1, ack: 'a2',
  ack_gist: ACK, waited_from: '2026-12-04T06:25:00.000Z', held_at: '2026-12-04T06:30:00.000Z', ended_at: '2026-12-04T06:40:00.000Z' }]

test('a shortened Mail or Ack preview keeps its whole text in its hover, before and during the fresh read', async (t) => {
  const op = async () => ({ project: 'iq', ack: true, history: finished, history_next: null, working }) as unknown as OpResult
  const view = await mountView(<DeskDogsProvider value={{ org: 'org', dogs: [dog], open: noop }}>
    <MailListenersView node={map.get('iq')!} state={mailListenerState('iq', [dog])} map={map} rows={[]} ack dogs={[dog]}
      onOpenMail={noop} op={op} toast={noop} />
  </DeskDogsProvider>, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(4) })
  const chips = [...view.el.querySelectorAll<HTMLElement>('.mail-listeners-table .listener-mail-link > .ref-chip')]
  assert.equal(chips.length, 3, 'the working job, the finished job and its ack')
  for (const chip of chips) {
    const full = chip.closest('.listener-ack') ? ACK : JOB
    assert.ok((chip.textContent ?? '').length < full.length, 'the link shows only the first words')
    assert.ok(chip.title.startsWith(`“${full}”\n`), `its native title leads with the whole text: ${chip.title}`)
    assert.equal(chip.getAttribute('data-mail-action-label'), `“${full}”`, 'the fresh read keeps it as the first line')
  }
})

/** the Dead Letter Line's Last fired time: a dead-letter watchdog of the project that has fired */
const deadDog = { id: 'boss/dead-watch', owner: 'boss', name: 'dead-watch', kind: 'event', target: 'project.iq.dead_letter',
  interval_s: 5, state: 'armed', at: '2026-12-04T07:00:00.000Z', fired: 1, last_fired: '2026-12-04T07:30:00.000Z', once: false,
  spent: false } as unknown as Watchdog

// THE COMPACT STEP (coordinator m1f33f65a956a, after the 8px step still clipped below about 500px): the table carries short
// forms the last fit step shows, each with the whole in a tooltip: abbreviated headers, times in their largest unit,
// the take back button as its icon, the watchdog chip as its glyph (its tooltip names the dog). The visible text of every
// step above it is unchanged.
test('the compact step: every header, time and action carries its short form, the whole stays in reach', async (t) => {
  const op = async () => ({ project: 'iq', ack: true, history: finished, history_next: null, working,
    dead_letter_listeners: [deadDog] }) as unknown as OpResult
  const view = await mountView(<DeskDogsProvider value={{ org: 'org', dogs: [dog], open: noop }}>
    <MailListenersView node={map.get('iq')!} state={mailListenerState('iq', [dog])} map={map} rows={[]} ack dogs={[dog]}
      onOpenMail={noop} op={op} toast={noop} />
  </DeskDogsProvider>, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(4) })
  const T = '.mail-listeners-table'
  for (const th of view.el.querySelectorAll<HTMLElement>(`${T} thead th`)) {
    const label = th.textContent ?? ''
    if (label === 'Agent' || label === 'Mail' || label === 'Ack' || label === 'Held') continue
    assert.ok(th.dataset.short && th.dataset.short.length < label.length, `${label} has a shorter form: ${th.dataset.short}`)
    assert.ok(th.title.startsWith(label), `${label}'s tooltip names it in full: ${th.title}`)
  }
  const times = [...view.el.querySelectorAll<HTMLElement>(`${T} tbody .slot-time`)]
  assert.ok(view.el.querySelector(`${T} .mail-dead-line .slot-time`), "the Dead Letter Line's Last fired is among them")
  assert.ok(times.length >= 4)
  for (const time of times) {
    const short = time.dataset.short ?? ''
    assert.match(short, /^(<1m|\d+[mhd])$/, `${time.textContent} has a one-unit short form: ${short}`)
    assert.ok(time.title, 'its whole time is in its tooltip')
  }
  const back = view.el.querySelector<HTMLButtonElement>(`${T} button[data-action="take-back"]`)!
  assert.equal(back.textContent, 'take back', 'the label is unchanged above the compact step')
  assert.ok(back.querySelector('svg.listener-action-icon'), 'and the button carries its icon for the compact step')
  assert.ok(back.querySelector('.listener-action-label'))
  assert.match(back.title, /take this job back/)
  const chip = view.el.querySelector<HTMLElement>(`${T} .listener-dog-cell .watchdog-link`)!
  assert.match(chip.title || chip.getAttribute('aria-label') || '', /take-jobs/, 'the chip names its dog without its label')
})
