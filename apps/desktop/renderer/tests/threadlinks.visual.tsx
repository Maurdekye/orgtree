// threadlinks.visual.tsx — the capture fixture for USER 2026-12-24 m51fca1668a3f (threaded messages in transcripts
// link their thread) and mc4cfd45757d5 (`@thread:` in the message box): an agent desk whose transcript holds a
// received mail of a hub thread, a mail of the main conversation and a message the agent sent into the thread, with
// the desk's own message box below. The desk, its transcript, chips and mention list are the app's own; browser-only
// made-up data, no engine, bridge or live org. threadlinks.capture.cjs drives it (Session 0, hidden, muted).
import { useEffect } from 'react'
import { createRoot } from 'react-dom/client'
import { DeskHosts, DeskSlot } from '../src/canvas/deskhosts'
import { DeskDogsProvider } from '../src/canvas/deskdogs'
import { AgentNavProvider, useProvideAgentNav } from '../src/canvas/agentnav'
import { ObjectNavProvider } from '../src/canvas/objectnav'
import { ObjectNavHost } from '../src/canvas/objectnavhost'
import { ObjectMenuBoundary } from '../src/canvas/contextmenu'
import { CurrentOrg } from '../src/popout'
import { USER } from '../src/canvas/shared'
import { applyContrast } from '../src/contrast'
import { registerOrgInboxOpener } from '../src/canvas/agentmentions'
import { setHubThreads } from '../src/canvas/hubthreads'
import { setNetRoster } from '../src/canvas/netmentions'
import type { CanvasNode, OpFn } from '../src/canvas/shared'
import type { HubThread } from '../src/types'
import '../src/styles.css'

const ALEX = '@net:alex.3f9c2a', MIRA = '@net:mira.77aa01'
const thread = (peer: string, name: string, last_at: string, over: Record<string, unknown> = {}) => ({
  peer, name, open: true, hubs: ['h1'], known: true, binder: null, binders: [], weak: [],
  listening: true, active_now: false, peer_active_now: false, state_by: null, last_at, ...over,
}) as unknown as HubThread
const scoutBinds = { binder: { name: 'scout', kind: 'agent' }, binders: [{ name: 'scout', kind: 'agent' }] }
const THREADS = [
  thread(ALEX, 'auth-fix', '2026-12-24T09:12:00Z', scoutBinds),
  thread(MIRA, 'launch-plan', '2026-12-24T12:00:00Z', { weak: [{ name: 'scout' }] }),
  thread(ALEX, 'billing', '2026-12-24T11:00:00Z'),
  thread(MIRA, 'press-kit', '2026-12-23T08:00:00Z'),
  thread(ALEX, 'old-invoice', '2026-12-20T13:00:00Z', { open: false }),
]
setHubThreads('org', { threads: THREADS })
setNetRoster('org', { slug: 'org.000001', hubs: [{ id: 'h1', enabled: true, roster: [
  { slug: 'alex.3f9c2a', username: 'Alex Stone' }, { slug: 'mira.77aa01', username: 'Mira Vale' }] }] } as never)
registerOrgInboxOpener({ closed: false, open: () => {}, openThread: () => {} })

const messages = [
  { role: 'user', seq: 1, event_id: 'r-1', ts: '2026-12-24T09:10:00.000Z', text: '',
    segments: [{ kind: 'mail', rows: [
      { id: 'm-1', from: ALEX, kind: 'message', thread: 'auth-fix', at: '2026-12-24T09:10:00.000Z',
        body: 'The token check still fails after a refresh. Can you look at the session code?' },
      { id: 'm-2', from: MIRA, kind: 'message', at: '2026-12-24T09:11:00.000Z',
        body: 'Unrelated: the launch notes are ready for a read whenever you have time.' },
    ] }] },
  { role: 'assistant', seq: 2, event_id: 'r-2', ts: '2026-12-24T09:12:00.000Z',
    text: 'The refresh path skipped the expiry check. Fixed, and I told Alex in the thread.',
    tools: [{ id: 't-1', name: 'orgtree_message', arg: ALEX, mail: { id: 'x-1', to: ALEX, thread: 'auth-fix' } }] },
]
const SENT = { id: 'x-1', from: 'scout', to: ALEX, kind: 'message', at: '2026-12-24T09:12:00.000Z', body: 'Fixed in build 412, please retry the refresh.' }

window.fetch = (async (url: RequestInfo | URL) => {
  const p = String(url)
  const u = new URL(p, 'http://fixture.invalid')
  const payload = /\/org_inbox\/threads$/.test(u.pathname) ? { threads: THREADS }
    : /\/mail\/(user|org|node)\/x-1$/.test(u.pathname) ? { found: true, mail: SENT }
    : /\/mail\/(user|org|node)\//.test(u.pathname) ? { found: false }
    : /\/net\/recent/.test(u.pathname) ? { recent: {}, orgs: {} }
    : /\/mention-candidates/.test(u.pathname) ? { items: [], next_cursor: null }
    : /\/apps$/.test(u.pathname) ? { kind: 'apps', items: [], next_cursor: null, new_count: 0, apps: [], panels: [] }
    : /\/chat(?:\?|$)/.test(p) ? { busy: false, queued: 0, responding: false, last_error: null,
      messages, live: [], draft_epoch: 'fixture:0', mail_pending: 0, pending_mail: [] }
    : /\/work-item-references/.test(p) ? { references: [] }
    : /\/work-items/.test(p) ? { items: [], archived: [], backlogged: [], references: [], attention: [],
      counts: { attention: 0, active: 0, archived: 0, backlogged: 0 } }
    : /\/inbox/.test(p) ? { pending: [], delivered: [], sent: [] }
    : /\/transfers/.test(p) ? { transfers: [], next_cursor: null }
    : /\/history(?:\?|$)/.test(p) ? { items: [] } : { ok: true }
  return new Response(JSON.stringify(payload), { status: 200, headers: { 'Content-Type': 'application/json' } })
}) as typeof fetch
Object.defineProperty(navigator, 'clipboard', { value: { read: async () => [], readText: async () => '',
  write: async () => { throw Error('Denied') }, writeText: async () => { throw Error('Denied') } } })

const noop = () => {}
const op: OpFn = async () => ({}) as never
const node = (id: string, parent: string, extra: Record<string, unknown> = {}) => ({ id, title: id, parent, tier: 'sonnet',
  state: 'live', generation: 0, busy: false, children: [], seat: 1, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] },
  turns: [], audiences_held: [], documents: [], ...extra }) as unknown as CanvasNode
const scout = node('scout', USER, { tier: 'opus', last_status: { status: 'working', summary: 'Handling the auth-fix thread.' } })
const eye = { id: USER, parent: null, tier: null, state: 'user', children: [scout] } as unknown as CanvasNode
const map = new Map<string, CanvasNode>([[USER, eye], ['scout', scout]])

function AgentMenus() {
  useProvideAgentNav(() => [{ label: 'Focus', onSelect: noop }])
  return null
}

function Surface() {
  useEffect(() => {
    Object.assign(window, { threadLinksVisual: { apply: (contrast: string) => { applyContrast(contrast) } } })
  }, [])
  return <CurrentOrg.Provider value="org">
    <AgentNavProvider><ObjectNavProvider><AgentMenus />
      <ObjectNavHost org="org" dogs={[]} openDog={noop} openTicket={noop} openDocument={noop} toast={noop} />
      <ObjectMenuBoundary>
        <DeskHosts map={map} slug="org" treeSlug="org">
          <DeskDogsProvider value={{ dogs: [], slotLeases: [], open: noop }}>
            <div style={{ width: 860, height: 600, display: 'flex', padding: 8 }} data-fixture="agent-desk">
              <DeskSlot node={scout} map={map} slug="org" op={op} toast={noop} bare onJump={noop} onWorkLink={noop} onOpenDoc={noop} />
            </div>
          </DeskDogsProvider>
        </DeskHosts>
      </ObjectMenuBoundary>
    </ObjectNavProvider></AgentNavProvider>
  </CurrentOrg.Provider>
}
document.body.style.background = 'var(--bg)'
document.body.style.margin = '0'
createRoot(document.getElementById('root')!).render(<Surface />)
