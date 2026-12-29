// shell/orgrows.tsx — the organization list rows.
//
// Moved out of App.tsx so the Homepage view and the compact menu can render
// them without importing App.tsx, which renders both. App.tsx re-exports the
// component, so every existing importer is unaffected.
import { useEffect, useRef, useState } from 'react'
import { useContextMenu } from '../canvas/contextmenu'
import { orgMenuEntries, orgTitle } from '../canvas/orgidentity'
import { retryOrg } from '../api'
import { useAppValue } from '../appfeed'
import { AutorenewIcon, DeleteIcon, RemoteIcon } from '../icons'
import { accessOf, remoteTitle, useRemotes } from '../remotes'
import { AccessBadge } from '../canvas/accessbadge'
import { AddRemoteEngine, RemoteGroupHead } from './remotes'
import type { OrgFreshness } from '../orgstatus'
import type { OrgListEntry } from '../types'

/** The org list rows — the same columns the tray's primary-click list shows
 * (user spec 2026-09-10): an activity cell (spinner ONLY while that org has a
 * turn executing), the name, and an always-visible n/m count where n = agents
 * active now (`working`, supervisor.working_count()) and m = currently hired
 * agents (`live`). Every row renders every cell so the columns line up when
 * idle; a row without `working` shows its hired count alone rather than
 * inventing a zero. */
export function OrgRows({ orgs, slug, onPick, onDelete, freshness = 'current',
  ageMs = 0, openLabel, nested = false }: {
  orgs: OrgListEntry[]; slug: string | null
  onPick: (slug: string) => void; onDelete: (org: OrgListEntry) => void
  /** how old these rows' STATUS values are (`orgstatus.ts`). Defaults to
   *  'current' so every caller that has no freshness to report — and every
   *  test that mounts fixed rows — reads exactly as it always did. */
  freshness?: OrgFreshness
  ageMs?: number
  /** slugs already open in another window, labelled instead of counted. Empty
   *  in the browser, where there is only ever one window. */
  openLabel?: (slug: string) => string | null
  /** one row re-rendered by UnavailableOrgRow: the import lines belong to
   *  the list, not to each row */
  nested?: boolean
}) {
  const menu = useContextMenu()
  const failures = useAppValue<ImportFailure[]>('import_failures') ?? []
  // Organizations of remote engines (remotes.ts) follow this computer's own,
  // each engine's under its heading. A heading shows also for an engine with
  // no organization in the list, so a connection is never invisible.
  const remotes = useRemotes()
  const local = nested ? orgs : orgs.filter((o) => !o.remote)
  // ⚠ THE SPINNER AND THE COUNTS ARE THE STATUS, and status is the one thing
  // an unfresh snapshot may not assert. The spinner is the loudest claim in
  // the row — an animation that says "a turn is executing now" — so it is
  // suppressed whenever the numbers behind it predate the open or have stopped
  // refreshing, rather than spinning on somebody's memory of three minutes
  // ago. Names, ordering, badges and every navigation affordance are
  // untouched: those are not status and they do not go stale on this timescale.
  const current = freshness === 'current'
  const staleTitle = freshness === 'loading'
    ? 'checking current status…'
    : `active / hired agents — from ${Math.round(ageMs / 1000)}s ago, not refreshing`
  const row = (o: OrgListEntry) => {
      if (o.state === 'unavailable') return <UnavailableOrgRow key={o.slug}
        org={o} onPick={onPick} onDelete={onDelete} />
      const already = openLabel?.(o.slug) ?? null
      // a remote organization's numbers are status too: while its engine is
      // away they are the last known ones and are not offered as current
      const engine = o.remote ? remotes.find((r) => r.id === o.remote!.id) : undefined
      const away = !!o.remote && o.remote.state !== 'connected'
      // open questions + unread urgent mail + attention-flagged tickets, the
      // Attention view's own three kinds (engine `attention`, live per org):
      // above 0 the row is lit and the number takes the spinner's place
      const attn = o.attention ?? 0
      return (
      <div key={o.slug} role="button" tabIndex={0}
        title={o.remote ? remoteTitle(engine ?? { name: o.remote.name, url: '' }, o.remote, o.slug) : orgTitle(o.slug)}
        onContextMenu={e => menu.open(e, orgMenuEntries(e.currentTarget, o.slug, () => onPick(o.slug), () => onDelete(o)))}
        className={'org' + (o.slug === slug ? ' current' : '') + (attn > 0 ? ' attn' : '') + (o.remote ? ' org-remote' : '') + (away ? ' org-remote-away' : '')}
        onClick={() => onPick(o.slug)}
        onKeyDown={(e) => { if (e.key === 'Enter') onPick(o.slug) }}>
        <span className="org-activity">
          {attn > 0 &&
            <span className="org-attn-badge"
              title={`${attn} thing${attn === 1 ? '' : 's'} need${attn === 1 ? 's' : ''} your attention`}>
              {attn > 99 ? '99+' : attn}</span>}
          {attn === 0 && current && !away && (o.working ?? 0) > 0 &&
            <span className="working-ct"
              title={`${o.working} agent${o.working === 1 ? '' : 's'} active — a turn executing now`}>
              <AutorenewIcon fontSize="inherit" className="cc-spin" /></span>}
        </span>
        <span className="org-name">
          {o.remote && <RemoteIcon fontSize="inherit" className="org-remote-mark" />}
          <span className="org-name-text">{o.name}</span>
          {engine && <AccessBadge access={accessOf(engine)} />}
          {already && <span className="org-open-badge">{already}</span>}
        </span>
        <span className={'org-counts dim'
          + (freshness === 'loading' ? ' org-counts-loading' : '')
          + (freshness === 'stale' ? ' org-counts-stale' : '')}
          title={away ? 'not connected: no current numbers' : current ? 'active / hired agents' : staleTitle}>
          {away ? '' : freshness === 'loading' ? '…'
            : typeof o.working === 'number' ? `${o.working}/${o.live}` : `${o.live}`}
        </span>
        <button className="org-del"
          onClick={(e) => { e.stopPropagation(); onDelete(o) }}><DeleteIcon fontSize="inherit" /></button>
      </div>
      )
  }
  return <>
    {menu.node}
    {local.map(row)}
    {!nested && failures.map((f) => <ImportFailureRow key={`${f.source}:${f.org}`} failure={f} />)}
    {!local.length && !(failures.length && !nested) &&
      <div className="dim pad">no organizations yet</div>}
    {!nested && remotes.map((remote) => <div key={remote.id} className="org-remote-group" role="group"
      aria-label={'organizations on ' + remote.name}>
      <RemoteGroupHead remote={remote} />
      {orgs.filter((o) => o.remote?.id === remote.id).map(row)}
    </div>)}
    {!nested && <AddRemoteEngine />}
  </>
}

/** An org a first-start import could not copy (the engine's
 *  `import_failures`, carried by the app feed). Its import is all or nothing,
 *  so it is not in the list at all until a later start imports it: this line
 *  says where it is. Its source data was only read, never changed. */
export interface ImportFailure {
  source: string
  org: string
  name: string
  table?: string | null
  error?: string
  at?: string
  first_at?: string
  tries?: number
}

function ImportFailureRow({ failure: f }: { failure: ImportFailure }) {
  const line = `Import from ${f.source} failed${f.table ? ` (${f.table})` : ''}. `
    + `Your ${f.source} data is untouched; Orgtree retries at every start.`
  const detail = [f.error, f.tries && f.tries > 1 ? `${f.tries} starts so far` : null]
    .filter(Boolean).join(' — ')
  // the whole sentence wraps: cut at the row's width it would lose the
  // part that says nothing was lost
  return <div className="org org-unavailable org-import-failed">
    <span className="org-activity" />
    <span className="org-name" style={{ flexDirection: 'column', alignItems: 'stretch' }}>
      <span className="org-name-text">{f.name}</span>
      <span className="org-name-text dim" style={{ whiteSpace: 'normal' }}
        title={detail ? `${line}\n${detail}` : line} role="status">{line}</span>
    </span>
    <span className="org-counts" />
  </div>
}

/** An unavailable org cannot be opened or deleted. Only the lifecycle retry
 * can make it available again; the returned row also refreshes this view. */
function UnavailableOrgRow({ org, onPick, onDelete }: {
  org: OrgListEntry; onPick: (slug: string) => void
  onDelete: (org: OrgListEntry) => void
}) {
  const [row, setRow] = useState(org)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const pending = useRef(false)
  useEffect(() => { setRow(org) }, [org])
  if (row.state === 'trashed') return null
  if (row.state === 'active') return <OrgRows orgs={[row]} slug={null}
    onPick={onPick} onDelete={onDelete} nested />
  const retry = async () => {
    if (pending.current) return
    pending.current = true
    setBusy(true)
    setError(null)
    try { setRow(await retryOrg(org.slug)) }
    catch (e) { setError(e instanceof Error ? e.message : String(e)) }
    finally { pending.current = false; setBusy(false) }
  }
  const reason = error || row.state_reason || 'Could not make this organization available.'
  return <div className="org org-unavailable">
    <span className="org-activity" />
    <span className="org-name" style={{ flexDirection: 'column', alignItems: 'stretch' }}>
      <span className="org-name-text">{row.name}</span>
      <span className="org-name-text dim" title={reason} role="status">Unavailable — {reason}</span>
    </span>
    <span className="org-counts" />
    <button type="button" disabled={busy} onClick={() => { void retry() }}>
      {busy ? 'Retrying…' : 'Retry'}
    </button>
  </div>
}
