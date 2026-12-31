// canvas/deaddesk.tsx — the project desk's DEAD LETTERS tab (Orgtree 4.4.0;
// docket `project-dead-letter-queue-failed-ack-queue-jobs-a`, user 2026-10-18
// 19:38Z-19:40Z). Shown while the project holds open dead letters: ack-queue
// jobs that ran out of attempts. Each row has the sender, the job, how many
// times it was handed out and how it last ended, as one sentence. The job's
// text folds as a transcript card's own text does and "Details" opens the
// attempts as its "Context" does (USER 2026-12-31: "remove the details button
// and make the details expans below like the context in a typical transcript
// card"), so nothing moves and the text appears once.
// Retry puts the job back in the queue with its attempts reset; drop closes it
// with a reason (it leaves the list and the count and stays readable under
// "Show dropped"). The lists come from the `dead_letters` op, re-read whenever
// the project's open count changes; the buttons are the user's (the desktop's
// viewer), as the project's agents' through orgtree_project.

import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { ToastFn } from '../types'
import { fmtAge } from '../timefmt'
import { ageTitle } from './listage'
import { md } from './shared'
import type { CanvasNode, OpFn } from './shared'
import { AgentLink, nodeTierOf } from './identity'
import { ageClockNow, subscribeAgeClock } from './desk'
import { ReceivedMailBody } from './mailpreview'
import { UserMention, isUserName } from './usermention'
import type { RefRoutes } from './reflinks'

interface Ended { how?: string | null; why?: string | null; at?: string | null }
interface Attempt { n: number; by?: string | null; at?: string | null; ended?: Ended | null }
interface Letter {
  id: string; from: string; at: string; preview?: string; attempts?: number; by?: string | null; why?: string | null
  how?: string | null; dead_at?: string | null; attachments?: number; retried?: number
  dropped?: { by?: string | null; reason?: string | null; at?: string | null } | null
}
interface Detail extends Letter { body?: string; history?: Attempt[] }
interface DeadList { project: string; total: number; dropped: number; letters: Letter[] }

/** "2 attempts", "1 attempt" */
const attemptsText = (n?: number) => `${n ?? 0} attempt${n === 1 ? '' : 's'}`

/** how a hand-out ended, after the holder's name; the engine's reasons already read that way ("was halted") */
const HOW: Record<string, string> = { released: 'gave it back', timed_out: 'did not acknowledge it', taken_back: 'had it taken back', failed: 'failed' }
const ending = (why?: string | null, how?: string | null) => why ? why.replace(/\back\b/g, 'acknowledge') : how ? HOW[how] ?? how.replace(/_/g, ' ') : ''

export function DeadLettersView({ node, map, onJump, op, toast, refs }: {
  node: CanvasNode; map: Map<string, CanvasNode>; onJump?: (id: string) => void; op: OpFn; toast: ToastFn; refs?: RefRoutes
}) {
  useSyncExternalStore(subscribeAgeClock, ageClockNow, ageClockNow)
  const [list, setList] = useState<DeadList | null>(null)
  const [dropped, setDropped] = useState(false)
  const [details, setDetails] = useState<ReadonlyMap<string, Detail>>(new Map())
  const [dropping, setDropping] = useState<string | null>(null)
  const [reason, setReason] = useState('')
  const [bump, setBump] = useState(0)
  const count = node.dead_letters ?? 0
  // the host may hand a new `op` each render: read through a ref, so only the list re-reads
  const opRef = useRef(op); opRef.current = op
  useEffect(() => {
    let live = true
    opRef.current({ op: 'dead_letters', node: node.id, include_dropped: dropped })
      .then((r) => { if (live) setList(r as unknown as DeadList) })
      .catch(() => {})   // `op` toasts the refusal
    return () => { live = false }
  }, [node.id, count, dropped, bump])
  // the list carries previews: each job's whole text and its attempts follow, one read at a time in list order, once per
  // giving-up; the first refusal ends the round, so it is told once
  const detailKey = (l: Letter) => `${node.id}/${l.id}/${l.dead_at ?? ''}`
  useEffect(() => {
    let live = true
    void (async () => {
      for (const l of list?.letters ?? []) {
        if (!live) return
        if (details.has(detailKey(l))) continue
        const read = await opRef.current({ op: 'dead_letters', node: node.id, id: l.id }).catch(() => null)
        if (!read || !live) return
        setDetails((known) => new Map(known).set(detailKey(l), read as unknown as Detail))
      }
    })()
    return () => { live = false }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list, node.id])
  const reread = () => setBump((n) => n + 1)
  const who = (id: string) => isUserName(id) || id === '@user' ? <UserMention refs={refs} />
    : map.has(id) ? <AgentLink id={id} tier={nodeTierOf(map.get(id))} onFocus={onJump} /> : <span>{id}</span>
  const letters = list?.letters ?? []
  const retry = (l: Letter) => {
    op({ op: 'dead_letter_retry', node: node.id, id: l.id })
      .then(() => { toast([`dead letter ${l.id} of project ${node.id} is back in the queue with its attempts reset`]); reread() })
      .catch(() => {})
  }
  const drop = (l: Letter) => {
    op({ op: 'dead_letter_drop', node: node.id, id: l.id, reason: reason.trim() })
      .then(() => { toast([`dead letter ${l.id} of project ${node.id} dropped`]); setDropping(null); setReason(''); reread() })
      .catch(() => {})
  }
  return (
    <div className="desk-tabpanel project-dead-letters">
      <div className="gallery-head desk-presented-head dead-head">
        <b>Dead letters</b>
        <span className="dim">Jobs that no agent finished. Each one stays here until you retry or drop it.</span>
        <label className="docket-check" title="include the jobs that were dropped">
          <input type="checkbox" data-action="show-dropped" checked={dropped} onChange={(e) => setDropped(e.target.checked)} />
          Show dropped
          {list && list.dropped > 0 && <span className="docket-check-n"> · {list.dropped}</span>}
        </label>
      </div>
      {list && letters.length === 0 && <div className="dim dead-empty">
        {list.dropped > 0 ? 'No open jobs here. Tick Show dropped to see the dropped ones.' : 'No job has been given up.'}</div>}
      <div className="dead-list">
        {letters.map((l) => {
          const detail = details.get(detailKey(l)), attempts = detail?.history ?? []
          return (
            <article key={l.id} className={'dead-row' + (l.dropped ? ' dropped' : '')} data-dead={l.id}>
              <div className="dead-summary">
                <span className="dead-from">{who(l.from)}</span>
                <span className="dim dead-sent" title={ageTitle(l.at, 'sent')}>sent {fmtAge(l.at)} ago</span>
                <span className="spacer" />
                {!l.dropped && <>
                  <button type="button" data-action="retry"
                    title="put the job back in the queue with its attempts reset" onClick={() => retry(l)}>retry</button>
                  <button type="button" className="danger" data-action="drop" title="close the job with a reason"
                    onClick={() => { setDropping(dropping === l.id ? null : l.id); setReason('') }}>drop</button>
                </>}
              </div>
              <div className="dead-text">{detail
                ? <ReceivedMailBody html={md(detail.body ?? '')} world={refs?.world} onOpen={refs?.onOpen} />
                : <div className="dead-preview">{l.preview ?? ''}</div>}</div>
              <div className="dead-why dim">
                Given up{l.dead_at && <span title={ageTitle(l.dead_at, 'given up')}> {fmtAge(l.dead_at)} ago</span>} after {attemptsText(l.attempts)}
                {l.by ? <>: {who(l.by)} {ending(l.why, l.how)}</> : l.why && `: ${ending(l.why)}`}
                {(l.retried ?? 0) > 0 && ` · retried ${l.retried}× before`}
              </div>
              {l.dropped && <div className="dead-why dim">
                Dropped{l.dropped.at && <span title={ageTitle(l.dropped.at, 'dropped')}> {fmtAge(l.dropped.at)} ago</span>}
                {l.dropped.by && <> by {who(l.dropped.by)}</>}{l.dropped.reason && `: ${l.dropped.reason}`}
              </div>}
              {dropping === l.id && <div className="dead-drop">
                <input type="text" data-field="drop-reason" placeholder="why is this job dropped?" value={reason}
                  onChange={(e) => setReason(e.target.value)} />
                <button type="button" className="danger" data-action="confirm-drop" disabled={!reason.trim()}
                  onClick={() => drop(l)}>drop it</button>
                <button type="button" data-action="cancel-drop" onClick={() => setDropping(null)}>cancel</button>
              </div>}
              <details className="event-context">
                <summary>Details</summary>
                {!detail ? <div className="dim">reading…</div>
                  : attempts.length === 0 ? <div className="dim">No attempt history was kept for this job.</div>
                    : attempts.map((a) => (
                      <div key={a.n} className="dead-attempt">
                        <span className="dim">Attempt {a.n}</span>
                        {a.by && who(a.by)}
                        <span>{a.ended ? ending(a.ended.why, a.ended.how) || 'ended' : 'still holds it'}</span>
                        {a.at && <span className="dim" title={ageTitle(a.at, 'handed out')}>started {fmtAge(a.at)} ago</span>}
                      </div>
                    ))}
              </details>
            </article>
          )
        })}
      </div>
    </div>
  )
}
