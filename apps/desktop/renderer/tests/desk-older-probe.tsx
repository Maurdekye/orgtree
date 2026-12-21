// The page follow-proof.mjs walks: one of Orgtree's follow-bottom feeds, real and alone on the page, over the
// driver's fake engine. `?surface=helper|files|chats|desk`. Nothing here knows how a feed follows: the page only
// mounts the surface the app mounts and hands the walker the ways the app is told that the engine has news
// (`bump`, the app's own live bus; `refreshDesk`, the conversation store's own refresh; and `think`, the store's
// own entry for the engine's live events, with the next piece of a thought that is being written).
//
// The other window of a pop-out is an <iframe> of this page: window.open is answered with its window, so the app's
// real pop-out code (popout.tsx) writes that window's document, copies the style sheets and adopts the surface's
// nodes into it. It is a second document with a window of its own, which is all a feed can tell of a pop-out, and
// the walker's wheel and finger reach it as they reach the page.
import { createRoot } from 'react-dom/client'
import { UserMailbox } from '../src/App'
import { CurrentOrg } from '../src/popout'
import { OrgRecordContext } from '../src/recordsession'
import { HelperTranscript } from '../src/canvas/helpertranscript'
import { AgentFilesView } from '../src/canvas/files'
import { DeskChat } from '../src/canvas/desk'
import { syncFastModes } from '../src/canvas/fastmode'
import { bumpLive } from '../src/livebus'
import { ingestStream, refreshConvo } from '../src/convo'
// (the driver answers this import with an empty log where the source has no such module: the red phase)
import { scrollLog } from '../src/lib/followbottom'
import type { CanvasNode } from '../src/canvas/shared'
import type { ToastFn, TreePayload } from '../src/types'

const surface = new URLSearchParams(location.search).get('surface') ?? 'desk'
const node = (id: string, tier: string, children: unknown[] = [], extra: Record<string, unknown> = {}) => ({
  id, title: id, tier, model_id: tier, state: 'live', seat: 2, grant: 4, free: 2, ui_order: 0, cost_usd: 0,
  occupancy: 0.31, context_window: 200000, charter: `${id} keeps its part of the synthetic organization.`,
  mail_pending: 0, limit_locked: false, last_status: { status: 'idle', summary: `${id} is standing by`, at: '2026-12-09T08:00:00Z' },
  prev_status: null, inflight_at: null, last_denials: [], turns: [], frozen: null, audiences_held: [], bearer_state: null,
  generation: 1, busy: false, children, lineage: [],
  scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team', effort: 'medium' },
  configured_scope: { tools: {}, add_dirs: [] }, ...extra,
})
const tree = {
  slug: 'mine', name: 'Synthetic', tiers: { opus: { name: 'Opus' }, sonnet: { name: 'Sonnet' }, haiku: { name: 'Haiku' } },
  roots: [node('lead', 'opus', [node('worker', 'sonnet', [], { audiences_held: ['@user'], audiences_explicit: ['@user'] })])],
  asks: [], asks_open: 0, user_inbox_count: 0, urgent_unread: 0,
  default_tools: { bash: true, web: true, edit: true, subagents: true, mcp: [] },
  default_visibility: 'full', max_top_grant: 100, compact_at: 0.8,
} as unknown as TreePayload
const writer = { id: 'writer', generation: 1, state: 'live', tier: 'haiku', children: [], seat: 1, grant: 0, free: 0,
  scope: { tools: {}, add_dirs: [] } } as unknown as CanvasNode

declare global { interface Window { __proof: { surface: string; bump(): void; refreshDesk(): Promise<void>; think(text: string): void; toasts: string[]; errors: string[]; log(): string[] } } }
window.__proof = { surface, bump: bumpLive, refreshDesk: () => refreshConvo('mine', 'writer', { force: true }), toasts: [], errors: [],
  think: (text) => ingestStream('mine', { node: 'writer', kind: 'thinking', text, t: Date.now(), event_id: 'th1' }),
  // the feeds' own record of what they saw and decided (numbers and fixed words), for a check that fails
  log: () => scrollLog().map(l => `${l.t} f${l.f} ${l.m} ${l.e}${l.n ? ' ' + l.n : ''}${l.k ? ' x' + l.k : ''} y${l.y}/${l.x} r${l.r}`) }
const toast: ToastFn = (lines) => { window.__proof.toasts.push(...(lines ?? [])) }
window.addEventListener('error', e => { window.__proof.errors.push(String(e.message)) })
window.addEventListener('unhandledrejection', e => { window.__proof.errors.push('rejected: ' + String((e.reason as Error | undefined)?.message ?? e.reason)) })

// the stage: a box of a fixed size, laid out as the surface's own home lays it out (a flex column that gives the
// surface its height)
const style = document.createElement('style')
style.textContent = `
  html, body { margin: 0; height: 100%; overflow: hidden; }
  #stage { position: fixed; left: 16px; top: 16px; width: 620px; height: 600px; display: flex; flex-direction: column; overflow: hidden; }
  #stage > .desk-body, #stage > fieldset { flex: 1; min-height: 0; min-width: 0; margin: 0; }
  #other { position: fixed; left: 660px; top: 16px; width: 620px; height: 700px; border: 1px solid #666; }
`
document.head.appendChild(style)
const other = document.createElement('iframe')
other.id = 'other'
document.body.appendChild(other)
window.open = (() => other.contentWindow) as typeof window.open

function Stage() {
  if (surface === 'helper') return <HelperTranscript slug="mine" nid="worker" seq={7} tool="a/1" autoFollow />
  if (surface === 'files') return <AgentFilesView slug="mine" nid="worker" />
  if (surface === 'chats' || surface === 'popout') {
    // as App mounts it: the chats bring their own window frame (and its "Open in new window")
    return <CurrentOrg.Provider value="mine">
      <UserMailbox slug="mine" tree={tree} toast={toast} close={() => {}} jumpTo={null} jumpSeq={null} openChat={null} />
    </CurrentOrg.Provider>
  }
  const record = new URLSearchParams(location.search).get('record') === '1'
  const desk = <DeskChat node={writer} map={new Map([[writer.id, writer]])} slug="mine" op={async () => ({})} toast={toast} bare />
  return <CurrentOrg.Provider value="mine">
    {record ? <OrgRecordContext.Provider value={{ slug: 'mine', session: null }}>{desk}</OrgRecordContext.Provider> : desk}
  </CurrentOrg.Provider>
}

syncFastModes([{ tiers: [{ tier: 'opus', fast_mode: true }, { tier: 'sonnet', fast_mode: true }] }] as unknown as Parameters<typeof syncFastModes>[0])
const root = document.getElementById('root')!
root.id = surface === 'chats' || surface === 'popout' ? 'root' : 'stage'
createRoot(root).render(<Stage />)
