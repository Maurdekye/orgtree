// The page desk-redraw-proof.mjs measures: one real desk transcript over the driver's fake engine, and the ways the
// app is told that something changed. Each goes through the app's own entry for it, never through React directly.
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import { flushSync } from 'react-dom'
import { CurrentOrg } from '../src/popout'
import { DeskChat } from '../src/canvas/desk'
import { docketFeed } from '../src/canvas/itemrefs'
import { syncFastModes } from '../src/canvas/fastmode'
import { ingestStream, loadOlder, refreshConvo } from '../src/convo'
import type { CanvasNode } from '../src/canvas/shared'

const agents = (new URLSearchParams(location.search).get('agents') ?? '').split(',').filter(Boolean)
const make = (id: string): CanvasNode => ({ id, generation: 1, state: 'live', tier: 'opus', children: [], seat: 1, grant: 0, free: 0,
  scope: { tools: {}, add_dirs: [] } }) as unknown as CanvasNode
const tree = () => new Map(['writer', ...agents].map(id => [id, make(id)]))

let again: () => void = () => {}
let tokens = 10, thought = ''
const events = {
  /** a ticket of the org changed: the names on screen are read again, and are the same */
  ticket: () => { docketFeed('mine', { type: 'docket_changed' }) },
  /** the running call printed more */
  tokens: () => { tokens += 100; ingestStream('mine', { node: 'writer', kind: 'tool_tokens',
    tool_tokens: [{ id: 'running-elsewhere', output_tokens: tokens, output_tokens_estimated: true }] } as never) },
  /** the agent's own transcript has a new row (the driver added it before this) */
  row: () => refreshConvo('mine', 'writer', { force: true }),
  /** the transcript is read again and nothing is new */
  refresh: () => refreshConvo('mine', 'writer', { force: true }),
  /** another agent of the org changed: the canvas builds a new map of the same agents */
  tree: () => { flushSync(() => again()) },
  /** the agent is thinking out loud */
  think: () => { thought += 'and one more point to weigh. '; ingestStream('mine', { node: 'writer', kind: 'thinking', text: thought, t: Date.now(), event_id: 'th1' } as never) },
}
const rows = () => document.querySelectorAll('[data-transcript-row]').length
const sleep = (ms: number) => new Promise(r => setTimeout(r, ms))
const errors: string[] = []
window.addEventListener('error', e => { errors.push(String(e.message)) })

Object.assign(window, { __redraw: {
  errors, rows, dom: () => document.querySelectorAll('*').length,
  /** page older rows in until the desk holds `want` */
  async fill(want: number) {
    for (let i = 0; i < 80 && rows() < want; i++) { loadOlder('mine', 'writer', 60); await sleep(250) }
    await sleep(1500)
    return rows()
  },
  /** one event, then everything it causes until the page has been quiet for `quiet` ms */
  async fire(name: keyof typeof events, quiet = 500) {
    const tasks: number[] = []
    const seen = new PerformanceObserver(list => { for (const e of list.getEntries()) tasks.push(Math.round(e.duration)) })
    seen.observe({ entryTypes: ['longtask'] })
    let last = performance.now(), gap = 0, busy = last, on = true
    const frame = () => { const now = performance.now(); gap = Math.max(gap, now - last); if (now - last > 40) busy = now; last = now; if (on) requestAnimationFrame(frame) }
    requestAnimationFrame(frame)
    await sleep(60); gap = 0
    const start = performance.now()
    void events[name]()
    const direct = performance.now() - start
    while (performance.now() - Math.max(busy, start) < quiet) await sleep(50)
    on = false; await sleep(30)
    seen.disconnect()
    return { direct: Math.round(direct), gap: Math.round(gap), longest: Math.max(0, ...tasks), blocked: tasks.reduce((a, b) => a + b, 0) }
  },
} })

// one identity each, as the canvas passes them (OrgCanvas openMail, openWork): a new closure would redraw every row
const op = async () => ({}) as never
const noop = () => {}
function Stage() {
  const [map, setMap] = useState(tree)
  again = () => setMap(tree())
  return <CurrentOrg.Provider value="mine">
    <DeskChat node={map.get('writer')!} map={map} slug="mine" op={op} toast={noop} bare
      onJump={noop} onWorkLink={noop} onOpenDoc={noop} onMailLink={noop} />
  </CurrentOrg.Provider>
}
const style = document.createElement('style')
style.textContent = `html, body { margin: 0; height: 100%; overflow: hidden; }
  #root { position: fixed; left: 16px; top: 16px; width: 620px; height: 760px; display: flex; flex-direction: column; overflow: hidden; }
  #root > .desk-body, #root > fieldset { flex: 1; min-height: 0; min-width: 0; margin: 0; }`
document.head.appendChild(style)
syncFastModes([{ tiers: [{ tier: 'opus', fast_mode: true }] }] as unknown as Parameters<typeof syncFastModes>[0])
createRoot(document.getElementById('root')!).render(<Stage />)
