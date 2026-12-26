import { createContext, useCallback, useContext, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import type { RecordSession, SubscriptionInput } from './recordfeed'
import type { PolledStatus } from './canvas/shared'
import type { MailReaction } from './types'

/** App owns one controller per selected org. Panels consume its exact cursor
 * and overlapping sets; they neither open another socket nor fetch a baseline.
 */
// Capability can be known one render before the session effect installs its
// controller. Keep that state distinct from the legacy protocol.
export const OrgRecordContext = createContext<{ slug: string; session: RecordSession | null } | null>(null)
/** How the org's last read went. On its own, because it changes with every read and every open desk reads the context above. */
export const OrgRecordStatusContext = createContext<PolledStatus | undefined>(undefined)
/** The value for `OrgRecordContext`: one object while it says the same. Every open desk reads it, so a new one for each
 *  render of the app drew them all again. */
export function useOrgRecordContext(slug: string | null, open: { slug: string; session: RecordSession } | null) {
  const session = open?.slug === slug ? open?.session ?? null : null
  return useMemo(() => slug ? { slug, session } : null, [slug, session])
}
const emptySubscribe = () => () => {}
const emptySnapshot = () => null

/** Exact-reference readers need org commits, not runtime token/clock updates.
 * Select a primitive cursor so runtime-only publications do not rerender them. */
export function useOrgRecordCursor(slug: string): string | null {
  const context = useContext(OrgRecordContext)
  const session = context?.slug === slug ? context.session : null
  const snapshot = useCallback(() => {
    const c = session?.getSnapshot()?.cursor
    return c ? JSON.stringify([c.org_uuid, c.incarnation, c.rev]) : null
  }, [session])
  return useSyncExternalStore(session?.listen ?? emptySubscribe, snapshot)
}

/** The org's commits for an effect that reads something again after them, WITHOUT drawing its component: the current
 *  cursor, and a listener called once per commit (never for a running counter). A component that only wants to know when
 *  to ask again uses this and not `useOrgRecordCursor`, which draws it for every commit. */
export function useOrgCommits(slug: string): { cursor: () => string | null; listen: (fn: () => void) => () => void } {
  const context = useContext(OrgRecordContext)
  const session = context?.slug === slug ? context.session : null
  return useMemo(() => {
    const cursor = () => {
      const c = session?.getSnapshot()?.cursor
      return c ? JSON.stringify([c.org_uuid, c.incarnation, c.rev]) : null
    }
    return { cursor, listen: (fn) => {
      if (!session) return () => {}
      let last = cursor()
      return session.listen(() => { const now = cursor(); if (now !== last) { last = now; fn() } })
    } }
  }, [session])
}

type MailReactions = ReadonlyMap<string, readonly MailReaction[]>
const NO_REACTIONS: MailReactions = new Map()
const reactionsOf = new WeakMap<RecordSession, { records: unknown; key: string; value: MailReactions }>()
/** The reactions on the user's own mail, by mail id. ⚠ A DESK MUST NOT READ `useOrgRecords`: that is every record of the
 *  org and every running counter, so each open desk was drawn again for each of them (measured 2026-12-26: with 37 desks
 *  in the switchboard the window was blocked 67-82 % of the time). This keeps one map per session for all desks, the same
 *  one until a reaction really changes. */
export function useUserMailReactions(slug: string): MailReactions {
  const context = useContext(OrgRecordContext)
  const session = context?.slug === slug ? context.session : null
  const snapshot = useCallback(() => {
    const records = session?.getSnapshot()?.records
    if (!session || !records) return NO_REACTIONS
    const last = reactionsOf.get(session)
    // a counter alone publishes the same tables again
    if (last?.records === records) return last.value
    const value = new Map<string, readonly MailReaction[]>()
    for (const entity of ['user_outbox:shared', 'user_inbox', 'user_mail_log:shared']) for (const row of records.get(entity)?.values() ?? []) {
      const mail = row as { id?: string | null; reactions?: readonly MailReaction[] }
      if (mail.id && mail.reactions?.length) value.set(mail.id, mail.reactions)
    }
    const key = JSON.stringify([...value]), same = last?.key === key
    reactionsOf.set(session, { records, key, value: same ? last.value : value })
    return same ? last.value : value
  }, [session])
  return useSyncExternalStore(session?.listen ?? emptySubscribe, snapshot)
}

/** Every record of the org, for the panels that show them. It changes with each of them and with each running counter. */
export function useOrgRecords(slug: string) {
  const context = useContext(OrgRecordContext)
  const session = context?.slug === slug ? context.session : null
  return useSyncExternalStore(session?.listen ?? emptySubscribe, session?.getSnapshot ?? emptySnapshot)
}

/** Declarations, not prior membership. A changed declaration releases its set
 * before subscribing again; a late answer cannot restore the released set.
 */
export function useOrgRecordSubscription(slug: string, input: SubscriptionInput | null): boolean {
  const context = useContext(OrgRecordContext)
  const session = context?.slug === slug ? context.session : null
  const encoded = JSON.stringify(input)
  const [answer, setAnswer] = useState({ session, encoded, ready: false })
  const declaration = useMemo(() => JSON.parse(encoded) as SubscriptionInput | null, [encoded])
  useEffect(() => {
    if (!session || !declaration) return
    return session.subscribe(declaration, ready => setAnswer({ session, encoded, ready }))
  }, [session, declaration])
  return !!declaration && answer.session === session && answer.encoded === encoded && answer.ready
}
