// Session 0 muted offscreen Electron visual capture probe for transcript reaction cards:
//   1. Ordinary Message card side-by-side with first-reaction, change, and removed-all cards
//   2. Live convo.ts refreshConvo() dedup for pending/delivering reaction mail vs genuinely queued mail
// Mounted in Session 0 by reactions-transcript-visual.mjs + reactions-transcript-visual.cjs.

import { createRoot } from 'react-dom/client'
import { useEffect, useState } from 'react'
import { applyContrast } from '../src/contrast'
import { CurrentOrg } from '../src/popout'
import { refreshConvo, useConvo } from '../src/convo'
import { isSegments } from '../src/events/wire'
import { SegmentList } from '../src/events/segments'
import { PendingMailRow } from '../src/canvas/desk'
import { AgentDirectoryProvider } from '../src/canvas/identity'
import { MailFrom } from '../src/canvas/historyview'
import '../src/canvas/reactions.css'

const WORLD = {
  org: 'orgtree',
  handles: new Set(['coordinator-opus', 'agy-stall-neon']),
  nodes: new Map([
    ['coordinator-opus', { id: 'coordinator-opus', tier: 'opus', state: 'live' }],
    ['agy-stall-neon', { id: 'agy-stall-neon', tier: 'neon', state: 'live' }],
  ]),
  items: new Map(),
  docs: new Map(),
} as never

const DIR = {
  resolve: (id: string) => {
    if (id === 'coordinator-opus') return { id, tier: 'opus' }
    if (id === 'agy-stall-neon') return { id, tier: 'neon' }
    return undefined
  },
  destination: 'coordinator-opus',
}

function TranscriptColumn({ slug, nid }: { slug: string; nid: string }) {
  const c = useConvo(slug, nid)
  useEffect(() => {
    void refreshConvo(slug, nid, { force: true })
  }, [slug, nid])
  const chat = c.chat
  return (
    <div className="desk-body" style={{ maxWidth: 780, margin: '0 auto', padding: '18px 20px' }}>
      <div className="msgs" data-loaded={chat ? '1' : '0'} data-scene-nid={nid} style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
        {(chat?.messages ?? []).map((m, i) => (
          <div key={m.row_id ?? i} className="msg user" data-row-id={m.row_id ?? ''}>
            {isSegments(m.segments, 'operator') && (
              <SegmentList
                segments={m.segments}
                profile="operator"
                slug={slug}
                nid={nid}
                world={WORLD}
                actor={id => <MailFrom from={id} />}
                tokens={m.tokens}
              />
            )}
          </div>
        ))}
        {(chat?.pending_mail ?? []).map((p, i) => (
          <PendingMailRow
            key={p.id ?? i}
            m={p}
            slug={slug}
            nid={nid}
            world={WORLD}
          />
        ))}
      </div>
    </div>
  )
}

function ProbeApp() {
  const [theme, setTheme] = useState<'dark' | 'light'>('dark')
  const [scene, setScene] = useState<'comparison' | 'dedup'>('comparison')

  useEffect(() => {
    applyContrast(theme === 'light' ? 'light' : 'charcoal')
  }, [theme])

  useEffect(() => {
    const w = window as unknown as Record<string, unknown>
    w.rxTranscriptProbe = {
      show: (nextScene: 'comparison' | 'dedup', nextTheme: 'dark' | 'light') => {
        setTheme(nextTheme)
        setScene(nextScene)
      },
      reload: (nid: string) => refreshConvo('orgtree', nid, { force: true }),
    }
  }, [])

  const nid = scene === 'comparison' ? 'coordinator-opus' : 'dedup-check'
  return (
    <CurrentOrg.Provider value="orgtree">
      <AgentDirectoryProvider value={DIR}>
        <div
          className="rx-transcript-probe-root"
          style={{ width: '100vw', minHeight: '100vh', background: 'var(--bg)', color: 'var(--ink)', overflow: 'auto' }}
        >
          <TranscriptColumn key={nid} slug="orgtree" nid={nid} />
        </div>
      </AgentDirectoryProvider>
    </CurrentOrg.Provider>
  )
}

createRoot(document.getElementById('root')!).render(<ProbeApp />)
