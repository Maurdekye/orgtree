import { useEffect, useState } from 'react'
import { req } from './api'
import { DocumentDownload } from './canvas/download'
import { PickField } from './canvas/pickfield'
import { MockupOpen } from './canvas/docs'
import { AutorenewIcon } from './icons'
import { isNoticeRow } from './events/decode'
import { useOtherPerson } from './people'

type Collection = { id: string; label: string; needs_node: boolean }
type Sources = { collections: Collection[]; nodes: { id: string; state: string; generation: number }[] }
type Page = { items: Record<string, unknown>[]; total: number; next_cursor: string | null }
const text = (value: unknown) => typeof value === 'string' ? value : ''

/** The retained-history browser. A SETTINGS TAB since the header cleanup
 * (user 2026-09-10): the prominent header button gave low-priority history
 * a whole chrome seat, so the browser now renders inside the org Settings
 * modal's History tab — same data, same paging, no modal of its own. */
export function HistoryView({ slug }: { slug: string }) {
  const [sources, setSources] = useState<Sources | null>(null)
  const [section, setSection] = useState('user-mail')
  const [node, setNode] = useState('')
  const [cursors, setCursors] = useState([''])
  const [page, setPage] = useState<Page | null>(null)
  const [error, setError] = useState('')
  const [refresh, setRefresh] = useState(0)
  // total against partial payloads: a stubbed or older backend must render
  // an empty browser, never crash the whole settings modal
  const needsNode = sources?.collections?.find(c => c.id === section)?.needs_node
  useEffect(() => {
    let active = true
    setSources(null)
    req<Sources>(`/api/orgs/${encodeURIComponent(slug)}/history`).then(value => {
      if (active) { setSources(value); setNode(value?.nodes?.[0]?.id ?? '') }
    }).catch(err => { if (active) setError(String(err)) })
    return () => { active = false }
  }, [slug])
  useEffect(() => {
    let active = true
    setPage(null); setError('')
    if (!sources || (needsNode && !node)) return
    const query = new URLSearchParams({ node, cursor: cursors[cursors.length - 1] ?? '', limit: '50' })
    req<Page>(`/api/orgs/${encodeURIComponent(slug)}/history/${section}?${query}`).then(value => {
      if (active) setPage(value)
    }).catch(err => { if (active) setError(String(err)) })
    return () => { active = false }
  }, [slug, sources, section, node, cursors, refresh, needsNode])
  const restart = () => { setCursors(['']); setRefresh(v => v + 1) }
  return <>
    <div style={{ display: 'flex', gap: 12, alignItems: 'center', flexWrap: 'wrap' }}>
      <label>Records <select aria-label="History records" value={section} onChange={e => {
        setSection(e.target.value); setCursors([''])
      }}>{sources?.collections?.map(c => <option key={c.id} value={c.id}>{c.label}</option>)}</select></label>
      {/* THE searchable picker wherever an agent is chosen (USER 2026-12-04; pickfield.tsx): an org's history
          lists every agent it ever had */}
      {needsNode && <label>Agent <PickField label="History agent" value={node}
        options={(sources?.nodes ?? []).map(n => ({ id: n.id, kind: 'plain' as const, label: n.state === 'live' ? n.id : `${n.id} (${n.state})` }))}
        onPick={o => { setNode(o.id); setCursors(['']) }} /></label>}
      <button type="button" className="iconbtn" aria-label="Refresh history" title="Refresh history" onClick={restart}><AutorenewIcon fontSize="inherit" /></button>
    </div>
    <p className="dim">Records are kept until manually removed. Newest entries appear first.</p>
    {error && <p role="alert">{error}</p>}
    {!error && !page && <p>{needsNode && !node ? 'No agents in this organization.' : 'Loading…'}</p>}
    {page && <>
      <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
        <button disabled={cursors.length === 1} onClick={() => setCursors(c => c.slice(0, -1))}>Newer</button>
        <span>{page.total ?? 0} records · page {cursors.length}</span>
        <button disabled={!page.next_cursor} onClick={() => setCursors(c => [...c, page.next_cursor!])}>Older</button>
      </div>
      {!page.items?.length && <p>No records in this collection.</p>}
      <div style={{ maxHeight: '60vh', overflow: 'auto' }}>
        {page.items?.map((row, i) => <HistoryEntry key={`${cursors.length}:${i}`} row={row} slug={slug} section={section} />)}
      </div>
    </>}
  </>
}

function HistoryEntry({ row, slug, section }: { row: Record<string, unknown>; slug: string; section: string }) {
  const body = text(row.body) || text(row.text) || text(row.q) || text(row.gist)
  const title = text(row.title) || text(row.kind) || text(row.role) || text(row.op) || text(row.file) || 'Record'
  const actor = text(row.node) || text(row.from) || text(row.actor) || text(row.peer)
  // a user action someone else made: the row may name its recipient, so the person is said as "by Sam"
  const other = useOtherPerson(row.via)
  return <details className={isNoticeRow(row) ? 'event-notice' : undefined}
    style={{ borderBottom: '1px solid var(--border, #555)', padding: '10px 0' }}>
    <summary style={{ cursor: 'pointer' }}>
      <strong>{title}</strong>{actor && ` · ${actor}`}{other && <> · by <span data-streamer-field="external" title={other.title}>{other.name}</span></>} · {text(row.at) || text(row.ts)}
      {body && <span className="dim"> · {body.slice(0, 120)}</span>}
    </summary>
    {section === 'documents' && text(row.id) && <div>
      <DocumentDownload slug={slug} id={text(row.id)} title={title} format={text(row.format)} />
      {row.format === 'html' && <MockupOpen slug={slug} docId={text(row.id)} />}
    </div>}
    {body && <pre style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', font: 'inherit' }}>{body}</pre>}
    {text(row.a) && <pre style={{ whiteSpace: 'pre-wrap', font: 'inherit' }}>{text(row.a)}</pre>}
    {(!body || Boolean(row.detail) || Boolean(row.events)) && <pre style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{JSON.stringify(row.detail ?? row, null, 2)}</pre>}
  </details>
}
