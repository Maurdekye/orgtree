// canvas/refnames.ts — the current name a mention shows (and its state flare,
// itemrefs.ts and docrefs.ts), for every kind whose
// chip names its target rather than printing its ID: apps and panels (USER
// 2026-10-27 m449dc0a35cbe), docket items (m7bb9eb904138 "ticket ajd
// presentation links should renerr ss their full nsme, notmtheir slug"), and any
// kind that registers a reader later (presentations). One cache, one batching
// rule and one re-read rule, so the kinds cannot drift apart.
//
// A kind's module registers a reader: a bounded read of the exact IDs on screen
// for one org. Answers are kept per org (oldest dropped first) and read again
// when that kind's change signal arrives, with the old answer on screen until
// the new one lands, so a rename never flickers a chip back to its token.
//
// ⚠ ONLY AN ANSWERED READ MAKES A TARGET `absent`. An ID the reader leaves out
// of its answer is gone; an ID whose read failed is still `pending`, keeps
// whatever answer it had, and is not asked again for RETRY_MS.

import { useMemo, useSyncExternalStore } from 'react'
import { noteStallTrigger } from '../stallactions'
import type { RefOutcome } from './reflinks'
import type { RefKind, TypedRef } from './workrefs'

/** A state a link shows beside its name: the class that colours its flare,
 *  and the words its tooltip says (a ticket's status, a presentation unread
 *  or modified since read). */
export interface RefFlare { cls: string; tip: string }

/** What a chip shows for a target that exists: its name, the hover text when
 *  the kind's links share one (an Apps row's), and its state flare. */
export interface RefName { label: string; title?: string; flare?: RefFlare }

/** One mention, decided by name. */
export interface RefNameAnswer { outcome: RefOutcome; label?: string; title?: string; flare?: RefFlare }

export interface RefNameReader {
  /** the kinds this reader answers for, read together */
  kinds: readonly RefKind[]
  /** IDs per read: the engine's own bound */
  batch: number
  /** the rows of the requested IDs that exist in `org`, keyed `kind:id`.
   *  Throws when the read failed: that is not an answer. */
  read(org: string, ids: { kind: RefKind; id: string }[]): Promise<Map<string, unknown>>
  /** what the chip shows for one row of `org` */
  name(kind: RefKind, row: unknown, org: string): RefName
  /** surfaces draw more of the row than `name` says (`refNames.row`), so any change of the row is announced */
  rowShown?: boolean
}

type Known = { row: unknown } | { absent: true }

/** targets kept per org, oldest dropped first; a dropped one simply asks again */
const KEEP = 512
/** a failed read is not retried on every render */
const RETRY_MS = 10_000
/** about 25 minutes of failing: six growing waits and three more of the longest */
const RETRY_ROUNDS = 9

export const refKey = (kind: RefKind, id: string) => `${kind}:${id}`
/** What a reader is asked for: the id, and for a mail also its box and node, since a message is read from one mailbox
 *  (`box/node/id`, the node empty outside a node's box). A hub thread is its contact and its name
 *  (`<contact address>/<name>`, hubthreads.ts `threadKey`). */
export const refTarget = (ref: TypedRef): string => ref.kind === 'mail' ? `${ref.box ?? ''}/${ref.node ?? ''}/${ref.id}`
  : ref.kind === 'thread' ? `${ref.contact ?? ''}/${ref.id}` : ref.id
const same = (a: unknown, b: unknown): boolean => a === b || JSON.stringify(a) === JSON.stringify(b)
const split = (key: string) => { const at = key.indexOf(':'); return { kind: key.slice(0, at) as RefKind, id: key.slice(at + 1) } }

class RefNames {
  private readers = new Map<RefKind, RefNameReader>()
  private known = new Map<string, Map<string, Known>>()
  private queued = new Map<string, Set<string>>()
  private asking = new Map<string, Set<string>>()
  private failed = new Map<string, number>()
  private reading = new Set<string>()
  private retries = new Map<string, { tries: number; timer?: ReturnType<typeof setTimeout> }>()
  private subs = new Set<() => void>()
  private version = 0
  subscribe = (fn: () => void) => { this.subs.add(fn); return () => { this.subs.delete(fn) } }
  snapshot = () => this.version

  register(reader: RefNameReader): void {
    for (const kind of reader.kinds) this.readers.set(kind, reader)
  }

  /** the kept answer, asking for it when there is none. `undefined` for a
   *  kind no reader names, and for a target still being read. */
  get(org: string, kind: RefKind, id: string): Known | undefined {
    if (!this.readers.has(kind)) return undefined
    const key = refKey(kind, id)
    const hit = this.known.get(org)?.get(key)
    if (hit === undefined && Date.now() - (this.failed.get(org + '\0' + key) ?? 0) > RETRY_MS) this.ask(org, [key])
    return hit
  }

  names(kind: RefKind): boolean { return this.readers.has(kind) }

  row(org: string, kind: RefKind, id: string): unknown {
    const known = this.get(org, kind, id)
    return known && 'row' in known ? known.row : undefined
  }

  describe(org: string, ref: TypedRef): RefNameAnswer | undefined {
    const reader = this.readers.get(ref.kind)
    if (!reader) return undefined
    const known = this.get(org, ref.kind, refTarget(ref))
    if (!known) return { outcome: 'pending' }
    if ('absent' in known) return { outcome: 'absent' }
    return { outcome: 'ready', ...reader.name(ref.kind, known.row, org) }
  }

  /** what a reader's name() reads besides its rows changed here (a
   *  presentation opened in this window): the chips on screen are decided
   *  again from the answers they have, with no read */
  touch(): void {
    this.version++
    noteStallTrigger('link-names')
    for (const fn of this.subs) fn()
  }

  /** a kept row changed by something this window did (a mail read here): it is replaced, with no read, and the chips on screen are
   *  decided again from it. A target with no kept row has nothing to change. */
  amend(org: string, kind: RefKind, id: string, change: (row: unknown) => unknown): void {
    const key = refKey(kind, id)
    const known = this.known.get(org)?.get(key)
    if (!known || !('row' in known)) return
    this.keep(org, key, { row: change(known.row) })
    this.touch()
  }

  /** a kind changed in `org`: read its kept targets again. `only` narrows that to the kept rows it accepts (a mail read
   *  elsewhere concerns only the links whose row still says unread). */
  invalidate(org: string, kinds: readonly RefKind[], only?: (id: string, row: unknown) => boolean): void {
    const kept = this.known.get(org)
    if (!kept?.size) return
    const keys = [...kept].filter(([key, known]) => {
      const { kind, id } = split(key)
      return kinds.includes(kind) && (!only || ('row' in known && only(id, known.row)))
    }).map(([key]) => key)
    if (keys.length) this.ask(org, keys, true)
  }

  private ask(org: string, keys: string[], again = false): void {
    const queue = this.queued.get(org) ?? new Set<string>()
    const asking = this.asking.get(org)
    for (const key of keys) if (again || !asking?.has(key)) queue.add(key)
    if (!queue.size) return
    this.queued.set(org, queue)
    queueMicrotask(() => this.flush(org))
  }

  private flush(org: string): void {
    if (this.reading.has(org)) return          // the read in flight flushes again when it ends
    const keys = [...(this.queued.get(org) ?? [])]
    this.queued.delete(org)
    if (!keys.length) return
    this.reading.add(org)
    const asking = this.asking.get(org) ?? new Set<string>()
    this.asking.set(org, asking)
    for (const key of keys) asking.add(key)
    // one read per reader and batch: an app and a panel share a read, an item does not
    const groups = new Map<RefNameReader, string[]>()
    for (const key of keys) {
      const reader = this.readers.get(split(key).kind)
      if (reader) groups.set(reader, [...(groups.get(reader) ?? []), key])
    }
    void (async () => {
      for (const [reader, all] of groups) {
        for (let i = 0; i < all.length; i += reader.batch) {
          const part = all.slice(i, i + reader.batch)
          try {
            const found = await reader.read(org, part.map(split))
            // ⚠ ANNOUNCED ONLY WHEN SOMETHING SHOWN CHANGED. Every ticket change in the org reads the kept ticket names
            // again, and the version moves the link world of every open desk: each message of each transcript is drawn
            // again. In a busy org that was a stall of 0.5 to 2.9 s about once a second, for names that were the same.
            let moved = false
            for (const key of part) {
              const next: Known = found.has(key) ? { row: found.get(key) } : { absent: true }
              moved = this.shows(org, reader, key, next) || moved
              this.keep(org, key, next)
              this.failed.delete(org + '\0' + key)
            }
            if (!this.retries.get(org)?.timer) this.retries.delete(org)
            if (moved) this.touch()
          } catch {
            for (const key of part) this.failed.set(org + '\0' + key, Date.now())
            this.retryLater(org)
          } finally {
            for (const key of part) asking.delete(key)
          }
        }
      }
      this.reading.delete(org)
      if (this.queued.get(org)?.size) this.flush(org)
    })()
  }

  /** ⚠ A FAILED READ IS ASKED AGAIN BY A TIMER, not by the next redraw: an open transcript may not be drawn again for a
   *  long time, and its link would keep showing its bare reference. One timer per org for all its failed names, twice as
   *  long after each round that failed (at most 32 times RETRY_MS), and no redraw unless an answer arrives. It stops after
   *  RETRY_ROUNDS; the next redraw of the link then asks again. */
  private retryLater(org: string): void {
    const state = this.retries.get(org) ?? { tries: 0 }
    this.retries.set(org, state)
    if (state.timer) return
    if (state.tries >= RETRY_ROUNDS) { this.retries.delete(org); return }
    const timer = setTimeout(() => {
      state.timer = undefined
      const at = org + '\0'
      const keys = [...this.failed.keys()].filter(key => key.startsWith(at)).map(key => key.slice(at.length))
      if (keys.length) this.ask(org, keys)
      else this.retries.delete(org)
    }, RETRY_MS * 2 ** Math.min(state.tries++, 5))
    ;(timer as { unref?: () => void }).unref?.()
    state.timer = timer
  }

  /** does `next` show anything the kept answer did not? */
  private shows(org: string, reader: RefNameReader, key: string, next: Known): boolean {
    const prior = this.known.get(org)?.get(key)
    if (!prior || 'absent' in prior !== 'absent' in next) return true
    if ('absent' in prior || 'absent' in next || same(prior.row, next.row)) return false
    if (reader.rowShown) return true
    const { kind } = split(key)
    return !same(reader.name(kind, prior.row, org), reader.name(kind, next.row, org))
  }

  private keep(org: string, key: string, value: Known): void {
    const kept = this.known.get(org) ?? new Map<string, Known>()
    this.known.set(org, kept)
    kept.delete(key)                              // re-inserted as the newest
    kept.set(key, value)
    while (kept.size > KEEP) kept.delete(kept.keys().next().value!)
  }
}

export const refNames = new RefNames()

/** A surface's name resolver for `org`. It changes identity whenever an answer
 *  arrives, so a world built from it does too and the chips on screen are
 *  decided again. `undefined` for a kind no reader names. */
export function useRefNames(org: string): (ref: TypedRef) => RefNameAnswer | undefined {
  const version = useSyncExternalStore(refNames.subscribe, refNames.snapshot)
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => (ref: TypedRef) => refNames.describe(org, ref), [org, version])
}
