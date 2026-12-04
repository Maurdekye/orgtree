// canvas/hubthreadsui.tsx — hub threads (Orgtree 4.9.0) as the window draws them: THE link to a thread, THE menu
// of every such link, the chips under the org mailbox tile, a desk header's chips and the org mailbox window's
// Threads tab. Every decision is a pure function in hubthreads.ts; this file draws them and sends the actions.
//
// ⚠ ONE LINK, ONE BEHAVIOUR. Whatever shows a thread carries `objectNavProps('thread', threadKey, org)`, the hover
// `threadTitle` and the default click `openOrgInboxThread`; its right-click menu is `hubThreadMenuEntries`, raised
// by objectnavhost.tsx for the kind `thread`. A new surface uses `ThreadLink`, it does not build its own.
//
// NOT BUILT YET, in files that carry no mark of their own (the decisions named here exist in hubthreads.ts):
// THREADS-TODO(orgtree-desktop): OrgCanvas.tsx dropTargetAt / moveNodeDrag / endNodeDrag: a node dropped on a
//   thread chip (`threadChipDropAction`, `threadDropHint`), with a confirm dialog for `ask`.
// THREADS-TODO(orgtree-desktop): inboxreplace.tsx + modals.tsx ConfirmModal: the tile's fourth choice
//   "Open a thread…" for an agent under "ask each time" (`tileThreadChoice`), then a create-and-bind dialog.
// THREADS-TODO(orgtree-desktop): desktopsettings.tsx: the drag setting's hint should say that it also decides
//   what dropping on a thread chip does (sentence case; keep its label and option texts, weaklinks W7 pins them).
// THREADS-TODO(orgtree-desktop): mail.tsx: MailRowView / MailReadPane should show a `ThreadLink` label from
//   `mailRowThread` (org rows carry `_thread` already; project job rows `extra.org_inbox.hub_thread`); the row
//   needs the org's slug for the link. The mail tab should have a "threads" row under holders and weak links.
import { useEffect, useState, useSyncExternalStore } from 'react'
import type { ReactNode } from 'react'
import { getOrgThreads, orgThreadAction } from '../api'
import type { OrgThreadAction } from '../api'
import type { HubThread, NetHub, ToastFn } from '../types'
import { HubContactChip, ORG_INBOX_CLOSED_TOOLTIP, openOrgInboxThread, orgInboxThreadRoute, triggerHubAddress } from './agentmentions'
import { copyToClipboard } from './contextmenu'
import { NodeLink } from './identity'
import { EventCard, eventSurface } from '../events/card'
import type { MenuEntry } from './contextmenu'
import { objectNavProps } from './objectnav'
import { RefMark } from './refmarks'
import { refToken } from './reflinks'
import { DOG_H, DOG_W } from './shared'
import { ORG_INBOX_NOT_HERE } from './threadrefs'
import {
  NO_THREADS_HUB, THREAD_FOLD, THREAD_FOLD_W, heldHubThreads, hubThreadOf, hubThreadsOf, hubThreadsSupport,
  hubThreadsVersion, mergeThreads, parseThreadKey, presetLinksWords, subscribeHubThreads, threadAddress, threadChipClass,
  threadChipId, threadChips, threadContacts, threadKey, threadNodeChoices, threadNodeWords, threadPeer, threadRef,
  presetBinderArg, threadRequestRow, threadRequestWords, threadRowActions, threadRows, threadSlug, threadTitle, threadsSig, validThreadName,
} from './hubthreads'
import type { ThreadInbox, ThreadNode } from './hubthreads'

/** What this window knows of `org`'s threads, kept current (the canvas feeds the store). */
export function useHubThreads(org: string) {
  useSyncExternalStore(subscribeHubThreads, hubThreadsVersion, hubThreadsVersion)
  return hubThreadsOf(org)
}

type Link = { name: string; kind?: string }
const linkArg = (l: Link): { agent: string } | { project: string } =>
  l.kind === 'project' ? { project: l.name } : { agent: l.name }

/** Send one thread action; the engine's answer is the result (a toast, its warnings, or its error). */
function sendThread(org: string, toast: ToastFn, body: OrgThreadAction, done: string, after?: () => void): void {
  void orgThreadAction(org, body).then((r) => {
    toast([done])
    for (const w of r.warnings ?? []) toast([w])
    after?.()
  }).catch((e: Error) => toast([`error: ${e.message}`]))
}

/** THE MENU of every link to a thread (objectnavhost.tsx, kind `thread`; `key` is `threadKey`). Opening checks the
 *  route each time and never creates, reopens or binds anything. */
export function hubThreadMenuEntries(org: string, key: string, anchor: Element, toast: ToastFn,
  focusAgent?: (id: string) => void): MenuEntry[] {
  const id = parseThreadKey(key)
  if (!id) return []
  const { peer, name } = id
  const address = threadAddress(peer)
  const thread = hubThreadOf(org, peer, name)
  const route = orgInboxThreadRoute()
  const entries: MenuEntry[] = [
    { label: 'Open thread', onSelect: () => { openOrgInboxThread(address, name) }, disabled: route !== 'ready',
      title: route === 'closed' ? ORG_INBOX_CLOSED_TOOLTIP : route === 'none' ? ORG_INBOX_NOT_HERE : threadTitle(thread, peer, name) },
    // the engine's own name of the contact, `@net:<address>`: what the address helpers compare with (the user's
    // own account opens the thread with THIS org; review 2026-12-04, OT-2)
    { label: 'Open in Hubchat', onSelect: () => { void triggerHubAddress(threadPeer(peer), undefined, name) } },
  ]
  if (thread) {
    // THREADS-TODO(orgtree-desktop): the menu does not know the hubs' features (the store holds threads only), so
    // Close and Reopen are not disabled with NO_THREADS_HUB here; the engine's refusal is shown as a toast.
    const { disabled } = threadRowActions(thread, 'ok')
    const binder = thread.binder
    entries.push('sep')
    if (binder && focusAgent) entries.push({ label: `Go to ${threadNodeWords(binder)}`, onSelect: () => focusAgent(binder.name) })
    // THREADS-TODO(orgtree-desktop): "Bind…" / "Move to another binder…" and "Add a weak link…" need a node picker
    // dialog here; until then they are offered on the thread's row of the Threads tab only.
    if (binder) {
      entries.push({ label: `Unbind ${threadNodeWords(binder)}`,
        onSelect: () => sendThread(org, toast, { action: 'revoke', peer, thread: name, ...linkArg(binder), role: 'primary' },
          `${threadNodeWords(binder)} no longer holds the thread ${name}`) })
    }
    if (thread.open) {
      entries.push({ label: 'Close thread', disabled: !!disabled.close, title: disabled.close,
        onSelect: () => sendThread(org, toast, { action: 'close', peer, thread: name }, `Thread ${name} closed`) })
    } else {
      entries.push({ label: 'Reopen thread', disabled: !!disabled.reopen, title: disabled.reopen,
        onSelect: () => sendThread(org, toast, { action: 'reopen', peer, thread: name }, `Thread ${name} reopened`) })
    }
  }
  const ref = threadRef(org, peer, name)
  if (ref) {
    const token = refToken(ref)
    entries.push('sep', { label: 'Copy reference', title: token,
      onSelect: () => { void copyToClipboard(anchor, token).then((ok) => toast([ok ? 'Copied!' : 'Clipboard unavailable'])) } })
  }
  return entries
}

/** THE LINK to a thread outside running text: the reference chip's look, the shared hover and menu, and a click
 *  that opens the org mailbox window at that thread. */
export function ThreadLink({ org, peer, name, className, children }: {
  org: string; peer: string; name: string; className?: string; children?: ReactNode }) {
  useHubThreads(org)
  return (
    <button type="button" className={'ref-chip ref-thread ref-ready' + (className ? ' ' + className : '')}
      title={threadTitle(hubThreadOf(org, peer, name), peer, name)}
      {...objectNavProps('thread', threadKey(peer, name), org)}
      onClick={(e) => { e.stopPropagation(); openOrgInboxThread(threadAddress(peer), name) }}>
      <RefMark kind="thread" />{children ?? name}
    </button>
  )
}

/** THE CHIPS UNDER THE ORG MAILBOX TILE: one per open thread with a binder or a weak link, or one "N threads"
 *  chip past the limit (hubthreads.ts `threadChips`). The canvas hides them at far zoom, as it hides watchdog
 *  chips, and then runs each thread line from the tile. `hot` tells the canvas which chip is under the pointer or
 *  focused, so that it can light the queue lines of a project-bound thread. */
export function HubThreadChips({ org, inbox, position, dropId, dropHint, onHot, onFold }: {
  org: string; inbox: ThreadInbox | null | undefined
  position: (id: string) => { x: number; y: number } | undefined | null
  dropId?: string | null; dropHint?: string | null
  onHot?: (chip: HubThread | null) => void; onFold: () => void }) {
  const { threads, folded } = threadChips(inbox)
  if (!threads.length) return null
  if (folded) {
    const p = position(THREAD_FOLD)
    if (!p) return null
    return (
      <button type="button" className="wd-chip thread-chip thread-fold"
        style={{ transform: `translate(${p.x}px, ${p.y}px)`, width: THREAD_FOLD_W, height: DOG_H }}
        title={`${threads.length} threads with a binder or a weak link; click to list`}
        onPointerDown={(e) => e.stopPropagation()}
        onClick={(e) => { e.stopPropagation(); onFold() }}>{threads.length} threads</button>
    )
  }
  return (<>
    {threads.map((t) => {
      const id = threadChipId(t), p = position(id)
      if (!p) return null
      return (
        <button key={id} type="button" className={threadChipClass(t) + (dropId === id ? ' drop' : '')}
          data-drop-hint={dropId === id && dropHint ? dropHint : undefined}
          style={{ transform: `translate(${p.x}px, ${p.y}px)`, width: DOG_W, height: DOG_H }}
          title={threadTitle(t, t.peer, t.name)}
          {...objectNavProps('thread', threadKey(t.peer, t.name), org)}
          onPointerDown={(e) => e.stopPropagation()}
          onPointerEnter={() => onHot?.(t)} onPointerLeave={() => onHot?.(null)}
          onFocus={() => onHot?.(t)} onBlur={() => onHot?.(null)}
          onClick={(e) => { e.stopPropagation(); openOrgInboxThread(threadAddress(t.peer), t.name) }}>
          <span className="wd-glyph"><RefMark kind="thread" /></span>
          <span className="wd-name">{t.name}</span>
        </button>
      )
    })}
  </>)
}

/** A DESK HEADER'S THREADS: one small chip per thread the node holds, with ✕ to unbind; a weak thread link in the
 *  weak-link badge's dotted border, with ✕ to remove it. Nothing for a node that holds none. */
export function HeldThreadChips({ org, id, toast }: { org: string; id: string; toast: ToastFn }) {
  useHubThreads(org)
  const held = heldHubThreads(org, id)
  if (!held.length) return null
  return (<>
    {held.map(({ thread: t, role }) => {
      const what = role === 'weak' ? `Remove ${id}'s weak link to the thread ${t.name}` : `Unbind ${id} from the thread ${t.name}`
      return (
        <span key={role + ':' + threadKey(t.peer, t.name)} className={'badge thread-held' + (role === 'weak' ? ' weak-link' : '')}>
          <ThreadLink org={org} peer={t.peer} name={t.name} />
          <button type="button" className="chip-x" title={what} aria-label={what}
            onClick={() => sendThread(org, toast,
              { action: 'revoke', peer: t.peer, thread: t.name, ...linkArg(role === 'weak' ? { name: id } : t.binder ?? { name: id }), role },
              role === 'weak' ? `${id} no longer has a weak link to ${t.name}` : `${id} no longer holds the thread ${t.name}`)}>✕</button>
        </span>
      )
    })}
  </>)
}

type ThreadNet = { slug?: string | null; hubs?: readonly NetHub[] } | null | undefined

/** A node picker as one `select`: choosing a node sends the action at once. */
function NodeSelect({ label, choices, onPick, disabled, title }: {
  label: string; choices: { id: string; project: boolean }[]; onPick: (l: Link) => void; disabled?: boolean; title?: string }) {
  return (
    <select value="" aria-label={label} title={title} disabled={disabled || !choices.length}
      onChange={(e) => {
        const v = e.target.value
        if (v) onPick({ name: v.slice(2), kind: v.startsWith('p:') ? 'project' : 'agent' })
      }}>
      <option value="">{label}</option>
      {choices.map((c) => <option key={c.id} value={(c.project ? 'p:' : 'a:') + c.id}>{c.project ? `project ${c.id}` : c.id}</option>)}
    </select>
  )
}

/** THE ORG MAILBOX WINDOW'S THREADS TAB: every thread of the org, open and closed (the engine's whole list, with
 *  the feed's newer rows over it), with its state, its binder, its weak links and both sides' status; creating,
 *  binding, moving, unbinding, weak links, closing and reopening; the pending requests; the template's presets.
 *  The window stays a viewer: nothing is written to a contact from here. */
export function OrgThreadsTab({ slug, inbox, net, nodes, toast, onFocusAgent }: {
  slug: string; inbox: ThreadInbox | null | undefined; net?: ThreadNet; nodes: readonly ThreadNode[]
  toast: ToastFn; onFocusAgent?: (id: string) => void }) {
  const support = hubThreadsSupport(inbox, net?.hubs ?? null)
  const tierOf = new Map(nodes.map((n) => [n.id, n.tier] as const))
  const feedSig = threadsSig(inbox?.threads)
  const [all, setAll] = useState<HubThread[] | null>(null)
  const [err, setErr] = useState<string | null>(null)
  const [seq, setSeq] = useState(0)
  useEffect(() => {
    let dead = false
    getOrgThreads(slug)
      .then((r) => { if (!dead) { setAll(r.threads); setErr(null) } })
      .catch((e: Error) => { if (!dead) setErr(e.message || 'failed') })
    return () => { dead = true }
  }, [slug, feedSig, seq])
  const again = () => setSeq((n) => n + 1)
  const [contact, setContact] = useState('')
  const [title, setTitle] = useState('')
  const [binder, setBinder] = useState('')
  const [presetContact, setPresetContact] = useState<Record<string, string>>({})
  const [presetBinder, setPresetBinder] = useState<Record<string, string>>({})
  if (support === 'none') return null
  const rows = threadRows(mergeThreads(all, inbox?.threads))
  const contacts = threadContacts(net)
  const peer = threadPeer(contact), slugName = threadSlug(title)
  const canCreate = support === 'ok' && !!peer && validThreadName(slugName)
  const binders = threadNodeChoices(nodes, 'binder')
  const hubWhy = support === 'hub' ? NO_THREADS_HUB : undefined
  const requests = inbox?.thread_requests ?? [], presets = inbox?.thread_presets ?? []
  return (
    <div className="org-threads">
      {support === 'hub' && <div className="dim org-threads-note" role="note">{NO_THREADS_HUB}</div>}
      <form className="org-threads-new row" onSubmit={(e) => {
        e.preventDefault()
        if (!canCreate) return
        const to: Link | null = binder ? { name: binder.slice(2), kind: binder.startsWith('p:') ? 'project' : 'agent' } : null
        sendThread(slug, toast, { action: 'create', peer, thread: slugName, ...(to ? { ...linkArg(to), role: 'primary' as const } : {}) },
          to ? `Thread ${slugName} created and bound to ${threadNodeWords(to)}` : `Thread ${slugName} created`,
          () => { setTitle(''); again() })
      }}>
        <input aria-label="Contact" placeholder="contact (hub address)" value={contact} list={`thread-contacts-${slug}`}
          disabled={support !== 'ok'} title={hubWhy} onChange={(e) => setContact(e.target.value)} />
        <datalist id={`thread-contacts-${slug}`}>
          {contacts.map((c) => <option key={c.address} value={c.address}>{c.name ?? c.address}</option>)}
        </datalist>
        <input aria-label="Thread name" placeholder="thread name" value={title}
          disabled={support !== 'ok'} title={hubWhy} onChange={(e) => setTitle(e.target.value)} />
        <span className="dim org-threads-slug" aria-live="polite">{slugName ? <>name: <code>{slugName}</code></> : 'lowercase letters, digits and hyphens'}</span>
        <select aria-label="Binder of the new thread" value={binder} disabled={support !== 'ok'} title={hubWhy}
          onChange={(e) => setBinder(e.target.value)}>
          <option value="">no binder</option>
          {binders.map((c) => <option key={c.id} value={(c.project ? 'p:' : 'a:') + c.id}>{c.project ? `project ${c.id}` : c.id}</option>)}
        </select>
        <button type="submit" disabled={!canCreate}
          title={hubWhy ?? (canCreate ? undefined : 'Give a contact and a name')}>{binder ? 'Create and bind' : 'Create thread'}</button>
      </form>
      {requests.length > 0 && (
        <div className="org-threads-requests">
          {requests.map((r) => {
            const body = { peer: r.peer, thread: r.thread, ...linkArg({ name: r.node, kind: r.kind }), role: r.role as OrgThreadAction['role'] }
            // the feed lists every pending request with who decides it: only the user's own are answered here
            const mine = !r.decider || r.decider === 'user'
            // THE "Audience requested" card every other audience request is drawn with (hubthreads.ts
            // `threadRequestRow`), then this request's own answers
            const row = threadRequestRow(r, slug)
            return (
              <div key={r.id} className="org-threads-request" title={threadRequestWords(r)}>
                <div {...eventSurface(row, 'operator')}><EventCard row={row} profile="operator" org={slug} embedded /></div>
                <div className="row">
                {mine
                  ? <>
                      <button type="button" onClick={() => sendThread(slug, toast, { action: 'grant', ...body }, `Granted: ${threadRequestWords(r)}`, again)}>Grant</button>
                      <button type="button" onClick={() => sendThread(slug, toast, { action: 'deny', ...body }, `Denied: ${threadRequestWords(r)}`, again)}>Deny</button>
                    </>
                  : <span className="dim">waits for {r.decider}</span>}
                </div>
              </div>
            )
          })}
        </div>
      )}
      {err && <div className="dim" role="alert">The whole list did not load ({err}); open and linked threads are shown. <button type="button" onClick={again}>retry</button></div>}
      {rows.length === 0
        ? <div className="dim org-threads-empty">{all || err ? 'No threads yet.' : 'Loading threads…'}</div>
        : (
          <div className="org-threads-rows" role="list">
            {rows.map(({ key, thread: t, status, pending }) => {
              const { actions, disabled } = threadRowActions(t, support)
              const base = { peer: t.peer, thread: t.name }
              return (
                <div key={key} role="listitem" className={'org-threads-row' + (t.open ? '' : ' closed')}>
                  <span className="org-threads-name">
                    <ThreadLink org={slug} peer={t.peer} name={t.name} />
                    <HubContactChip address={threadPeer(t.peer)} thread={t.name} />
                  </span>
                  <span className="org-threads-state">
                    {status.state === 'closed' ? 'closed'
                      : <>{pending ? 'pending · ' : ''}this org: {status.ours}{status.theirs ? <> · contact: {status.theirs}</> : null}</>}
                  </span>
                  <span className="org-threads-links">
                    {t.binder ? (
                      <span className="badge thread-held">
                        {/* THE node link every surface uses (identity.tsx): tier chip, hover card, menu, click */}
                        <NodeLink id={t.binder.name} label={threadNodeWords(t.binder)} onFocus={onFocusAgent}
                          tier={t.binder.kind === 'project' ? 'project' : tierOf.get(t.binder.name)} />
                        <button type="button" className="chip-x" title={`Unbind ${threadNodeWords(t.binder)}`} aria-label={`Unbind ${threadNodeWords(t.binder)}`}
                          onClick={() => sendThread(slug, toast, { action: 'revoke', ...base, ...linkArg(t.binder!), role: 'primary' },
                            `${threadNodeWords(t.binder!)} no longer holds the thread ${t.name}`, again)}>✕</button>
                      </span>
                    ) : <span className="dim">no binder</span>}
                    {(t.weak ?? []).map((w) => (
                      <span key={w.name} className="badge thread-held weak-link">
                        <NodeLink id={w.name} tier={tierOf.get(w.name)} onFocus={onFocusAgent} />
                        <button type="button" className="chip-x" title={`Remove ${w.name}'s weak link`} aria-label={`Remove ${w.name}'s weak link`}
                          onClick={() => sendThread(slug, toast, { action: 'revoke', ...base, agent: w.name, role: 'weak' },
                            `${w.name} no longer has a weak link to ${t.name}`, again)}>✕</button>
                      </span>
                    ))}
                  </span>
                  <span className="org-threads-actions">
                    {(actions.includes('bind') || actions.includes('move')) && (
                      <NodeSelect label={t.binder ? 'Move to…' : 'Bind to…'} choices={threadNodeChoices(nodes, 'binder', t)}
                        onPick={(l) => sendThread(slug, toast, { action: 'grant', ...base, ...linkArg(l), role: 'primary' },
                          `${threadNodeWords(l)} now holds the thread ${t.name}`, again)} />
                    )}
                    {actions.includes('weak') && (
                      <NodeSelect label="Add weak link…" choices={threadNodeChoices(nodes, 'weak', t)}
                        onPick={(l) => sendThread(slug, toast, { action: 'grant', ...base, agent: l.name, role: 'weak' },
                          `${l.name} has a weak link to ${t.name}`, again)} />
                    )}
                    {actions.includes('close') && (
                      <button type="button" disabled={!!disabled.close} title={disabled.close}
                        onClick={() => sendThread(slug, toast, { action: 'close', ...base }, `Thread ${t.name} closed`, again)}>Close</button>
                    )}
                    {actions.includes('reopen') && (
                      <button type="button" disabled={!!disabled.reopen} title={disabled.reopen}
                        onClick={() => sendThread(slug, toast, { action: 'reopen', ...base }, `Thread ${t.name} reopened`, again)}>Reopen</button>
                    )}
                  </span>
                </div>
              )
            })}
          </div>
        )}
      {presets.length > 0 && (
        <div className="org-threads-presets">
          <div className="dim">Thread presets from the template</div>
          {presets.map((p) => {
            const to = threadPeer(presetContact[p.id] ?? '')
            // a preset whose binder was left out of the template is used only once someone is chosen for it
            const binderArg = presetBinderArg(p, presetBinder[p.id])
            return (
              <div key={p.id} className="org-threads-preset row">
                <span><code>{p.name}</code> <span className="dim">{presetLinksWords(p)}</span></span>
                <input aria-label={`Contact for the preset ${p.name}`} placeholder="Use with a contact…" list={`thread-contacts-${slug}`}
                  value={presetContact[p.id] ?? ''} onChange={(e) => setPresetContact((m) => ({ ...m, [p.id]: e.target.value }))} />
                {p.binder_missing && (
                  <select aria-label={`Binder for the preset ${p.name}`} value={presetBinder[p.id] ?? ''}
                    onChange={(e) => setPresetBinder((m) => ({ ...m, [p.id]: e.target.value }))}>
                    <option value="">choose a binder…</option>
                    <option value="@extern">no binder (the org mailbox)</option>
                    {binders.map((c) => <option key={c.id} value={(c.project ? 'p:' : 'a:') + c.id}>{c.project ? `project ${c.id}` : c.id}</option>)}
                  </select>
                )}
                <button type="button" disabled={!to || support !== 'ok' || !binderArg}
                  title={hubWhy ?? (!binderArg ? 'Its binder was left out of the template: choose one first' : undefined)}
                  onClick={() => sendThread(slug, toast, { action: 'apply_preset', peer: to, thread: p.name, preset: p.ref ?? `${p.name}#${p.id}`, ...(binderArg ?? {}) },
                    `Thread ${p.name} opened with ${to}`, again)}>Use</button>
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
