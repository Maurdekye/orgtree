import { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { getHistory, getInbox, getNodeInbox } from './api'
import { usePolled, usePolledStatus } from './canvas/shared'
import type { PolledStatus } from './canvas/shared'
import { OrgRecordContext, OrgRecordStatusContext, useOrgRecords, useOrgRecordSubscription } from './recordsession'
import { projectHistory, projectMailbox, projectUserInbox } from './recordpanels'
import { RecordPanelSelection } from './recordpanelselection'
import { resolveRecordSelection } from './recordtransport'

export function useRecordsEnabled(slug: string): boolean {
  return useContext(OrgRecordContext)?.slug === slug
}

export function useRecordInbox(slug: string, refreshKey: unknown = 0) {
  const enabled = useRecordsEnabled(slug), view = useOrgRecords(slug)
  const legacy = usePolledStatus(() => getInbox(slug), [slug], 5000, refreshKey, !enabled)
  const value = useMemo(() => view ? projectUserInbox(view.records) : null, [view])
  const status = useMemo<PolledStatus>(() => ({ loading: !view, failed: false, stale: false,
    unavailable: false, at: view ? Date.now() : null, error: null }), [view])
  const lastRead = useContext(OrgRecordStatusContext)
  const reported = enabled ? lastRead : undefined
  return enabled ? { value, status: reported ? { ...reported,
    loading: !view && !reported.failed, stale: !!view && reported.failed,
    unavailable: !view && reported.failed } : status } : legacy
}

function usePanelAgent(slug: string, name: string) {
  const context = useContext(OrgRecordContext)
  const session = context?.slug === slug ? context.session : null
  const view = useOrgRecords(slug)
  const own = view ? JSON.stringify([view.cursor.org_uuid, view.cursor.incarnation]) : ''
  const [answer, setAnswer] = useState({ session, name, own: '', id: null as string | null, error: null as Error | null })
  const [surface, setSurface] = useState<HTMLElement | null>(null)
  const resolver = useRef<RecordPanelSelection | null>(null)
  const retry = useCallback(() => resolver.current?.retry(), [])
  useEffect(() => {
    if (!session) return
    const selection = new RecordPanelSelection(session, name, request => resolveRecordSelection(slug, request),
      (id, error) => {
        const c = session.getSnapshot()?.cursor
        setAnswer({ session, name, own: c ? JSON.stringify([c.org_uuid, c.incarnation]) : '', id, error })
      })
    resolver.current = selection
    return () => { selection.dispose(); resolver.current = null }
  }, [session, slug, name])
  useEffect(() => {
    const owner = surface?.ownerDocument.defaultView
    owner?.addEventListener('focus', retry)
    return () => owner?.removeEventListener('focus', retry)
  }, [surface, retry])
  const current = answer.session === session && answer.name === name && answer.own === own
  return { id: current ? answer.id : null, error: current ? answer.error : null, retry,
    ref: setSurface, onFocus: retry }
}

export function useRecordMailbox(slug: string, name: string) {
  const enabled = useRecordsEnabled(slug), selection = usePanelAgent(slug, name), view = useOrgRecords(slug)
  const agent = selection.id
  const ready = useOrgRecordSubscription(slug, agent ? { windows: [{ kind: 'agent_mail', agent }], agents: [agent] } : null)
  const legacy = usePolled(() => getNodeInbox(slug, name), [slug, name], 5000, 0, !enabled)
  const value = useMemo(() => view && agent && ready ? projectMailbox(view.records, view.runtime, agent) : null, [view, agent, ready])
  return { ...selection, value: enabled ? value : legacy }
}

export function useRecordHistory(slug: string, name: string) {
  const enabled = useRecordsEnabled(slug), selection = usePanelAgent(slug, name), view = useOrgRecords(slug)
  const agent = selection.id
  const ready = useOrgRecordSubscription(slug, agent ? { windows: [{ kind: 'agent_history', agent }] } : null)
  const legacy = usePolled(() => getHistory(slug, name).then(r => r.items), [slug, name], 5000, 0, !enabled)
  const value = useMemo(() => view && agent && ready ? projectHistory(view.records, agent) : null, [view, agent, ready])
  return { ...selection, value: enabled ? value : legacy }
}
