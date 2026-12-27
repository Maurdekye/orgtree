// shaderwarmup.tsx - the scene main/shader-warmup.ts draws once, offscreen, to compile the
// desk/node GPU shaders before the user's first desk switch (4.6.1, item
// hang-every-time-a-new-desk-loads-especially-whil, USER m67c841ee83a3 "Add a warm-up").
//
// The REAL canvas, nodes and desks over a SYNTHETIC org: no engine, no preload, no user data.
// This document's fetch and WebSocket are replaced before anything renders, and its window's
// session refuses every request except the UI's own files (main/shader-warmup.ts).
// It visits the far view (mini nodes), then glides to a few agents so their norm nodes and
// desks are drawn, and sets the title the main side waits for.
//
// MORE VIEWS (4.18.3). With three plain desks alone, a real window still needed 54 new shaders after the
// scene (measured 2026-12-27 on a real GPU: opening and pinning desks, the whole-org view, the switchboard, the
// ticket list), and on the user's machine a first use can hold the picture for up to a second. So the scene also goes through the
// whole-org view and the switchboard by the canvas's own buttons (VISITS), a manager's desk, a pinned
// desk and the ticket list, with the rows and card states a working organization shows: 22 were left.
// A button that is missing is skipped: the warm-up never fails for it, tests/shaderwarmup.test.tsx does.
import { createRoot } from 'react-dom/client'
import { Component, useEffect, useState } from 'react'
import type { ReactNode } from 'react'
import { DocketModal } from './canvas/docket'
import { OrgCanvas } from './canvas/OrgCanvas'
import { CurrentOrg } from './popout'
import type { TreePayload } from './types'

export const WARMUP_DONE_TITLE = 'orgtree-shader-warmup:done'
const SLUG = 'shader-warmup'
const AGENTS = 16
const DESKS = ['a1', 'a6', 'a11', 'm0']

const slugs = Array.from({ length: 8 }, (_, i) => `warmup-item-${i}`)
const message = (id: string, i: number) => ({
  role: i % 4 === 0 ? 'user' : 'assistant', seq: i, event_id: `${id}-e${i}`, row_id: `r${i}`,
  ts: new Date(Date.UTC(2026, 0, 1, 10, 0, i)).toISOString(),
  text: `Step ${i} on @item:${SLUG}/${slugs[i % 8]} with @${id === 'a1' ? 'a2' : 'a1'}.\n\n`
    + `- checked \`src/canvas/desk.tsx\`\n- **result**: _fine_ ${'words here '.repeat(8)}\n\n`
    + '> a quoted line\n\n```ts\nconst x = ' + i + '\nfunction f() { return x * 2 }\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n',
})

// the other rows a desk draws: a state line, thinking, and tool calls that worked, failed and changed a file
const at = (i: number) => new Date(Date.UTC(2026, 0, 1, 10, 0, i)).toISOString()
const tool = (id: string, name: string, extra: object = {}) => ({ id, name, arg: 'src/canvas/desk.tsx', refs: [], started_at: at(1), ended_at: at(3),
  result: 'done', result_lines: 1, input_tokens: 120, output_tokens: 40, ...extra })
const row = (id: string, i: number): unknown => i % 4 === 1
  ? { ...message(id, i), text: 'Now the change.', thinking: 'which file first', think_secs: 4, tokens: { count: 1200, reported: 'Claude' }, tools: [
    tool(`${id}-t${i}a`, 'Read'), tool(`${id}-t${i}b`, 'Bash', { error: 'exit code 1' }),
    tool(`${id}-t${i}c`, 'Edit', { diff: { plus: 2, minus: 1, lines: ['-const x = 1', '+const x = 2', '+const y = 3'] } }),
    tool(`${id}-t${i}d`, 'mcp__orgtree__orgtree_work', { arg: 'update', refs: [{ id: slugs[i % 8], kind: 'ticket' }] })] }
  : i % 4 === 2 ? { ...message(id, i), role: 'system', kind: 'state', text: 'Active · was idle', state: 'active', prev_state: 'idle', prev_secs: 40 }
    : message(id, i)
// the ticket list
const ITEMS = slugs.map((slug, i) => ({ slug, parent: i === 3 ? slugs[2] : null, rev: 1, kind: 'code', title: `The ${slug} title`,
  objective: `Words about @item:${SLUG}/${slugs[(i + 1) % 8]}.`, status: ['in_progress', 'blocked', 'review', 'done', 'open'][i % 5],
  blocked_reason: i % 5 === 1 ? 'waiting' : null, archived: false, archived_at: null, owner: { node: 'a1', generation: 1 }, owner_current: true, owner_state: 'live',
  participants: [], created_by: { node: 'a1', generation: 1 }, at: at(1), updated_at: at(2), docket_at: at(2), last_updater: { node: 'a2', generation: 1 },
  done_so_far: ['one step'], working_on_next: ['the next step'], manual_attention: i === 2 ? { reason: 'please look', at: at(2), by: { node: 'a1', generation: 1 }, set_rev: 1 } : null,
  dismissals: [], questions: [], effective_attention: i === 2, attention_sources: i === 2 ? ['manual'] : [], acceptance: [], dependencies: [], evidence: [],
  delivery: null, accepted: null, superseded_by: null, history: [] }))

function stubNetwork(): void {
  window.WebSocket = class { close() {} addEventListener() {} removeEventListener() {} send() {} } as unknown as typeof WebSocket
  window.fetch = (async (input: RequestInfo | URL) => {
    const u = new URL(String(input instanceof Request ? input.url : input), 'http://warmup.invalid')
    let body: unknown = { ok: true, rows: [], items: [], pending: [], delivered: [], sent: [], transfers: [], counts: {}, agents: [], history: [], next_cursor: null }
    const chat = /\/nodes\/([^/]+)\/chat$/.exec(u.pathname)?.[1]
    if (chat) {
      const all = Array.from({ length: 12 }, (_, i) => row(chat, i))
      body = { busy: false, queued: 0, responding: false, last_error: null, messages: all, live: [], draft_epoch: 'warmup:0',
        mail_pending: 0, pending_mail: [], conversation_id: chat, has_older: false, before: null, after: `1:${all.length - 1}` }
    } else if (/work-items-page$/.test(u.pathname)) {
      const group = u.searchParams.get('group') || 'items', shown = group === 'items' ? ITEMS : [], totals = { items: ITEMS.length, archived: 0, backlogged: 0 }
      body = { format: 'orgtree.work-page/v1', group, rows: shown, total: shown.length, totals, matched: totals, counts: totals, next_offset: null, revision: '1', at: at(2) }
    } else if (/work-items\/[^/]+$/.test(u.pathname)) {
      body = { item: ITEMS.find(x => u.pathname.endsWith('/' + x.slug)) ?? ITEMS[0] }
    } else if (/work-item-references/.test(u.pathname)) {
      const names = (u.searchParams.get('names') || '').split(',').filter(Boolean)
      body = { references: names.map(slug => ({ slug, title: `The ${slug} title`, status: 'in_progress', archived: false })) }
    }
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } })
  }) as typeof fetch
}

const node = (id: string, parent: string | null, i: number, children: unknown[] = []): unknown => ({
  id, title: id, parent, kind: 'agent', tier: ['sol', 'opus', 'sonnet'][i % 3], model_id: 'sol', state: i % 5 === 4 ? 'asleep' : 'live',
  seat: 2, grant: parent ? 0 : 12, free: parent ? 0 : 5, ui_order: i, generation: 1, children, lineage: [], turns: [], audiences_held: [], cost_usd: 0,
  mail_pending: i % 4 === 1 ? 2 : 0, busy: i % 3 === 0,
  frozen: i === 6 ? { reason: 'usage limit', at: at(1), until: null, until_ts: null } : null, dnd: i === 5,
  halt: i === 7 ? { phase: 'halted', requested_at: at(1), at: at(2), by: 'user' } : null,
  occupancy: i % 4 === 3 ? null : 0.2 + (i % 4) * 0.3, context_window: 200000, account: `account-${i % 3}`, account_tint_ordinal: i % 3, account_label: `account ${i % 3}`,
  last_status: { status: ['working', 'done', 'blocked', 'idle'][i % 4], summary: `on @item:${SLUG}/${slugs[i % 8]}` },
  scope: { tools: {}, add_dirs: [], org_visibility: 'team', permission_mode: 'default' }, configured_scope: {},
})
const tree = (): TreePayload => {
  const ids = Array.from({ length: AGENTS }, (_, i) => `a${i + 1}`)
  return { slug: SLUG, name: 'Warm-up', rev: 1,
    roots: [0, 1].map(m => node(`m${m}`, null, m, ids.slice(m * 8, m * 8 + 8).map((id, i) => node(id, `m${m}`, i + 1)))),
    dirs: [], tiers: { sol: 2, opus: 2, sonnet: 2 }, default_top_grant: 12, max_top_grant: 100, audiences: [], audience_requests: [],
    credit_requests: [], user_inbox_count: 0, default_visibility: 'team', default_tools: {},
  } as unknown as TreePayload
}

const frames = (n: number) => new Promise<void>(r => { const f = () => (--n <= 0 ? r() : requestAnimationFrame(f)); requestAnimationFrame(f) })
/** at least `ms`, then until the GPU keeps up again: QUICK frames in a row, each under QUICK_MS. A shader
 *  compile holds a frame for 200-850 ms on a slow-compiling GPU (4.6.1-alpha.3), so the next desk waits for
 *  the compiles of this one. Capped, so a GPU that never settles still gets through the scene. */
const QUICK = 6, QUICK_MS = 50, SETTLE_CAP_MS = 12_000
const settle = (ms: number) => new Promise<void>(r => {
  const t0 = performance.now()
  let last = t0, quick = 0
  const f = (now: number) => {
    quick = now - last < QUICK_MS ? quick + 1 : 0
    last = now
    if ((now - t0 >= ms && quick >= QUICK) || now - t0 >= SETTLE_CAP_MS) r()
    else requestAnimationFrame(f)
  }
  requestAnimationFrame(f)
})

/** what the scene does after the desks, in order: the selector of the control it presses, one press each */
export const VISITS: ReadonlyArray<readonly [name: string, selector: string]> = [
  ['fit', '.zoomhud button:nth-of-type(2)'],
  ['switchboard', '.zoomhud button.hud-eye'],
  ['fit from the switchboard', '.zoomhud button:nth-of-type(2)'],
]

/** a view that cannot draw its sample data is left out; the rest of the warm-up goes on */
class Optional extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false }
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? null : this.props.children }
}

const PIN = '.desk-over button[aria-label$="desk as a window"]'

function Scene({ step }: { step: number }) {
  const [focus, setFocus] = useState<string | null>(null)
  const [data] = useState(tree)
  const [docket, setDocket] = useState(false)
  useEffect(() => {
    let live = true
    void (async () => {
      await frames(10)
      for (const id of DESKS) { if (!live) return; setFocus(id); await settle(step); await frames(2) }
      const press = async (selector: string) => {
        const control = live ? document.querySelector<HTMLElement>(selector) : null
        if (control) { control.click(); await settle(step) }
      }
      for (const [, selector] of VISITS) await press(selector)
      // a pinned desk covers the middle of the canvas, so it comes after the views above
      if (live) { setFocus('m1'); await settle(step); await press(PIN) }
      if (live) { setDocket(true); await settle(step) }
      await press('.docket-rowname')
      if (live) document.title = WARMUP_DONE_TITLE
    })()
    return () => { live = false }
  }, [step])
  return <CurrentOrg.Provider value={SLUG}>
    <div className="app"><main className="solo"><div className="canvas-stage">
      <OrgCanvas tree={data} slug={SLUG} mailEvt={null} toast={() => {}} op={async () => ({})}
        focusAgent={focus} focusAgentDesk onFocusAgentHandled={() => setFocus(null)} />
    </div></main></div>
    {docket && <Optional><DocketModal slug={SLUG} toast={() => {}} tree={data} close={() => setDocket(false)} /></Optional>}
  </CurrentOrg.Provider>
}

export function mountShaderWarmup(root: HTMLElement): void {
  stubNetwork()
  try { localStorage.clear() } catch { /* in-memory session: nothing kept */ }
  const step = Math.min(3000, Math.max(200, Number(new URLSearchParams(location.search).get('step')) || 1200))
  createRoot(root).render(<Scene step={step} />)
}
