// canvas/threadrefs.ts — a `@thread:<org>/<contact address>/<name>` reference is judged against the thread that
// has that contact and that name NOW (Orgtree 4.9.0, docs/rust-engine/hub-threads.md section 9).
//
// The org's feed lists its open and its linked threads (hubthreads.ts store): one of those is ready at once. A
// thread the feed does not list may be closed with no link, or may not exist, and only the engine's whole list
// tells the two apart. This is the `refnames` reader over that list (`getOrgThreads`), read for the references on
// screen and read again whenever the org's threads change. A thread it does not hold is `absent`: the chip says
// unavailable and shows nothing of any thread. A thread made again under the same name is the one that answers.
//
// ⚠ A REFERENCE ONLY NAMES A THREAD. Nothing here creates, reopens, binds or requests one, and a missing thread
// never falls back to the main conversation: the org mailbox window decides the same way when it is opened
// (mail.tsx, the thread view).

import { getOrgThreads } from '../api'
import type { HubThread } from '../types'
import { hubThreadOf, hubThreadsOf, onHubThreadsChanged, threadKey, threadTitle } from './hubthreads'
import { refKey, refNames } from './refnames'
import type { RefNameAnswer } from './refnames'
import type { RefOutcome } from './reflinks'
import type { TypedRef } from './workrefs'

refNames.register({
  kinds: ['thread'],
  // one read answers for every thread asked about: the list is the org's whole one
  batch: 64,
  async read(org, ids) {
    const { threads } = await getOrgThreads(org)
    const have = new Map(threads.map((t) => [threadKey(t.peer, t.name), t]))
    const found = new Map<string, unknown>()
    for (const { id } of ids) {
      const row = have.get(id)
      if (row) found.set(refKey('thread', id), row)
    }
    return found
  },
  name: (_kind, row) => {
    const t = row as HubThread
    return { label: t.name, title: threadTitle(t, t.peer, t.name) }
  },
})
// a thread was made, closed, removed or relinked: the kept answers may be stale
onHubThreadsChanged((org) => refNames.invalidate(org, ['thread']))

/** What a surface says of one thread reference of its own org. `route` is whether this window can open its org
 *  mailbox at a thread (agentmentions.tsx `orgInboxThreadRoute`); `named` is the name reader's answer
 *  (`useRefNames`), asked only for a thread the feed does not list. */
export interface ThreadRefAnswer { outcome: RefOutcome; title?: string }
export const ORG_INBOX_NOT_HERE = 'The org mailbox is not opened from this window'
export const NO_THREADS_ENGINE = 'This Orgtree engine has no threads'
export function threadRefAnswer(org: string, ref: TypedRef, route: 'ready' | 'closed' | 'none', closedWhy: string,
  named?: (ref: TypedRef) => RefNameAnswer | undefined, nowMs = Date.now()): ThreadRefAnswer {
  // ⚠ THE WINDOW FIRST: a thread that exists but cannot be opened from here is "not from here", never "missing"
  if (route === 'none') return { outcome: 'elsewhere', title: ORG_INBOX_NOT_HERE }
  if (route === 'closed') return { outcome: 'elsewhere', title: closedWhy }
  const feed = hubThreadsOf(org)
  if (feed && !feed.known) return { outcome: 'absent', title: NO_THREADS_ENGINE }
  const contact = ref.contact ?? ''
  const listed = hubThreadOf(org, contact, ref.id)
  if (listed) return { outcome: 'ready', title: threadTitle(listed, listed.peer, listed.name, nowMs) }
  const answer = named?.(ref)
  // no reader on this surface: the chip stays a control and the window reports what it finds
  if (!answer) return { outcome: 'ready' }
  return answer.outcome === 'ready' ? { outcome: 'ready', title: answer.title } : { outcome: answer.outcome }
}
