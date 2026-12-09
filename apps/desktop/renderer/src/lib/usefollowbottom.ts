// The React side of followbottom.ts. THIS FILE IS THE SAME, BYTE FOR BYTE, IN HUBCHAT AND ORGTREE (see the note at
// the top of followbottom.ts); each repository's test pins its SHA-256.
//
//   const feed = useFollowBottom({ identity, rows: "[id^='m-']" });
//   <div ref={feed.scroller}><div ref={feed.content}>rows</div></div>
//   useLayoutEffect(() => { first ? feed.open({ mark }) : feed.changed({ arrived }); }, [rows]);
//   <button hidden={!feed.showJump} onClick={() => feed.follow()}>
//
// The feed owns the scroller's scrollTop: nothing else writes it. A jump goes through reveal(), the first placement
// through open(), "to the newest" through follow().
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { attachFollow, type DomFollow, type FollowSnapshot, type FollowState } from "./followbottom";

export interface FeedOptions {
  /** What the feed shows (a chat, an agent, a place). A new identity is a new feed, following from its start. */
  identity: string;
  /** Selector of the rows that can hold the reader's place, and each one's stable id (default: its DOM id). */
  rows?: string;
  rowId?: (el: HTMLElement) => string;
  /** Holds in force now (an open context menu): while any is, nothing is pinned. */
  holds?: readonly string[];
  /** After the feed has dealt with a scroll event. */
  onScroll?: () => void;
}
export interface Feed {
  /** Refs for the scrolling element and for the one wrapper around its rows. */
  scroller: (el: HTMLElement | null) => void;
  content: (el: HTMLElement | null) => void;
  following: boolean;
  /** Whether the jump control shows, and how many new items are below a reading reader. */
  showJump: boolean;
  newBelow: number;
  /** After a commit that changed the rows. `arrived`: the new items at the tail. */
  changed(o?: { arrived?: readonly string[] | number }): void;
  /** To the newest and follow: the jump control, a send. With `at` (from rev()) only if the reader did nothing since. */
  follow(at?: number): void;
  /** Changes whenever the reader scrolls or acts: "did they do anything since?" is `rev() !== then`. */
  rev(): number;
  release(): void;
  /** A jump the reader asked for; false when the row is not there. `start`: its top `offset` px under the top edge. */
  reveal(id: string, o?: { block?: "center" | "nearest" | "start"; offset?: number; smooth?: boolean }): boolean;
  /** The reader's own keyboard step to a row: into view only as far as needed, as their scrolling. */
  step(id: string): boolean;
  /** The first placement of the feed. */
  open(o?: { mark?: string; offset?: number; center?: boolean }): void;
  snapshot(): FollowSnapshot | null;
  restore(s: FollowSnapshot): void;
  canTrim(): boolean;
  state(): FollowState | null;
}

interface Live { el: HTMLElement; content: HTMLElement | null; identity: string; feed: DomFollow; holds: Map<string, () => void> }

export function useFollowBottom(o: FeedOptions): Feed {
  const els = useRef<{ scroller: HTMLElement | null; content: HTMLElement | null }>({ scroller: null, content: null });
  const live = useRef<Live | null>(null);
  const opts = useRef(o);
  opts.current = o;
  const [ui, setUi] = useState({ following: true, showJump: false, newBelow: 0 });
  // Bind before the surface's own layout effects run (this hook is called above them), and again whenever the
  // elements or the identity are others than the bound ones.
  useLayoutEffect(() => {
    const el = els.current.scroller, content = els.current.content, now = opts.current;
    let a = live.current;
    if (a && (a.el !== el || a.content !== content || a.identity !== now.identity)) { a.feed.detach(); a = live.current = null; }
    if (!a && el) {
      const feed = attachFollow(el, {
        content, rows: now.rows, rowId: now.rowId,
        onScroll: () => opts.current.onScroll?.(),
        onChange: (s) => setUi((u) => (u.following === (s.mode === "following") && u.showJump === s.showJump && u.newBelow === s.newBelow ? u : { following: s.mode === "following", showJump: s.showJump, newBelow: s.newBelow })),
      });
      a = live.current = { el, content, identity: now.identity, feed, holds: new Map() };
      setUi((u) => (u.following && !u.showJump && !u.newBelow ? u : { following: true, showJump: false, newBelow: 0 }));
    }
    if (!a) return;
    const want = now.holds ?? [];
    for (const [name, free] of a.holds) if (want.indexOf(name) < 0) { a.holds.delete(name); free(); }
    for (const name of want) if (!a.holds.has(name)) a.holds.set(name, a.feed.hold(name));
  });
  useLayoutEffect(() => () => { if (live.current) live.current.feed.detach(); live.current = null; }, []);
  const api = useMemo(() => {
    const f = () => (live.current ? live.current.feed : null);
    return {
      scroller: (el: HTMLElement | null) => { els.current.scroller = el; },
      content: (el: HTMLElement | null) => { els.current.content = el; },
      changed: (c?: { arrived?: readonly string[] | number }) => { f()?.changed(c); },
      follow: (at?: number) => { f()?.follow(at); },
      rev: () => f()?.rev() ?? 0,
      release: () => { f()?.release(); },
      reveal: (id: string, r?: { block?: "center" | "nearest" | "start"; offset?: number; smooth?: boolean }) => { const x = f(); return x ? x.reveal(id, { ...r, smooth: !!r?.smooth && !x.reduceMotion() }) : false; },
      step: (id: string) => f()?.step(id) ?? false,
      open: (p?: { mark?: string; offset?: number; center?: boolean }) => { f()?.open(p); },
      snapshot: () => f()?.snapshot() ?? null,
      restore: (s: FollowSnapshot) => { f()?.restore(s); },
      canTrim: () => f()?.canTrim() ?? false,
      state: () => f()?.state() ?? null,
    };
  }, []);
  return useMemo(() => ({ ...api, ...ui }), [api, ui]);
}
