// canvas/hubthreadsui.tsx — hub threads (Orgtree 4.9.0) as the window draws them: THE link to a thread, THE menu
// of every such link, the chips under the org mailbox tile, a desk header's chips and the org mailbox window's
// Threads tab. Every decision is a pure function in hubthreads.ts; this file draws them and sends the actions.
//
// ⚠ ONE LINK, ONE BEHAVIOUR. Whatever shows a thread carries `objectNavProps('thread', threadKey, org)`, the hover
// `threadTitle` and the default click `openOrgInboxThread`; its right-click menu is `hubThreadMenuEntries`, raised
// by objectnavhost.tsx for the kind `thread`. A new surface uses `ThreadLink`, it does not build its own.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import type { ReactNode } from 'react'
import { getNetRecent, getOrgThreads, getThreadPicture, orgThreadAction, previewOrgPicture, setThreadPicture } from '../api'
import type { OrgPicture, OrgPictureCrop, OrgThreadAction } from '../api'
import type { HubThread, NetHub, ToastFn } from '../types'
import { HubContactChip, ORG_INBOX_CLOSED_TOOLTIP, nodeActivity, openOrgInboxThread, orgInboxThreadRoute, triggerHubAddress } from './agentmentions'
import { PickField } from './pickfield'
import type { PickOption } from './pick'
import { copyToClipboard } from './contextmenu'
import { AgentName } from './identity'
import { CloseIcon, EditIcon, HearingIcon } from '../icons'
import { EventCard, eventSurface } from '../events/card'
import type { MenuEntry } from './contextmenu'
import { objectNavProps } from './objectnav'
import { RefMark } from './refmarks'
import { refToken, useSeenTick } from './reflinks'
import { DOG_H, DOG_W, useEsc } from './shared'
import { ModalOverPins } from './modalpin'
import './orglogo.css'
import { SquareCrop } from './SquareCrop'
import { ORG_INBOX_NOT_HERE } from './threadrefs'
import { closeFeedThreadWords, hubFeedsOf, hubFeedsVersion, sendFeedThread, subscribeHubFeeds } from './feedrefs'
import { FeedLink } from './feeddesk'
import { parseRef } from './workrefs'
import {
  feedThreadRows, NO_THREADS_HUB, THREAD_FOLD, THREAD_FOLD_W, heldHubThreads, hubThreadHubsOf, hubThreadOf, hubThreadsOf, hubThreadsSupport,
  hubThreadsVersion, mergeThreads, parseThreadKey, presetLinksWords, subscribeHubThreads, threadAddress, threadChipClass,
  newThreadOff, noThreadsHubWhy, threadBinders, threadChipId, threadChips, threadContacts, threadKey, threadNeedsSeenTick, threadNodeChoices, threadNodeWords, threadPeer, threadPictureWhyNot, threadRef,
  presetBinderArg, threadRequestRow, threadRequestWords, threadRowActions, threadRows, threadNameNote, threadSlug, threadTitle, threadsSig, validThreadName,
} from './hubthreads'
import type { ThreadInbox, ThreadNode, ThreadRow } from './hubthreads'
import {
  ThreadPictureMark, closeThreadPictureEditor, hasThreadPictureHost, openThreadPictureEditor,
  registerThreadPictureHost, seedThreadPicture, useThreadPictureEditor,
} from './threadpictures'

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
    // every binder (several while the org allows several holders): one "Go to" and one "Unbind" each
    const binders = threadBinders(thread)
    entries.push('sep')
    if (focusAgent) for (const b of binders) entries.push({ label: `Go to ${threadNodeWords(b)}`, onSelect: () => focusAgent(b.name) })
    // THREADS-TODO(orgtree-desktop): "Bind…" / "Move to another binder…" and "Add a weak link…" need a node picker
    // dialog here; until then they are offered on the thread's row of the Threads tab only.
    for (const b of binders) {
      entries.push({ label: `Unbind ${threadNodeWords(b)}`,
        onSelect: () => sendThread(org, toast, { action: 'revoke', peer, thread: name, ...linkArg(b), role: 'primary' },
          `${threadNodeWords(b)} no longer holds the thread ${name}`) })
    }
    if (thread.open) {
      entries.push({ label: 'Close thread', disabled: !!disabled.close, title: disabled.close,
        onSelect: () => sendThread(org, toast, { action: 'close', peer, thread: name }, `Thread ${name} closed`) })
    } else {
      entries.push({ label: 'Reopen thread', disabled: !!disabled.reopen, title: disabled.reopen,
        onSelect: () => sendThread(org, toast, { action: 'reopen', peer, thread: name }, `Thread ${name} reopened`) })
    }
    const picWhy = threadPictureWhyNot(thread, hubThreadHubsOf(org))
    entries.push('sep', {
      label: thread.picture?.sha256 ? 'Change thread picture…' : 'Set thread picture…',
      disabled: !!picWhy,
      title: picWhy ?? undefined,
      onSelect: () => openThreadPictureEditor({ org, peer, name }),
    })
    if (thread.picture?.sha256) {
      entries.push({
        label: 'Remove thread picture',
        disabled: !!picWhy,
        title: picWhy ?? undefined,
        onSelect: () => {
          void setThreadPicture(org, peer, name, null).then((r) => {
            seedThreadPicture(org, peer, name, null)
            toast([`Thread picture removed for ${name}`])
            for (const w of r.warnings ?? []) toast([w])
          }).catch((e: Error) => toast([`error: ${e.message}`]))
        },
      })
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
export function ThreadLink({ org, peer, name, className, hideMark, children }: {
  org: string; peer: string; name: string; className?: string; hideMark?: boolean; children?: ReactNode }) {
  useHubThreads(org)
  const thread = hubThreadOf(org, peer, name)
  const nowMs = useSeenTick(threadNeedsSeenTick(thread))
  return (
    <button type="button" className={'ref-chip ref-thread ref-ready' + (className ? ' ' + className : '')}
      title={threadTitle(thread, peer, name, nowMs)}
      {...objectNavProps('thread', threadKey(peer, name), org)}
      onClick={(e) => { e.stopPropagation(); openOrgInboxThread(threadAddress(peer), name) }}>
      {!hideMark && <ThreadPictureMark org={org} peer={peer} name={name} />}{children ?? name}
    </button>
  )
}

/** Modal dialog to set, crop, or remove a hub thread's picture (reuses SquareCrop + org picture preview limits). */
export function ThreadPictureDialog({ org, peer, name, toast, onClose, onSaved }: {
  org: string; peer: string; name: string; toast: ToastFn; onClose: () => void; onSaved?: () => void
}) {
  const [loaded, setLoaded] = useState<{ ready: boolean; picture: OrgPicture | null }>({ ready: false, picture: null })
  const [selected, setSelected] = useState<{ data: string; src: string; width: number; height: number } | null>(null)
  const [crop, setCrop] = useState<OrgPictureCrop>({ x: 0.5, y: 0.5, size: 1 })
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const input = useRef<HTMLInputElement>(null)
  const intent = useRef(0)

  useEffect(() => {
    const request = ++intent.current
    setLoaded({ ready: false, picture: null }); setSelected(null); setBusy(false); setError('')
    getThreadPicture(org, threadPeer(peer) || peer, name).then(
      (r) => { if (request === intent.current) setLoaded({ ready: true, picture: r?.picture ?? null }) },
      (e: unknown) => { if (request === intent.current) { setLoaded({ ready: true, picture: null }); setError(String(e instanceof Error ? e.message : e)) } },
    )
    return () => { intent.current++ }
  }, [org, peer, name])

  useEsc(onClose, !busy)

  const choose = async (file: File | undefined) => {
    const request = ++intent.current
    setSelected(null); setError('')
    if (!file) return
    if (file.size > 5 * 1024 * 1024) { setError('Choose an image up to 5 MiB.'); return }
    setBusy(true)
    try {
      const bytes = new Uint8Array(await file.arrayBuffer())
      let binary = ''
      for (let at = 0; at < bytes.length; at += 8192) binary += String.fromCharCode(...bytes.subarray(at, at + 8192))
      const data = btoa(binary)
      const p = await previewOrgPicture(org, data)
      if (request !== intent.current) return
      setSelected({ data, src: 'data:image/png;base64,' + p.data, width: p.width, height: p.height })
      setCrop({ x: 0.5, y: 0.5, size: 1 })
    } catch (e: unknown) {
      if (request === intent.current) setError(String(e instanceof Error ? e.message : e))
    } finally {
      if (request === intent.current) setBusy(false)
    }
  }

  const save = async (remove: boolean) => {
    const request = ++intent.current
    setBusy(true); setError('')
    try {
      const r = await setThreadPicture(org, threadPeer(peer) || peer, name, remove ? null : selected!.data, remove ? undefined : crop)
      if (request !== intent.current) return
      setLoaded({ ready: true, picture: r.picture })
      setSelected(null)
      seedThreadPicture(org, peer, name, r.picture)
      toast([remove ? `Thread picture removed for ${name}` : `Thread picture updated for ${name}`])
      for (const w of r.warnings ?? []) toast([w])
      onSaved?.()
    } catch (e: unknown) {
      if (request === intent.current) setError(String(e instanceof Error ? e.message : e))
    } finally {
      if (request === intent.current) setBusy(false)
    }
  }

  const side = selected ? Math.min(selected.width, selected.height) * crop.size : 1
  const current = loaded.picture
  return (
    <ModalOverPins>
      <div className="overlay thread-pic-bg" onClick={() => { if (!busy) onClose() }} onPointerDown={(e) => e.stopPropagation()}>
        <div className="settings content-height thread-pic-modal" role="dialog" aria-modal="true"
          aria-label={`Thread picture for ${name}`} onClick={(e) => e.stopPropagation()}>
          <div className="thread-pic-head">
            <h3>Thread picture · {name}</h3>
            <button type="button" className="thread-pic-close" aria-label="Close" disabled={busy} onClick={onClose}><CloseIcon fontSize="inherit" /></button>
          </div>
          <div className="thread-pic-body">
            <div className="dim thread-pic-hint">
              Shared with {threadPeer(peer) || peer} over the mail hub. Static PNG, JPEG or WebP, up to 5 MiB and 16 megapixels.
            </div>
            <span className="org-logo-controls thread-pic-controls">
              <button type="button" className="org-logo-button thread-pic-avatar-btn" aria-label="Choose thread picture" title="Choose thread picture"
                disabled={busy || !loaded.ready} onClick={() => input.current?.click()}>
                <span className="thread-pic-avatar">
                  {current?.data
                    ? <img alt={`Picture for thread ${name}`} src={'data:image/png;base64,' + current.data} />
                    : <RefMark kind="thread" />}
                </span>
                <span className="org-logo-pencil" aria-hidden="true"><EditIcon fontSize="inherit" /></span>
              </button>
              {current?.sha256 && (
                <button type="button" className="org-logo-remove" aria-label="Remove thread picture" title="Remove thread picture"
                  disabled={busy} onClick={() => void save(true)}><CloseIcon fontSize="inherit" /></button>
              )}
            </span>
            <input ref={input} aria-label="Choose thread picture file" type="file" hidden accept="image/png,image/jpeg,image/webp"
              disabled={busy || !loaded.ready} onChange={(e) => { void choose(e.currentTarget.files?.[0]); e.currentTarget.value = '' }} />
            {selected && (
              <div className="thread-pic-crop">
                <SquareCrop key={selected.src} src={selected.src} width={selected.width} height={selected.height} value={crop} onChange={setCrop} disabled={busy} />
                <div aria-label="Square thread picture crop preview" className="thread-pic-preview">
                  <img alt="Selected thread picture crop" src={selected.src} style={{
                    position: 'absolute', maxWidth: 'none',
                    width: selected.width / side * 192, height: selected.height / side * 192,
                    left: -(selected.width - side) * crop.x / side * 192, top: -(selected.height - side) * crop.y / side * 192,
                  }} />
                </div>
                <div className="thread-pic-actions">
                  <button type="button" className="primary" disabled={busy} onClick={() => void save(false)}>Save picture</button>
                  <button type="button" disabled={busy} onClick={() => { intent.current++; setSelected(null) }}>Cancel crop</button>
                </div>
              </div>
            )}
            {busy && <div role="status" className="dim">Processing thread picture…</div>}
            {error && <div role="alert" className="thread-pic-err">{error}</div>}
            {!selected && (
              <div className="thread-pic-actions">
                <button type="button" disabled={busy || !loaded.ready} onClick={() => input.current?.click()}>
                  {current?.sha256 ? 'Change picture…' : 'Choose picture…'}
                </button>
                <button type="button" disabled={busy} onClick={onClose}>Done</button>
              </div>
            )}
          </div>
        </div>
      </div>
    </ModalOverPins>
  )
}

/** Shared host mounted by `ObjectNavHost` (with fallback inside standalone `OrgThreadsTab`). */
export function ThreadPictureDialogHost({ org, toast, primary = false }: { org: string; toast: ToastFn; primary?: boolean }) {
  const target = useThreadPictureEditor()
  useEffect(() => (primary ? registerThreadPictureHost() : undefined), [primary])
  if (!target || target.org !== org) return null
  return (
    <ThreadPictureDialog org={target.org} peer={target.peer} name={target.name} toast={toast}
      onClose={closeThreadPictureEditor} onSaved={target.onSaved} />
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
  const nowMs = useSeenTick(!folded && threads.some(threadNeedsSeenTick))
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
          title={threadTitle(t, t.peer, t.name, nowMs)}
          {...objectNavProps('thread', threadKey(t.peer, t.name), org)}
          onPointerDown={(e) => e.stopPropagation()}
          onPointerEnter={() => onHot?.(t)} onPointerLeave={() => onHot?.(null)}
          onFocus={() => onHot?.(t)} onBlur={() => onHot?.(null)}
          onClick={(e) => { e.stopPropagation(); openOrgInboxThread(threadAddress(t.peer), t.name) }}>
          <span className="wd-glyph"><ThreadPictureMark org={org} peer={t.peer} name={t.name} picture={t.picture} /></span>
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
              { action: 'revoke', peer: t.peer, thread: t.name, ...linkArg(role === 'weak' ? { name: id } : threadBinders(t).find((b) => b.name === id) ?? { name: id }), role },
              role === 'weak' ? `${id} no longer has a weak link to ${t.name}` : `${id} no longer holds the thread ${t.name}`)}>✕</button>
        </span>
      )
    })}
  </>)
}

type ThreadNet = { slug?: string | null; hubs?: readonly NetHub[] } | null | undefined

/** The nodes a thread can be linked to, as THE searchable picker lists them (pickfield.tsx; USER 2026-12-04: a
 *  plain dropdown of every agent is unwieldy in a large org): an agent by its tier chip, a project by its mark, the
 *  most recently active first. `nodes` is the canvas's map, which knows each node's tier and when it last worked. */
export function threadNodeOptions(choices: readonly { id: string; project: boolean }[], nodes: readonly ThreadNode[]): PickOption[] {
  const of = new Map(nodes.map((n) => [n.id, n] as const))
  return choices.map((c) => {
    const n = of.get(c.id)
    return { id: c.id, kind: c.project ? 'project' as const : 'agent' as const, tier: c.project ? 'project' : n?.tier ?? null,
      hint: c.project ? 'project' : undefined, at: n ? nodeActivity(n as Parameters<typeof nodeActivity>[0]) : 0 }
  })
}
/** The contacts a thread can be opened with, as the picker lists them: by name with the address beside it, the one
 *  the org exchanged mail with most recently first (`mailAt`: address -> ms, the engine's net/recent read). */
export function threadContactOptions(contacts: readonly { address: string; name: string | null }[], mailAt: ReadonlyMap<string, number>): PickOption[] {
  return contacts.map((c) => ({ id: c.address, kind: 'net' as const, label: c.name ?? c.address, hint: c.name ? c.address : undefined,
    at: mailAt.get(c.address.toLowerCase()) ?? 0 }))
}
/** The org's feeds as the same picker lists them, for an engine that has feed threads: by name with `#slug` beside it,
 *  the one with the newest post first. Picking one gives its full mention. */
export function threadFeedOptions(org: string): PickOption[] {
  return (hubFeedsOf(org)?.feeds ?? []).filter((f) => !f.gone).map((f) => {
    const name = (f.name ?? '').trim()
    return { id: f.ref, kind: 'feed' as const, label: name || `#${f.slug}`, hint: name ? `#${f.slug}` : undefined, at: Date.parse(f.newest_at ?? '') || 0 }
  })
}
const pickedLink = (o: PickOption): Link => ({ name: o.id, kind: o.kind === 'project' ? 'project' : 'agent' })
/** The stored form of a chosen binder (`a:<agent>`, `p:<project>`, hubthreads.ts `presetBinderArg`), and back. */
const binderKey = (o: PickOption): string => !o.id ? '' : o.id === '@extern' ? '@extern' : (o.kind === 'project' ? 'p:' : 'a:') + o.id
const binderId = (key: string): string => key === '@extern' ? key : key.slice(2)

/** A node picker: choosing a node sends the action at once. */
function NodePick({ label, choices, nodes, onPick, disabled, title }: {
  label: string; choices: { id: string; project: boolean }[]; nodes: readonly ThreadNode[]; onPick: (l: Link) => void; disabled?: boolean; title?: string }) {
  return (
    <PickField label={label} title={title} disabled={disabled || !choices.length} options={threadNodeOptions(choices, nodes)}
      onPick={(o) => { if (o.id) onPick(pickedLink(o)) }} />
  )
}

/** THE ORG MAILBOX WINDOW'S THREADS TAB: every thread of the org, open and closed (the engine's whole list, with
 *  the feed's newer rows over it; closed ones only with "Show closed threads" ticked), with its state, its binder, its weak links and both sides' status; creating,
 *  binding, moving, unbinding, weak links, closing and reopening; the pending requests; the template's presets.
 *  The window stays a viewer: nothing is written to a contact from here. */
export function OrgThreadsTab({ slug, inbox, net, nodes, toast, onFocusAgent, newBinder, newBinderSeq = 0 }: {
  slug: string; inbox: ThreadInbox | null | undefined; net?: ThreadNet; nodes: readonly ThreadNode[]
  toast: ToastFn; onFocusAgent?: (id: string) => void
  /** the agent to offer as the new thread's binder (the tile's "Open a thread…"); `newBinderSeq` is the request */
  newBinder?: string | null; newBinderSeq?: number }) {
  const support = hubThreadsSupport(inbox, net?.hubs ?? null)
  // several holders allowed: a thread may have several binders, and a grant adds one (USER 2026-12-05 m626fc33b89af)
  const multi = inbox?.multi_holder_enabled === true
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
  // When the org last exchanged mail with each contact, read as the tab opens (what the @ list reads for its own
  // order): the contact picker lists the most recent first (review 2026-12-04, @threads-astra: it listed the
  // first ten by address).
  const [mailAt, setMailAt] = useState<ReadonlyMap<string, number>>(new Map())
  useEffect(() => {
    let dead = false
    getNetRecent(slug)
      .then((r) => { if (!dead) setMailAt(new Map(Object.entries(r?.recent ?? {}).map(([a, at]) => [a.toLowerCase(), Date.parse(at) || 0] as const))) })
      .catch(() => { /* keep what is known: the order is then by address */ })
    return () => { dead = true }
  }, [slug])
  const [contact, setContact] = useState('')
  const [title, setTitle] = useState('')
  const [binder, setBinder] = useState('')
  const [presetContact, setPresetContact] = useState<Record<string, string>>({})
  const [presetBinder, setPresetBinder] = useState<Record<string, string>>({})
  // Closed threads are hidden until this is ticked (USER 2026-12-17 m39e6795c9075: "hide closed threads by default, and
  // add a checkbox for "show closed threads", disabled by default"). Unticked at each opening: no sibling filter in this
  // window is remembered.
  const [showClosed, setShowClosed] = useState(false)
  // "Open a thread…" on the tile: the create form opens with that agent as the binder
  useEffect(() => { if (newBinder) setBinder('a:' + newBinder) }, [newBinder, newBinderSeq])
  // FEED THREADS (docs/rust-engine/feed-threads.md): in the same form and the same list as contact threads. A feed in
  // the contact field needs no name, and an agent (never a project) handles it.
  useSyncExternalStore(subscribeHubFeeds, hubFeedsVersion, hubFeedsVersion)
  const feedRows = feedThreadRows(inbox?.feed_threads)
  const toFeed = inbox?.feed_threads && parseRef(contact.trim())?.kind === 'feed' ? contact.trim() : null
  const merged = mergeThreads(all, inbox?.threads)
  const nowMs = useSeenTick(support !== 'none' && merged.some(threadNeedsSeenTick))
  if (support === 'none') return null
  const allRows = threadRows(merged, nowMs)
  const closedCount = allRows.filter((r) => !r.thread.open).length
  const rows = showClosed ? allRows : allRows.filter((r) => r.thread.open)
  const contacts = threadContactOptions(threadContacts(net), mailAt)
  const targets = inbox?.feed_threads ? [...contacts, ...threadFeedOptions(slug)] : contacts
  const peer = threadPeer(contact), slugName = threadSlug(title)
  // per contact: off when every hub that reaches the one typed says it has no threads (hubthreads.ts `newThreadOff`)
  const contactWhy = support === 'ok' && !toFeed ? newThreadOff(contact, net?.hubs ?? null) : null
  const feedAgent = toFeed && binder.startsWith('a:') ? binder.slice(2) : null
  const canCreate = support === 'ok' && (toFeed ? !!feedAgent : !contactWhy && !!peer && validThreadName(slugName))
  const binders = threadNodeOptions(threadNodeChoices(nodes, 'binder'), nodes)
  const feedAgents = threadNodeChoices(nodes, 'weak')
  // no hub of the org has threads: said with the hubs named, on Create and on a preset's Use alike
  const hubWhy = support === 'hub' ? noThreadsHubWhy(net?.hubs ?? null) : undefined
  const requests = inbox?.thread_requests ?? [], presets = inbox?.thread_presets ?? []
  // one contact thread's row; `i` is its place among the open ones, or among the closed ones, which come last
  const contactRow = ({ key, thread: t, pending }: ThreadRow, i: number) => {
    const { actions, disabled } = threadRowActions(t, support, multi)
    const picWhy = threadPictureWhyNot(t, net?.hubs ?? null)
    const binders = threadBinders(t)
    const base = { peer: t.peer, thread: t.name }
    return (
      <div key={key} role="listitem" className={'org-threads-row' + (t.open ? '' : ' closed') + (!t.open && i === 0 ? ' first-closed' : '')}>
        <span className="org-threads-id">
          <button type="button" className="org-threads-pic-btn"
            disabled={!!picWhy}
            title={picWhy ?? (t.picture?.sha256 ? `Change picture for ${t.name}` : `Set picture for ${t.name}`)}
            aria-label={t.picture?.sha256 ? `Change picture for ${t.name}` : `Set picture for ${t.name}`}
            onClick={() => openThreadPictureEditor({ org: slug, peer: t.peer, name: t.name, onSaved: again })}>
            <ThreadPictureMark org={slug} peer={t.peer} name={t.name} picture={t.picture} />
            <span className="org-threads-pic-edit" aria-hidden="true"><EditIcon fontSize="inherit" /></span>
          </button>
          <ThreadLink org={slug} peer={t.peer} name={t.name} hideMark />
          <HubContactChip address={threadPeer(t.peer)} thread={t.name} />
          {/* its lifecycle only: open says nothing, and no side's activity is listed here (USER
              2026-12-04, on Hubchat's list: "just remove the whole "active / active now" labels from
              threads generally"); the link's hover still tells both sides' status */}
          {!t.open ? <span className="org-threads-state">closed</span> : pending ? <span className="org-threads-state">pending</span> : null}
        </span>
        <span className="org-threads-links">
          {binders.length ? binders.map((b) => (
            <span key={b.kind + ':' + b.name} className="badge aud-badge free">
              {/* THE CHIP OF THE MAILBOX'S OWN HOLDERS (HolderChips in mail.tsx, the Mailbox tab beside this
                  one): the audience badge with the hearing mark, the tier chip, the name as the badge's own
                  text and the icon ✕. USER 2026-12-04 md23462e065a1: "these chips on the org mailbox threads
                  tab look wrong": a link chip inside a plain badge took the settings button's bold 14 px. */}
              <HearingIcon fontSize="inherit" />
              {/* a project is named by its mark alone, as among the mailbox's holders (no "project " before it);
                  and no `thread-held` here: its 3 px gap is the desk's thread chip's, not this badge's 5 px */}
              <AgentName id={b.name} onFocus={onFocusAgent}
                tier={b.kind === 'project' ? 'project' : tierOf.get(b.name)} />
              <button type="button" className="chip-x" title={`Unbind ${threadNodeWords(b)}`} aria-label={`Unbind ${threadNodeWords(b)}`}
                onClick={() => sendThread(slug, toast, { action: 'revoke', ...base, ...linkArg(b), role: 'primary' },
                  `${threadNodeWords(b)} no longer holds the thread ${t.name}`, again)}><CloseIcon fontSize="inherit" /></button>
            </span>
          )) : <span className="org-threads-nobinder">no binder</span>}
          {(t.weak ?? []).map((w) => (
            <span key={w.name} className="badge aud-badge free weak-link">
              <HearingIcon fontSize="inherit" />
              <AgentName id={w.name} tier={tierOf.get(w.name)} onFocus={onFocusAgent} />
              <button type="button" className="chip-x" title={`Remove ${w.name}'s weak link`} aria-label={`Remove ${w.name}'s weak link`}
                onClick={() => sendThread(slug, toast, { action: 'revoke', ...base, agent: w.name, role: 'weak' },
                  `${w.name} no longer has a weak link to ${t.name}`, again)}><CloseIcon fontSize="inherit" /></button>
            </span>
          ))}
        </span>
        <span className="org-threads-actions">
          {(actions.includes('bind') || actions.includes('move')) && (
            <NodePick label={!t.binder ? 'Bind to…' : multi ? 'Add a binder…' : 'Move to…'} nodes={nodes} choices={threadNodeChoices(nodes, 'binder', t)}
              onPick={(l) => sendThread(slug, toast, { action: 'grant', ...base, ...linkArg(l), role: 'primary' },
                `${threadNodeWords(l)} ${multi && t.binder ? 'also holds' : 'now holds'} the thread ${t.name}`, again)} />
          )}
          {actions.includes('weak') && (
            <NodePick label="Add weak link…" nodes={nodes} choices={threadNodeChoices(nodes, 'weak', t)}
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
  }
  // one feed's row: the feed where a contact thread has its name and contact, a badge per agent that has a thread with it
  const feedRow = ({ key, feed: f, threads }: ReturnType<typeof feedThreadRows>[number]) => {
    const choices = feedAgents.filter((n) => !threads.some((t) => t.agent === n.id))
    const hub = net?.hubs?.find((h) => h.id === f.hub)
    return (
      <div key={'feed:' + key} role="listitem" className="org-threads-row" data-feed={f.slug} data-hub={f.hub}>
        <span className="org-threads-id">
          <FeedLink org={slug} feed={{ hub: f.hub, slug: f.slug, ref: f.feed }} />
          <span className="org-feeds-hub dim">on {(hub?.name ?? '').trim() || hub?.address || f.hub}</span>
          {!f.connected && <span className="org-threads-state">not connected</span>}
        </span>
        <span className="org-threads-links">
          {threads.map((t) => (
            <span key={t.agent} className="badge aud-badge free">
              <HearingIcon fontSize="inherit" />
              <AgentName id={t.agent} onFocus={onFocusAgent} tier={tierOf.get(t.agent)} />
              <button type="button" className="chip-x" title={closeFeedThreadWords(t)} aria-label={closeFeedThreadWords(t)}
                onClick={() => sendFeedThread(slug, toast, 'close', t.feed, t.agent)}><CloseIcon fontSize="inherit" /></button>
            </span>
          ))}
        </span>
        <span className="org-threads-actions">
          <NodePick label="Add an agent…" nodes={nodes} choices={choices}
            onPick={(l) => sendFeedThread(slug, toast, 'create', f.feed, l.name)} />
        </span>
      </div>
    )
  }
  return (
    <div className="org-threads">
      {hubWhy && <div className="dim org-threads-note" role="note">{hubWhy}</div>}
      {contactWhy && <div className="dim org-threads-note" role="note">{contactWhy}</div>}
      <form className="org-threads-new" aria-label="New thread" onSubmit={(e) => {
        e.preventDefault()
        if (!canCreate) return
        if (toFeed) { sendFeedThread(slug, toast, 'create', toFeed, feedAgent!, () => { setContact(''); again() }); return }
        const to: Link | null = binder ? { name: binder.slice(2), kind: binder.startsWith('p:') ? 'project' : 'agent' } : null
        sendThread(slug, toast, { action: 'create', peer, thread: slugName, ...(to ? { ...linkArg(to), role: 'primary' as const } : {}) },
          to ? `Thread ${slugName} created and bound to ${threadNodeWords(to)}` : `Thread ${slugName} created`,
          () => { setTitle(''); again() })
      }}>
        <span className="field-label">new thread</span>
        {/* any hub address may be typed; the list suggests the contacts the org's hubs know */}
        <PickField label="Contact" streamerField="external" options={targets} disabled={support !== 'ok'} title={hubWhy} onPick={() => {}}
          free={{ text: contact, onText: setContact, placeholder: inbox?.feed_threads ? 'contact (hub address) or feed' : 'contact (hub address)' }} />
        {/* no standing hint: the rule of a name shows only while what was typed holds something a name cannot
            have, drawn OVER what lies below so the form does not move (user 2026-12-04; hubthreads.ts
            `threadNameNote`, as Hubchat's draft row does it) */}
        {!toFeed && <span className="org-threads-name">
          <input aria-label="Thread name" placeholder="thread name" value={title}
            disabled={support !== 'ok'} title={hubWhy} onChange={(e) => setTitle(e.target.value)} />
          {threadNameNote(title) && <span className="org-threads-rule" role="status">{threadNameNote(title)}</span>}
        </span>}
        <PickField label="Binder of the new thread" none={toFeed ? 'choose an agent…' : 'no binder'}
          value={toFeed ? feedAgent ?? '' : binder ? binderId(binder) : ''} options={toFeed ? threadNodeOptions(feedAgents, nodes) : binders}
          disabled={support !== 'ok'} title={hubWhy} onPick={(o) => setBinder(binderKey(o))} />
        <button type="submit" disabled={!canCreate}
          title={hubWhy ?? contactWhy ?? (canCreate ? undefined : toFeed ? 'Choose the agent that handles the feed' : 'Give a contact and a name')}>{binder || toFeed ? 'Create and bind' : 'Create thread'}</button>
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
      {/* the gallery's "Show retired agents" checkbox, with its count */}
      {allRows.length > 0 && (
        <label className="checkline org-threads-showclosed">
          <input type="checkbox" checked={showClosed} onChange={(e) => setShowClosed(e.target.checked)} />
          Show closed threads
          {closedCount > 0 && <span className="dim"> · {closedCount}</span>}
        </label>
      )}
      {rows.length + feedRows.length === 0
        ? <div className="dim org-threads-empty">{allRows.length > 0 ? 'All threads are closed. Tick Show closed threads to see them.'
            : all || err ? 'No threads yet.' : 'Loading threads…'}</div>
        : (
          <div className="org-threads-rows" role="list">
            {/* what each column holds, said once (the rows carry no labels of their own) */}
            <div className="org-threads-head" aria-hidden="true"><span>thread</span><span>handled by</span><span /></div>
            {rows.filter((r) => r.thread.open).map(contactRow)}
            {feedRows.map(feedRow)}
            {rows.filter((r) => !r.thread.open).map(contactRow)}
          </div>
        )}
      {presets.length > 0 && (
        <div className="org-threads-presets">
          <div className="field-label">thread presets from the template</div>
          {presets.map((p) => {
            const to = threadPeer(presetContact[p.id] ?? '')
            // a preset whose binder was left out of the template is used only once someone is chosen for it
            const binderArg = presetBinderArg(p, presetBinder[p.id], multi)
            // a preset with several binders where one is allowed: its one binder is chosen first
            const choose = p.binder_missing || (!multi && (p.binders?.length ?? 0) > 1)
            const toWhy = support === 'ok' ? newThreadOff(presetContact[p.id] ?? '', net?.hubs ?? null) : null
            return (
              <div key={p.id} className="org-threads-preset">
                <span><code>{p.name}</code> <span className="dim">{presetLinksWords(p)}</span></span>
                <PickField label={`Contact for the preset ${p.name}`} streamerField="external" options={contacts} onPick={() => {}}
                  free={{ text: presetContact[p.id] ?? '', onText: (text) => setPresetContact((m) => ({ ...m, [p.id]: text })), placeholder: 'Use with a contact…' }} />
                {choose && (
                  <PickField label={`Binder for the preset ${p.name}`} none="choose a binder…" value={presetBinder[p.id] ? binderId(presetBinder[p.id]!) : ''}
                    options={[{ id: '@extern', label: 'no binder (the org mailbox)', kind: 'plain', pin: true }, ...binders]}
                    onPick={(o) => setPresetBinder((m) => ({ ...m, [p.id]: binderKey(o) }))} />
                )}
                <button type="button" disabled={!to || support !== 'ok' || !!toWhy || !binderArg}
                  title={hubWhy ?? toWhy ?? (!binderArg ? (p.binder_missing ? 'Its binder was left out of the template: choose one first' : 'It has several binders and this organization allows one: choose it first') : undefined)}
                  onClick={() => sendThread(slug, toast, { action: 'apply_preset', peer: to, thread: p.name, preset: p.ref ?? `${p.name}#${p.id}`, ...(binderArg ?? {}) },
                    `Thread ${p.name} opened with ${to}`, again)}>Use</button>
              </div>
            )
          })}
        </div>
      )}
      {!hasThreadPictureHost() && <ThreadPictureDialogHost org={slug} toast={toast} />}
    </div>
  )
}
