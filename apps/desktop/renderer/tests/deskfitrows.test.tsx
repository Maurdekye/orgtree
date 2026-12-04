// deskfitrows.test.tsx - the project desk's Slots and Event listeners tables take the Mail tab listeners' row layout
// (docket restyle-the-slots-and-event-listeners-tabs-like-m; USER 2026-12-04 me88cbf6e502d "restyle the slots and event
// listeners tabs similarly to the mail listeners, and fix the model icon card next to agent names, which is now too
// large"). One shared fitting table (fittable.ts, CSS .fit-rows): one line a row, the table steps itself down to fit,
// and its compact step shows each header's, time's and action's short form, the whole in a tooltip. The model chip
// beside an agent's name scales with the row's text (it stayed 16px while the rows' text stepped down to 8px).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs deskfitrows
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { flush, inAct, mountView } from './harness'
import { ListenersView } from '../src/canvas/listenersdesk'
import type { FiredRow } from '../src/canvas/listenersdesk'
import { MailListenersView } from '../src/canvas/maillisteners'
import type { WorkingJob } from '../src/canvas/maillisteners'
import { SlotsView } from '../src/canvas/slotsdesk'
import { DeskDogsProvider } from '../src/canvas/deskdogs'
import { mailListenerState } from '../src/canvas/listeners'
import { projectSlotState } from '../src/canvas/slots'
import type { CanvasNode, OpResult } from '../src/canvas/shared'
import type { Watchdog } from '../src/types'

declare const __SRC_DIR__: string
const noop = () => {}
const node = (id: string, parent: string | null): CanvasNode => ({
  id, parent, state: 'live', tier: id === 'sync' ? 'project' : 'haiku', kind: id === 'sync' ? 'project' : 'agent', model_id: '',
  children: [], seat: 0, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] }, configured_scope: { tools: {}, add_dirs: [] },
} as unknown as CanvasNode)
const map = new Map<string, CanvasNode>([['boss', node('boss', null)], ['sync', node('sync', 'boss')], ['sa', node('sa', 'sync')], ['sb', node('sb', 'sync')]])
const dog = (kind: Watchdog['kind'], owner: string, name: string, extra: Partial<Watchdog> = {}): Watchdog =>
  ({ id: owner + '/' + name, owner, name, kind, target: 'sync', interval_s: 5, state: 'armed',
    at: '2026-10-19T07:00:00.000Z', fired: 2, once: false, spent: false, ...extra } as Watchdog)
const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString()
const settle = () => inAct(async () => { await flush(4) })

async function slotsTab(t: TestContext) {
  const claim = (owner: string, name: string) => ({ id: `${owner}/${name}`, owner, name, kind: 'slot', once: true, state: 'spent', gone: true })
  const status = { project: 'sync', slots: 1, held: 1,
    holders: [{ lease: 'L1', agent: 'sa', slots: 1, reason: 'build-slot', since: ago(4000), dog: claim('sa', 'build-slot') }],
    line: [{ position: 1, agent: 'sb', dog: 'claim-b', slots: 1, since: ago(300) }],
    history: [{ lease: 'L0', agent: 'sa', slots: 1, reason: 'first-build', since: ago(9000), ended: ago(7200), how: 'released',
      dog: claim('sa', 'first-build') }], history_next: null }
  const waiting = dog('slot', 'sb', 'claim-b', { once: true, queued_at: ago(300) })
  const state = projectSlotState('sync', 1, [{ project: 'sync', agent: 'sa', slot: 1, lease: 'L1', since: ago(4000) }], [waiting])
  const view = await mountView(<DeskDogsProvider value={{ org: 'org', dogs: [waiting], open: noop }}>
    <SlotsView node={map.get('sync')!} state={state} map={map} op={async () => status as unknown as OpResult} toast={noop} />
  </DeskDogsProvider>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  return view.el
}
async function eventsTab(t: TestContext) {
  const fires: FiredRow[] = [
    { id: 12, at: ago(180), kind: 'event', by: 'boss', message: 'go: start build 7 then run the tests and report back', listeners: [
      { agent: 'sa', dog: 'ready-a', name: 'ready-a', once: true, since: ago(480), mail: 'm-sa' }] },
    { id: 11, at: ago(200), kind: 'watch', by: 'boss', message: null,
      watch: { agent: 'boss', dog: 'pair', name: 'pair', count: 2, armed: 2, since: ago(900) }, listeners: [] },
  ]
  const live = [dog('project_listener', 'sb', 'ready-b', { last_fired: ago(600) })]
  const op = async () => ({ history: fires, history_next: null }) as unknown as OpResult
  const view = await mountView(<DeskDogsProvider value={{ org: 'org', dogs: live, open: noop }}>
    <ListenersView node={map.get('sync')!} dogs={live} map={map} op={op} toast={noop} refs={{ world: { org: 'org' }, onOpen: noop }} />
  </DeskDogsProvider>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  return view.el
}
async function mailTab(t: TestContext) {
  const fq = dog('fair_queue', 'sa', 'take-jobs')
  const working: WorkingJob[] = [{ mail: 'm1', gist: 'INTEGRATION JOB', copy: 'c1', agent: 'sa',
    dog: { id: fq.id, owner: 'sa', name: 'take-jobs', kind: 'fair_queue', once: false, state: 'armed', gone: false },
    attempts: 1, waited_from: ago(900), held_at: ago(600) }]
  const op = async () => ({ project: 'sync', ack: true, history: [], history_next: null, working }) as unknown as OpResult
  const view = await mountView(<DeskDogsProvider value={{ org: 'org', dogs: [fq], open: noop }}>
    <MailListenersView node={map.get('sync')!} state={mailListenerState('sync', [fq])} map={map} rows={[]} ack dogs={[fq]}
      onOpenMail={noop} op={op} toast={noop} />
  </DeskDogsProvider>, (el) => el)
  t.after(() => view.unmount())
  await settle()
  return view.el
}
const TABS = [['Slots', slotsTab], ['Event listeners', eventsTab], ['Mail listeners', mailTab]] as const
/** headers short enough already: no short form */
const SHORT_ENOUGH = new Set(['Agent', 'Mail', 'Ack', 'Held', 'Lease'])

for (const [name, mount] of TABS) {
  test(`${name}: the shared fitting table, every header and time with its short form`, async (t) => {
    const el = await mount(t)
    const table = el.querySelector<HTMLElement>('table.slots-table')!
    assert.ok(table.classList.contains('fit-rows'), `the ${name} table is the shared fitting table: ${table.className}`)
    for (const th of table.querySelectorAll<HTMLElement>('thead th')) {
      const label = th.textContent ?? ''
      assert.ok(th.title.startsWith(label), `${label}'s tooltip names it in full: ${th.title}`)
      if (SHORT_ENOUGH.has(label)) continue
      assert.ok(th.dataset.short && th.dataset.short.length < label.length, `${label} has a shorter form: ${th.dataset.short}`)
    }
    const times = [...table.querySelectorAll<HTMLElement>('tbody .slot-time')]
    assert.ok(times.length >= 2, `${name} has times`)
    for (const time of times) assert.match(time.dataset.short ?? '', /^(<1m|\d+[mhd])$/, `${time.textContent} has a one-unit short form`)
  })
}

test('Slots: every action is an icon and a label (the compact step shows the icon), the lease and reason one preview', async (t) => {
  const el = await slotsTab(t)
  const buttons = [...el.querySelectorAll<HTMLButtonElement>('.slots-table .slot-action > button')]
  assert.deepEqual(buttons.map((b) => b.querySelector('.listener-action-label')?.textContent), ['force release', 'remove from line'])
  for (const b of buttons) {
    assert.ok(b.querySelector('svg.listener-action-icon'), `${b.textContent} has its icon`)
    assert.ok(b.title, 'its tooltip says what it does')
  }
  const rest = [...el.querySelectorAll<HTMLElement>('.slots-table .slot-row > .slot-rest')].filter((c) => c.textContent)
  assert.ok(rest.length >= 2)
  for (const cell of rest) {
    assert.ok(cell.classList.contains('fit-fill'), 'the lease cell takes the leftover width')
    const preview = cell.querySelector<HTMLElement>(':scope > .fit-preview')!
    assert.ok(preview, 'one preview line')
    assert.equal(preview.title, (preview.textContent ?? '').trim(), 'its whole text in its tooltip')
  }
})

test('Event listeners: the fired message takes the leftover width as a preview with its floor', async (t) => {
  const el = await eventsTab(t)
  const msg = el.querySelector<HTMLElement>('.listeners-table tr.fired-row .fired-message')!
  assert.ok(msg.classList.contains('fit-fill'), 'the message takes the leftover width')
  assert.ok(msg.querySelector('.fired-message-text.fit-preview'), 'its text is the preview')
})

const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
test('the model chip beside an agent name in a fitting row scales with the row text (16px at the 11px body, as before)', () => {
  const rule = [...css.matchAll(/([^{}]+)\{([^}]*)\}/g)].find((m) => m[1]!.split(',').some((s) =>
    s.replace(/\s+/g, ' ').trim() === '.fit-rows .slot-row .ref-chip > :is(.tier, .project-mark)'))
  assert.ok(rule, 'a chip rule for the fitting rows')
  const get = (p: string) => rule![2]!.match(new RegExp(`(?:^|;)\\s*${p}\\s*:\\s*([^;]+)`))?.[1]?.trim()
  const font = Number(get('font-size')?.replace('em', '')), side = Number(get('width')?.replace('em', ''))
  assert.ok(get('width')?.endsWith('em') && get('height') === get('width'), 'a square in em')
  // its parent is the name's link, 0.92em of the cell (.ref-chip.ref-chip)
  const name = 11 * 0.92
  assert.ok(Math.abs(name * font * side - 16) < 0.5, `16px at an 11px row: ${name * font * side}`)
  assert.ok(Math.abs(name * font - 9.5) < 0.5, `its letter at 9.5px there: ${name * font}`)
})
