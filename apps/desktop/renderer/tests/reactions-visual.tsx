// Visual capture probe for Phase 3 desktop message reactions & Policies reaction_wake setting.
// Mounted in Session 0 muted offscreen Electron by reactions-visual.mjs + reactions-visual.cjs.
// Every request goes to the driver's synthetic fake engine on the same origin.

import { createRoot } from 'react-dom/client'
import { useEffect, useState } from 'react'
import '../src/styles.css'
import { SettingsPanel } from '../src/App'
import { DmPanel } from '../src/dm/DmPanel'
import { MailList, OrgInboxModal } from '../src/canvas/mail'
import { useMailReactions } from '../src/canvas/reactions'
import { CurrentOrg } from '../src/popout'
import { applyContrast } from '../src/contrast'
import type { MailEntry, MailReaction, OrgInboxEntry, ReactionWakeMode, TreePayload } from '../src/types'

type Surface = 'dm' | 'classic' | 'orginbox' | 'policies'

const node = (id: string, tier: string, children: unknown[] = [], extra: Record<string, unknown> = {}) => ({
  id, title: id, tier, model_id: tier, state: 'live', seat: 2, grant: 4, free: 2, ui_order: 0, cost_usd: 0,
  occupancy: 0.28, context_window: 200000, charter: `${id} synthetic charter.`,
  mail_pending: 0, limit_locked: false, last_status: null, prev_status: null, inflight_at: null,
  last_denials: [], turns: [], frozen: null, audiences_held: [], bearer_state: null, generation: 1, busy: false,
  children, lineage: [], scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
  ...extra,
})

function buildTree(reactionWake: ReactionWakeMode, delivered: MailEntry[], sent: MailEntry[]): TreePayload {
  return {
    slug: 'acme',
    name: 'Acme',
    capabilities: { expect: true },
    tiers: { opus: { name: 'Opus' }, sonnet: { name: 'Sonnet' } },
    roots: [node('lead', 'opus', [node('planner', 'sonnet')], { audiences_held: ['@user'], audiences_explicit: ['@user'] })],
    nodes: [],
    edges: [],
    max_top_grant: 1000,
    default_top_grant: 50,
    compact_at: 0.8,
    default_effort: '',
    cascade_hire: true,
    cascade_alloc: true,
    fable_limit_policy: 'halt',
    fable_filter_policy: 'halt',
    auto_cheap_compact: { enabled: true, occ: 0.25 },
    auto_resume_compact: false,
    auto_resume: false,
    reaction_wake: reactionWake,
    default_tools: { bash: true, web: true, edit: true, subagents: true, mcp: [] },
    default_visibility: 'full',
    net: { hubs: [] },
    user_inbox: [],
    user_mail_log: delivered,
    user_outbox: sent,
  } as unknown as TreePayload
}

const REFS = { world: { org: 'acme', nodes: new Map(), items: new Map(), docs: new Map() } as never }

function ClassicSurface({ delivered, sent, toast, onChanged }: {
  delivered: MailEntry[]
  sent: MailEntry[]
  toast: (m: string[]) => void
  onChanged: () => void
}) {
  const rx = useMailReactions('acme', toast, onChanged)
  return (
    <div className="overlay" style={{ position: 'fixed', inset: 0, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
      <div className="modal modal-wide" style={{ width: 920, height: 620, display: 'flex', flexDirection: 'column' }}>
        <div className="modalhead"><h3>Classic Mailbox</h3></div>
        <div className="mailpane" style={{ flex: 1, minHeight: 0 }}>
          <MailList
            userBox
            org="acme"
            delivered={delivered}
            pending={[]}
            sender={id => <b>{id}</b>}
            rowSender={id => <span>{id}</span>}
            reactionsOf={rx.reactionsOf}
            onReact={rx.toggle}
            refs={REFS}
            toast={toast}
          />
        </div>
      </div>
    </div>
  )
}

function ProbeApp() {
  const [surface, setSurface] = useState<Surface>('dm')
  const [theme, setTheme] = useState<'dark' | 'light'>('dark')
  const [rev, setRev] = useState(0)
  const [toasts, setToasts] = useState<string[][]>([])
  const [box, setBox] = useState<{ delivered: MailEntry[]; sent: MailEntry[] }>({ delivered: [], sent: [] })
  const [orgEntries, setOrgEntries] = useState<OrgInboxEntry[]>([])
  const [wake, setWake] = useState<ReactionWakeMode>('first')

  const reload = async () => {
    const [inb, orgInb, st] = await Promise.all([
      fetch('/api/orgs/acme/inbox').then(r => r.json()),
      fetch('/api/orgs/acme/org-inbox').then(r => r.json()),
      fetch('/api/probe-state').then(r => r.json()),
    ])
    setBox({ delivered: inb.delivered ?? [], sent: inb.sent ?? [] })
    setOrgEntries(orgInb.entries ?? [])
    setWake((st.reaction_wake ?? 'first') as ReactionWakeMode)
  }

  useEffect(() => {
    void reload()
  }, [rev])

  useEffect(() => {
    applyContrast(theme === 'light' ? 'light' : 'charcoal')
  }, [theme])

  useEffect(() => {
    const w = window as unknown as Record<string, unknown>
    w.reactionsProbe = {
      show: (nextSurface: Surface, nextTheme: 'dark' | 'light' = 'dark') => {
        setTheme(nextTheme)
        setSurface(nextSurface)
      },
      reload: () => { setRev(n => n + 1) },
      toasts: () => toasts,
    }
  }, [toasts])

  const toast = (m: string[]) => setToasts(prev => [...prev, m])
  const tree = buildTree(wake, box.delivered, box.sent)
  const orgMap = new Map<string, never>()
  const walk = (n: { id: string; children?: unknown[] }) => {
    orgMap.set(n.id, n as never)
    for (const c of (n.children ?? []) as { id: string; children?: unknown[] }[]) walk(c)
  }
  for (const r of tree.roots as unknown as { id: string; children?: unknown[] }[]) walk(r)

  return (
    <CurrentOrg.Provider value="acme">
      <div className="reactions-probe-root" style={{ width: '100vw', height: '100vh', background: 'var(--bg)', color: 'var(--ink)' }}>
        {surface === 'dm' && (
          <DmPanel
            slug="acme"
            tree={tree}
            toast={toast}
            refresh={() => setRev(n => n + 1)}
            close={() => {}}
            openChat={{ peer: 'lead', seq: 1 }}
            refs={REFS}
          />
        )}
        {surface === 'classic' && (
          <ClassicSurface
            delivered={box.delivered}
            sent={box.sent}
            toast={toast}
            onChanged={() => setRev(n => n + 1)}
          />
        )}
        {surface === 'orginbox' && (
          <OrgInboxModal
            inbox={{ enabled: true, mode: 'org', unread: 0, total: orgEntries.length, holders: ['lead'], entries: orgEntries }}
            net={null}
            map={orgMap}
            slug="acme"
            toast={toast}
            close={() => {}}
            refs={REFS}
          />
        )}
        {surface === 'policies' && (
          <SettingsPanel
            tree={tree}
            toast={toast}
            close={() => {}}
            initialTab="policies"
          />
        )}
      </div>
    </CurrentOrg.Provider>
  )
}

createRoot(document.getElementById('root')!).render(<ProbeApp />)
