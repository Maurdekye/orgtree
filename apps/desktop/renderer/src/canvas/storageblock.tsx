// canvas/storageblock.tsx — how much room the working and shared folders take and how much of it is temporary, with the
// two buttons that empty temp folders. One block for Org settings, agent settings and project settings (USER 2026-12-31
// m9bba83ab48af). The numbers and the emptying are the engine's own of `orgtree_storage` (docs/rust-engine/temp-folders.md).
import { useEffect, useRef, useState } from 'react'
import { SetGroup, SetRow } from './settingskit'
import { ConfirmModal } from './modals'
import { formatDataBytes } from './desktopsettings'
import { emptyTemp, getStorage, measureStorage, type Storage, type StorageSum } from '../api'

const POLL_MS = 2000
const size = (n: number): string => formatDataBytes(n) || '0 B'
const count = (n: number, one: string, many: string): string => n === 1 ? `1 ${one}` : `${n.toLocaleString('en-US')} ${many}`
const clock = (iso: string): string => {
  const at = new Date(iso)
  return at.toLocaleString([], new Date().toDateString() === at.toDateString() ? { timeStyle: 'short' } : { dateStyle: 'medium', timeStyle: 'short' })
}

const WORDS = {
  org: { own: 'Shared folder', all: 'Whole organization', ownTemp: 'the shared temp folder', allTemp: 'temp folders of this organization' },
  agent: { own: 'This agent', all: 'With everyone below', ownTemp: 'the temp folder of', allTemp: 'temp folders of everyone below and of' },
  project: { own: 'Project folder', all: 'With everyone in it', ownTemp: 'the temp folder of', allTemp: 'temp folders in' },
}

export function StorageBlock({ slug, node, kind, active }: { slug: string; node?: string; kind: keyof typeof WORDS; active: boolean }) {
  const [now, setNow] = useState<Storage | null>(null)
  const [asking, setAsking] = useState<'own' | 'all' | null>(null)
  const [busy, setBusy] = useState(false)
  const [told, setTold] = useState('')
  const alive = useRef(true)
  useEffect(() => { alive.current = true; return () => { alive.current = false } }, [])
  const load = (refresh = false) => getStorage(slug, node, refresh).then((s) => { if (alive.current) setNow(s) }, () => {}) // an older engine has none
  const measuring = !!now?.measuring
  useEffect(() => { if (active) void load(true) }, [active, slug, node])
  useEffect(() => {
    if (!active || !measuring) return
    const t = setInterval(() => { void load() }, POLL_MS)
    return () => clearInterval(t)
  }, [active, measuring, slug, node])
  if (!now?.own) return null
  const w = WORDS[kind]
  // nobody below and nothing in its shared folder: the second line would repeat the first
  const rows = (['own', 'all'] as const).filter((r) => r === 'own' || now.all.agents + (kind === 'project' ? 1 : 0) > now.own.agents || now.all.temp_bytes > now.own.temp_bytes)
  const hint = (r: 'own' | 'all', s: StorageSum) => {
    if (!s.measured_at) return 'Measuring…'
    const who = r === 'own' ? '' : ` · ${count(s.agents, 'agent', 'agents')}${s.retired ? ` (${s.retired.toLocaleString('en-US')} retired)` : ''}${s.shared ? ` and ${count(s.shared, 'shared folder', 'shared folders')}` : ''}${s.deleted ? `, and ${count(s.deleted, 'folder', 'folders')} of deleted agents` : ''}`
    return `${size(s.bytes)}${s.temp_bytes ? `, ${size(s.temp_bytes)} of it temporary` : ', nothing temporary'}${who}`
  }
  const label = (r: 'own' | 'all', s: StorageSum) => `Empty ${r === 'own' ? 'temp folder' : 'all temp folders'} (${s.measured_at ? size(s.temp_bytes) : 'measuring…'})`
  const empty = async (all: boolean) => {
    setBusy(true); setTold('')
    let said: string
    try {
      const r = await emptyTemp(slug, node, all)
      said = `${r.at_least ? 'At least ' : ''}${size(r.freed)} freed.${r.left ? ` ${count(r.left, 'file is', 'files are')} in use and stayed.` : ''}${r.refused ? ` ${count(r.refused, 'folder is', 'folders are')} a link, so nothing was deleted there.` : ''}`
    } catch (e) { said = `Not emptied: ${e instanceof Error ? e.message : String(e)}` }
    await load()
    if (alive.current) { setTold(said); setBusy(false) }
  }
  const s = asking && now[asking]
  const oldest = now[rows.at(-1)!].measured_at
  return <SetGroup title="Storage">
    {rows.map((r) => <SetRow key={r} label={r === 'all' && kind === 'agent' && now.all.agents < 2 ? 'With its shared folder' : w[r]} hint={hint(r, now[r])}>
      <button type="button" disabled={busy || !now[r].measured_at || !now[r].temp_bytes} onClick={() => setAsking(r)}>{label(r, now[r])}</button>
    </SetRow>)}
    <SetRow label="Last measured" hint={<span role="status">{told && `${told} `}{measuring ? `Measuring ${count(now.measuring, 'folder', 'folders')}…` : ''}{!oldest ? '' : measuring ? ` The numbers are from ${clock(oldest)}.` : told ? `Measured at ${clock(oldest)}.` : clock(oldest)}</span>}>
      <button type="button" disabled={busy || measuring} onClick={() => { void measureStorage(slug, node).then(() => load(), () => {}) }}>Measure again</button>
    </SetRow>
    {s && <ConfirmModal title={asking === 'own' ? 'Empty the temp folder?' : 'Empty all temp folders?'} confirmLabel={`Empty (${size(s.temp_bytes)})`} close={() => setAsking(null)}
      onConfirm={() => { void empty(asking === 'all') }}
      body={<><p>{size(s.temp_bytes)} in {asking === 'own' ? w.ownTemp : `${s.temp_folders.toLocaleString('en-US')} ${w.allTemp}`}{node ? ` ${node}` : ''} is deleted and cannot be brought back. Build caches have to be made again.{s.measured_at && ` Measured at ${clock(s.measured_at)}.`}</p>
        {s.also_used_by.length > 0 && <p className="ask-warn" role="alert">{s.also_used_by.join(', ')} {s.also_used_by.length === 1 ? 'uses' : 'use'} one of these folders too.</p>}
        {s.working.length > 0 && <p className="ask-warn" role="alert">Working right now: {s.working.slice(0, 8).join(', ')}{s.working.length > 8 && ` and ${s.working.length - 8} more`}. What they run may fail when its files go.</p>}</>} />}
  </SetGroup>
}
