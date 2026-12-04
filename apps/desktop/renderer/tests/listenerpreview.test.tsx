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
