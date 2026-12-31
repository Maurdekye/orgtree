// Follow-bottom: ONE behaviour for every feed that follows its newest item (chat timelines, agent transcripts,
// file feeds), in Hubchat and in Orgtree. THIS FILE IS THE SAME, BYTE FOR BYTE, IN BOTH REPOSITORIES: Hubchat
// src/lib/followbottom.ts and Orgtree apps/desktop/renderer/src/lib/followbottom.ts. A test in each repository pins
// its SHA-256 (line endings normalised to LF) and runs the shared vectors (followbottom.vectors.json). Change it in
// both or in neither, and raise FOLLOW_SPEC when the behaviour changes.
//
// The rules (user 2026-12-08 "Approve design + all 5 decisions"; the committee's text is in the Orgtree docket,
// ticket feed-scroll-committee-one-unified-follow-bottom-b):
//  - Two modes. FOLLOWING keeps the newest content in view. READING never moves the view toward the newest: its
//    only writes keep the reader's own row where it was.
//  - A scroll up releases at once, at any size: a wheel or key toward older content the moment it is received
//    (when the view can move up), a finger or mouse the first pixel the view moves up under it, a finger also once
//    it has dragged 8 px toward older content, and any upward move nobody asked for unless it is proven to be the
//    browser clamping after content shrank, a rebound or a zoom.
//  - Follow comes back only through the reader: moving down to the end (within the blank bottom padding), a down
//    input at the very end, or an explicit action (the jump control, End, a send, opening the feed). Never from
//    position alone, from content shrinking, from a timer or from a resize. Coming back writes nothing by itself.
//  - A finger or a pressed mouse button holds every write toward the newest. A touch that never moved the view was
//    never a release. What is under the hand stays there: rows that land or grow above the view while it is held
//    (a finger, a button, an open menu) are made up for at once, in FOLLOWING too, or a click would end on other
//    content than it began on.
//  - A jump the reader asked for (reveal) holds its row, also when it is the last one, until the reader scrolls,
//    sends or presses the jump control.
//  - The end is where the view rests, not where its whole-number sizes put it: at a fractional scale or zoom an
//    engine rounds the position and the two sizes each on its own, and the view rests up to 1 px past their
//    difference. A move up from that rest is a move like any other; an overscroll and its way back are none. The
//    thread that scrolls for a finger or a wheel has an end of its own, up to 1 px short: being taken there while
//    pushing on toward newer content at the end is no move up either.
// The core below has no DOM: it sees the feed through a Port. attachFollow() at the end is the DOM side.

export const FOLLOW_SPEC = 5;
/** Rounding: scrollHeight and clientHeight are whole numbers over a fractional layout. */
export const EPS = 2;
/** A finger that has dragged this far toward older content has scrolled, whatever the view reports. */
export const DRAG = 8;
/** How long a wheel, key or lifted finger still owns the scrolling that follows it, and its extension per scroll event. */
export const INTENT_MS = 1000;
export const EXTEND_MS = 300;
/** A contact with no event at all for this long is given up (a lost touch end): into READING, never a pin. */
export const ORPHAN_MS = 10000;
/** A smooth reveal's length. */
export const GLIDE_MS = 220;
const FRAME_MS = 16;
const LOG_SIZE = 200;

export type Mode = "following" | "reading";
/** What the feed looks like now: raw scrollTop, scrollHeight, clientHeight, the exact heights of the content wrapper
 *  and of the feed's own view (fractional, where the engine's whole numbers hide a change), and the device scale. */
export interface Geometry { top: number; height: number; client: number; content?: number; view?: number; dpr?: number }
/** A row and where its top edge is, in layout pixels below the scrollport's top edge. */
export interface RowAt { id: string; off: number }
export interface RowBox { off: number; h: number }
export interface Port {
  /** null: the feed is hidden, detached or has no height. Nothing is decided then. */
  read(): Geometry | null;
  /** `why` names the write for a test's record; the DOM side ignores it. */
  write(top: number, why?: string): void;
  now(): number;
  timer(ms: number, fn: () => void): () => void;
  /** The rows from the one crossing the top edge downward (a few are enough). */
  rows(): RowAt[];
  box(id: string): RowBox | null;
  /** How close to the end counts as back at the end when moving down: the blank bottom padding, 8 to 32 px. */
  tail(): number;
}
export interface FollowState { mode: Mode; target: string | null; gap: number; overflow: boolean; newBelow: number; showJump: boolean }
export interface FollowSnapshot { following: boolean; top: number; row?: RowAt }
export interface FollowOptions { onChange?: (s: FollowState) => void }
/** One line of the scroll log: when (ms), which feed (a counter), what (`e`: "in" an input, "see" a look that found
 *  a move or a layout change, or a decision), the mode, top, max, client height, input revision, a fixed word or
 *  number, and how many like it in a row it stands for. */
export interface LogEntry { t: number; f: number; e: string; m: "F" | "R"; y: number; x: number; c: number; r: number; n?: string; k?: number }

/** The tail for a bottom padding (CSS px). */
export const tailFor = (padBottom: number) => Math.min(32, Math.max(8, Math.ceil(padBottom) + EPS));

// The scroll log: the last decisions of every feed, numbers and fixed words only (no text, no identifiers).
const LOG: LogEntry[] = [];
let feeds = 0;
export const scrollLog = (): LogEntry[] => LOG.slice();
export const clearScrollLog = () => { LOG.length = 0; };
/** What "Copy scroll log" copies: the log with the window's scale, size and engine. Numbers and fixed words only:
 *  no message text, no names, no addresses, no identifiers of rows or chats. */
export function scrollReport(win: Window = window) {
  return { spec: FOLLOW_SPEC, now: Math.round(win.performance.now()), dpr: win.devicePixelRatio || 1, view: [win.innerWidth, win.innerHeight], engine: win.navigator.userAgent, log: scrollLog() };
}

interface Finger { id: number; y: number | null; minY: number | null; maxY: number | null; dir: -1 | 0 | 1; sense: -1 | 0 | 1; moved: boolean; wentUp: boolean; scrolled: boolean; at: number; inner: boolean }
interface Press { wentUp: boolean; scrolled: boolean; at: number }
/** `end`: the furthest position the view is known to have (`max`, or where it rests past it). */
interface Seen { t: number; top: number; max: number; gap: number; client: number; end: number }
const within = (y: number, max: number) => Math.max(0, Math.min(max, y));
/** Where a row's top edge goes when it is brought into view only as far as needed. */
const nearest = (b: RowBox, client: number) => (b.off < 0 || b.h > client ? 0 : b.off + b.h > client ? client - b.h : b.off);

export type Follow = ReturnType<typeof createFollow>;

export function createFollow(port: Port, opts: FollowOptions = {}) {
  const tag = ++feeds;
  let mode: Mode = "following";
  // `off`: where the row is held; `want`: where the reveal meant to put it (it may not have had the room)
  let target: { id: string; off: number; want: number } | null = null;
  let finger: Finger | null = null, press: Press | null = null, middle = false;
  let liftUntil = 0;
  let engaged: { dir: -1 | 0 | 1; until: number; wentUp: boolean } | null = null;
  let latch = false;
  const holds = new Map<string, number>();
  let seen = false, lastTop = 0, lastMax = 0, lastContent = 0, lastClient = 0, lastView = 0, lastDpr = 1;
  // when the view was last seen past the end by more than rounding can explain (an elastic overscroll)
  let overAt = -Infinity;
  // where the view rests at the end when that is past `max` (see observe); the engine's own position at the last
  // look and since when it has not changed; whether the port measures the content's exact height
  let resting: number | null = null, lastRaw = 0, stillSince = -Infinity, exact = false;
  let own: number | null = null;
  let pending = false, anchorDue = false;
  let anchor: RowAt[] | null = null;
  const fresh = new Set<string>();
  let freshCount = 0;
  let rev = 0;
  let orphan: { kind: "finger" | "press"; id: number; prior: Mode } | null = null;
  let glide: { from: number; start: number } | null = null;
  let cancelTimer: (() => void) | null = null, armedFor = Infinity;
  let shown = "";
  let disposed = false;

  const entry = (e: string, n?: string): LogEntry => ({ t: Math.round(port.now()), f: tag, e, m: mode === "following" ? "F" : "R", y: Math.round(lastTop * 100) / 100, x: lastMax, c: lastClient, r: rev, ...(n ? { n } : {}) });
  const note = (e: string, n?: string) => {
    if (LOG.length >= LOG_SIZE) LOG.shift();
    LOG.push(entry(e, n));
  };
  /** A run of the same thing (a finger's moves, a scroll's events) is one line: its latest values and its count. */
  const noteRun = (e: string, kind: string, detail: string) => {
    const last = LOG.length ? LOG[LOG.length - 1] : null;
    if (last && last.f === tag && last.e === e && last.m === (mode === "following" ? "F" : "R") && (last.n === kind || (last.n ?? "").indexOf(kind + " ") === 0)) LOG[LOG.length - 1] = { ...entry(e, detail ? kind + " " + detail : kind), k: (last.k ?? 1) + 1 };
    else note(e, detail ? kind + " " + detail : kind);
  };
  const view = (): FollowState => {
    const gap = Math.max(0, lastMax - lastTop), overflow = lastMax > 1;
    return { mode, target: target ? target.id : null, gap, overflow, newBelow: freshCount, showJump: overflow && mode === "reading" && (target !== null || gap > port.tail() || freshCount > 0) };
  };
  const emit = () => {
    const s = view(), key = s.mode + "|" + (s.target ?? "") + "|" + s.newBelow + "|" + (s.showJump ? 1 : 0) + "|" + (s.overflow ? 1 : 0);
    if (key === shown) return;
    shown = key;
    opts.onChange?.(s);
  };
  const upWindow = (t: number) => !!engaged && engaged.dir <= 0 && t <= engaged.until;
  const paused = (t: number) => !!finger || !!press || holds.size > 0 || t < liftUntil || upWindow(t);
  const went = (t: number) => !!(finger && finger.wentUp) || !!(press && press.wentUp) || (!!engaged && t <= engaged.until && engaged.wentUp);

  function stopGlide() {
    if (!glide) return;
    glide = null;
    if (target) { const b = port.box(target.id); if (b) target.off = b.off; }
  }
  /** A reader's scroll input or an explicit call: whatever was deferred for an earlier one is void. (A move of
   *  the reader's that no input announced, a scrollbar's, counts the same way where it is seen: observe.) */
  function input() { rev++; own = null; orphan = null; stopGlide(); }
  function captureAnchor() { anchor = port.rows(); }
  /** A hold begins while following: the rows it holds are the ones on screen now. */
  function holdRows() { if (mode === "following" && seen) captureAnchor(); }

  function toReading(why: string) {
    if (mode === "reading") return;
    mode = "reading"; pending = false; anchorDue = false; resting = null;
    fresh.clear(); freshCount = 0;
    if (!target) captureAnchor();
    note("release", why);
  }
  function toFollowing(why: string) {
    if (mode === "following") return;
    mode = "following"; target = null; anchor = null; anchorDue = false; glide = null; resting = null;
    fresh.clear(); freshCount = 0;
    note("follow", why);
  }

  /** Our own write: the position it gave is recorded at once, so its scroll event compares equal. */
  function ownWrite(top: number, why: string) {
    port.write(top, why);
    const g = port.read(); if (!g) return;
    const max = Math.max(0, g.height - g.client);
    // a write to the end asks for more than there is: the engine stops it exactly where the view rests
    resting = mode === "following" && g.content !== undefined && top > max + 1 && g.top > max && g.top <= max + 1 ? g.top : null;
    lastRaw = g.top; stillSince = port.now();
    lastTop = Math.max(0, Math.min(resting ?? max, g.top)); lastMax = max; lastClient = g.client;
    lastContent = g.content ?? g.height; lastView = g.view ?? g.client; lastDpr = g.dpr ?? 1;
    own = lastTop;
    note("write", why);
  }

  /** Look at the feed and decide what the change since the last look was. Every scroll event, every input and
   *  every write goes through here first, so a reader's move is seen before anything is written. */
  function observe(src: string): Seen | null {
    const g = port.read();
    // A hidden feed decides nothing, and the first look after it is a new start: a browser may drop a hidden
    // element's scroll position, and that is nobody's move.
    if (!g || !(g.client > 0)) { seen = false; resting = null; return null; }
    const t = port.now();
    const max = Math.max(0, g.height - g.client);
    exact = g.content !== undefined;
    // The end. scrollHeight and clientHeight are whole numbers, each rounded on its own, so at a fractional scale or
    // zoom the view rests up to 1 px past the end they give (Chromium at scale 1.5: 0.67 px; WebKitGTK at page zoom
    // 1.25: exactly 1 px, for some content heights). `resting` is that place once it is known: our own write to
    // the end was stopped there, or a new gesture found the view standing still there. From the end on, every
    // position counts as the end (an elastic overscroll and its way back are no moves); below it every pixel is
    // the reader's. While the rest is not known the end is `max`, and a move that stays past `max` is not seen.
    if (resting !== null && !(resting > max && resting <= max + 1)) resting = null;
    let top = Math.max(0, Math.min(resting ?? max, g.top)), gap = max - top;
    const content = g.content ?? g.height, view = g.view ?? g.client, dpr = g.dpr ?? 1;
    // only more than that 1 px is an overscroll
    if (g.top > max + 1) overAt = t;
    if (Math.abs(g.top - lastRaw) > 0.001) stillSince = t;
    lastRaw = g.top;
    if (engaged && t > engaged.until) engaged = null;
    if (!seen) {
      seen = true; lastTop = top; lastMax = max; lastContent = content; lastClient = g.client; lastView = view; lastDpr = dpr; stillSince = t;
      if (mode === "following") pending = true; else anchorDue = true;
      return { t, top, max, gap, client: g.client, end: Math.max(max, top) };
    }
    const was = mode;
    const slack = own !== null ? 0.05 : 0.001;
    const up = top < lastTop - slack, down = top > lastTop + slack;
    const moved = up || down;
    let layout = false;
    if (src === "scroll") own = null;
    if (moved) {
      const fell = lastTop - top;
      // the end fell: there is less content, or the feed's own view grew (either may be a fraction of a pixel
      // that the whole-number sizes do not show)
      const shrunk = Math.max(0, lastMax - max, lastContent - content, view - lastView);
      const shrank = lastMax - max > 0.5 || lastContent - content > 0.05 || view - lastView > 0.05;
      const contact = !!finger || !!press || t < liftUntil || upWindow(t);
      // a finger that has turned and drags toward newer content is not moving the view up, whatever it did before
      const fingerToNewer = !!finger && finger.sense > 0 && finger.dir > 0;
      const activeUp = !!(finger && !fingerToNewer && (finger.wentUp || finger.sense < 0)) || !!(press && press.wentUp) || (!!engaged && t <= engaged.until && (engaged.wentUp || engaged.dir < 0));
      // the browser clamping after content shrank: the view is at the end and fell by no more than the content did
      const clamp = up && !activeUp && shrank && gap <= EPS && fell <= shrunk + EPS;
      // a rebound: the return from an overscroll, which may take several looks, ending at the end
      const rebound = up && !contact && !middle && !activeUp && t - overAt <= INTENT_MS && gap <= EPS;
      const zoom = dpr !== lastDpr && !activeUp;
      // The engine's own end. The thread that scrolls for a finger or a wheel rounds the end by itself, and where the
      // feed's box is a fraction of a pixel tall that end is up to 1 px short of the whole-number one a write reaches
      // (Chromium, measured). A reader at the end who pushes on toward newer content is taken there: up, and by
      // nobody's wish. Only that: the view was at the end, it rose by no more than 1 px, and the scrolling in force
      // points toward newer content (a finger dragging that way, or a wheel, key or lifted finger that still owns it).
      const pushing = finger ? fingerToNewer : !press && !middle && !!engaged && t <= engaged.until && engaged.dir > 0;
      const short = up && pushing && lastTop >= lastMax - 0.001 && fell <= 1.001;
      layout = clamp || rebound || zoom || short;
      if (layout) {
        note(clamp ? "clamp" : rebound ? "rebound" : zoom ? "zoom" : "short");
        // after a clamp the view is where the engine put it, at the new end; after the others the rest is not known
        resting = clamp && exact && g.top > max && g.top <= max + 1 ? g.top : null;
        top = Math.max(0, Math.min(resting ?? max, g.top)); gap = max - top;
      } else {
        // the reader's move (or one nobody asked for, which counts as the reader's): what waited for them to do
        // nothing is void, in either mode
        rev++;
        if (finger) { finger.scrolled = true; finger.at = t; if (up) { finger.wentUp = true; if (!finger.dir) finger.dir = -1; } else if (!finger.dir) finger.dir = 1; }
        if (press) { press.scrolled = true; press.at = t; if (up) press.wentUp = true; }
        if (engaged && t <= engaged.until) { engaged.until = Math.max(engaged.until, t + EXTEND_MS); if (up) engaged.wentUp = true; }
        if (t < liftUntil) liftUntil = t + EXTEND_MS;
        orphan = null;
        if (glide) { glide = null; if (target) { const b = port.box(target.id); if (b) target.off = b.off; } }
        if (up) {
          latch = false;
          if (mode === "following") toReading(contact ? "moved under contact" : "moved with no input");
          else if (target) { target = null; }
        } else {
          const drive = !!press || middle || (!!finger && finger.dir >= 0) || (!!engaged && t <= engaged.until && engaged.dir >= 0) || latch;
          if (drive && target) target = null;
          if (mode === "reading" && drive && gap <= (went(t) ? EPS : port.tail())) toFollowing("returned");
        }
      }
    }
    const changed = max !== lastMax || g.client !== lastClient || Math.abs(content - lastContent) > 0.05 || Math.abs(view - lastView) > 0.05 || dpr !== lastDpr;
    const by = top - lastTop;
    lastTop = top; lastMax = max; lastContent = content; lastClient = g.client; lastView = view; lastDpr = dpr;
    if (moved || changed) noteRun("see", src + (up ? " up" : down ? " down" : "") + (changed ? " layout" : ""), "");
    if (changed) { if (mode === "following") pending = true; else anchorDue = true; }
    // A reader who moved is where they want to be: their row is held from there. When the layout changed in the
    // same look, the rows on screen already carry that change, so only the move itself is taken (the row's old
    // place, less the move): what the layout did on top of it is still put back.
    // The rows held under a hand while FOLLOWING (settle) are kept the same way.
    if (was === mode && (mode === "reading" || anchor) && moved && !glide) {
      if (target) { if (layout) { const b = port.box(target.id); if (b) target.off = b.off; } else target.off -= by; }
      else if (!changed || !anchor) captureAnchor();
      else for (const a of anchor) a.off -= by;
    }
    return { t, top, max, gap, client: g.client, end: Math.max(max, top) };
  }
  /** A new gesture finds the view standing still past the whole-number end, with nothing under way that could be
   *  holding it there (no contact, no wheel or lifted finger that still owns the scrolling, no overscroll just
   *  now): that is where it rests, and a move up from there is the reader's. */
  function learnRest(t: number) {
    if (resting !== null || mode !== "following" || !exact || !seen) return;
    if (finger || press || t < liftUntil || (engaged && t <= engaged.until)) return;
    if (t - stillSince < EXTEND_MS || t - overAt <= INTENT_MS) return;
    if (lastRaw > lastMax && lastRaw <= lastMax + 1) { resting = lastRaw; lastTop = lastRaw; }
  }

  /** Put the reader's row back where it was (READING only). Only what remains to correct is written. */
  function keepRow(o: Seen) {
    if (target) {
      const b = port.box(target.id); if (!b) return;
      // The row stays where the reveal put it. One the reveal left above its line, for want of content above,
      // goes down to the line once there is some. Nothing takes it further toward the newest than the reveal did.
      const d = b.off - (target.off < target.want - EPS ? target.want : target.off);
      const to = within(o.top + d, o.end);
      if (Math.abs(d) > EPS && Math.abs(to - o.top) > 0.5) { ownWrite(to, "row"); const n = port.box(target.id); if (n) target.off = n.off; }
      return;
    }
    if (!anchor || !anchor.length) { captureAnchor(); return; }
    for (const a of anchor) {
      const b = port.box(a.id); if (!b) continue;
      const d = b.off - a.off, to = within(o.top + d, o.end);
      if (Math.abs(d) > EPS && Math.abs(to - o.top) > 0.5) ownWrite(to, "row");
      break;
    }
    captureAnchor();
  }
  /** Rows landed or grew above the ones held while FOLLOWING: down by as much. Never up: when rows above go, the
   *  engine keeps the view at the end by itself, and a write up from there would leave it. */
  function keepHeld(o: Seen) {
    for (const a of anchor!) {
      const b = port.box(a.id); if (!b) continue;
      const d = b.off - a.off, to = within(o.top + d, o.end);
      if (d > EPS && to - o.top > 0.5) ownWrite(to, "row");
      break;
    }
    captureAnchor();
  }
  /** After a look: write what the mode owes, unless a hold says wait. */
  function settle(o: Seen) {
    if (mode === "following") {
      // Held: the way to the newest waits, but the rows on screen stay where they are when something lands above
      // them (an older page: the view went up by its whole height under a pressed button, and the click was lost).
      if (paused(o.t)) { if (!anchor) captureAnchor(); else if (pending) keepHeld(o); return; }
      anchor = null;
      if (!pending) return;
      pending = false;
      if (o.gap > 0.5) ownWrite(o.max + 1e6, "pin");
    } else {
      // The reader's row goes back at once, also under their hand: a page landing above a scrolling reader
      // would otherwise jump by its whole height. It is exact against where they are now, so it takes nothing
      // from their own move.
      if (!anchorDue || glide) return;
      anchorDue = false;
      keepRow(o);
    }
  }

  function stepGlide(t: number) {
    const gl = glide; if (!gl || !target) { glide = null; return; }
    const b = port.box(target.id); if (!b) { glide = null; return; }
    const dest = within(lastTop + (b.off - target.want), Math.max(lastMax, lastTop));
    const p = Math.min(1, (t - gl.start) / GLIDE_MS), e = 1 - (1 - p) * (1 - p);
    ownWrite(p >= 1 ? dest : gl.from + (dest - gl.from) * e, "glide");
    if (p >= 1) { glide = null; const n = port.box(target.id); if (n) target.off = n.off; }
  }
  function lost(kind: "finger" | "press", t: number) {
    const id = kind === "finger" && finger ? finger.id : 0, prior = mode;
    if (kind === "finger") finger = null; else press = null;
    pending = false;
    toReading("lost contact");
    orphan = { kind, id, prior };
    note("orphan", kind + " " + Math.round(t));
  }
  /** The contact that was given up did end, and nothing moved since: the feed is what it was before it. */
  function restoreOrphan(t: number) {
    const o = orphan; orphan = null;
    if (!o || o.prior !== "following" || mode !== "reading") return;
    toFollowing("contact ended"); pending = true; liftUntil = t + EXTEND_MS;
  }
  function tick() {
    cancelTimer = null; armedFor = Infinity;
    if (disposed) return;
    const t = port.now();
    if (finger && t - finger.at >= ORPHAN_MS) lost("finger", t);
    if (press && t - press.at >= ORPHAN_MS) lost("press", t);
    if (glide) stepGlide(t);
    const o = observe("timer"); if (o) settle(o);
    emit(); arm();
  }
  function arm() {
    if (disposed) return;
    const t = port.now();
    let at = Infinity;
    // A drag toward the end may lift without a final scroll event. Recheck any pin a resize
    // or arrival left waiting under the finger. A new touch or an upward move still wins.
    if (glide || (seen && pending && mode === "following" && !paused(t))) at = t + FRAME_MS;
    if (pending || anchorDue) {
      if (liftUntil > t) at = Math.min(at, liftUntil);
      if (upWindow(t)) at = Math.min(at, engaged!.until + 1);
    }
    if (finger) at = Math.min(at, finger.at + ORPHAN_MS);
    if (press) at = Math.min(at, press.at + ORPHAN_MS);
    if (at === Infinity) { if (cancelTimer) { cancelTimer(); cancelTimer = null; armedFor = Infinity; } return; }
    if (cancelTimer && armedFor <= at) return;
    if (cancelTimer) cancelTimer();
    armedFor = at;
    cancelTimer = port.timer(Math.max(0, at - t), tick);
  }
  const done = () => { emit(); arm(); };

  // ----------------------------------------------------------------------------------------- the reader's input
  function towardOlder(why: string) {
    const o = observe("input"); if (!o) return;
    input(); latch = false;
    if (!(o.top > 0 || target)) return; // nothing can move up: the feed fits
    const had = !!target; target = null;
    if (mode === "following") toReading(why); else if (had) captureAnchor();
    engaged = { dir: -1, until: o.t + INTENT_MS, wentUp: true };
  }
  function towardNewer(why: string) {
    const o = observe("input"); if (!o) return;
    input(); latch = true;
    // a wheel or key toward newer content is a new move of the reader's, whatever came before it
    engaged = { dir: 1, until: o.t + INTENT_MS, wentUp: false };
    if (target) { target = null; captureAnchor(); }
    // at the very end nothing can move: the push itself is the return
    if (mode === "reading" && o.gap <= EPS) toFollowing(why);
  }
  /** The tracked finger is gone: by its own end, by a cancel, or because a later touch event no longer lists it. */
  function lift(cancelled: boolean, rest: number[]) {
    const f = finger; if (!f) return;
    const o = observe("input"); // a move whose scroll event is still queued is seen while the finger still counts
    const t = port.now();
    note("in", cancelled ? "finger cancelled" : "finger up");
    if (rest.length) { finger = { id: rest[0]!, y: null, minY: null, maxY: null, dir: 0, sense: 0, moved: true, wentUp: f.wentUp, scrolled: f.scrolled, at: t, inner: f.inner }; return; }
    finger = null;
    if (cancelled) latch = false;
    if (f.scrolled || f.sense) {
      // After a confirmed return, an earlier move up in this drag must not turn a browser
      // clamp (e.g. keyboard dismissal) into a release. Keep the wobble guard until then.
      const returned = mode === "following" && f.sense > 0 && f.dir > 0;
      engaged = { dir: f.dir || f.sense, until: t + INTENT_MS, wentUp: f.wentUp && !returned };
    } else if (f.moved || cancelled) liftUntil = t + EXTEND_MS;
    else if (o) settle(o); // a clean tap: nothing was scrolled, what waited is written now
  }
  function gone(ids: number[]) {
    if (finger && ids.indexOf(finger.id) < 0) lift(false, ids);
    if (orphan && orphan.kind === "finger" && ids.indexOf(orphan.id) < 0) restoreOrphan(port.now());
  }

  return {
    /** A wheel or trackpad step that belongs to this feed (not prevented, not a zoom, not an inner scroller's). */
    wheel(dy: number) { if (!dy || disposed) return; noteRun("in", dy < 0 ? "wheel up" : "wheel down", String(Math.round(dy * 100) / 100)); if (dy < 0) towardOlder("wheel"); else towardNewer("wheel at the end"); done(); },
    /** A scrolling key with the focus in this feed. */
    key(k: "up" | "down" | "end") {
      if (disposed) return;
      middle = false;
      note("in", "key " + k);
      if (k === "end") { this.follow(); return; }
      if (k === "up") towardOlder("key"); else towardNewer("key at the end");
      done();
    },
    /** `ids`: every touch that is down after this event. `inner`: the finger is on a scroller inside the feed. */
    touchStart(id: number, y: number | null, ids: number[], inner = false) {
      if (disposed) return;
      const t = port.now();
      if (finger && ids.indexOf(finger.id) < 0) lift(false, []);
      if (orphan && orphan.kind === "finger" && ids.indexOf(orphan.id) < 0) restoreOrphan(t);
      if (finger) { finger.at = t; done(); return; } // a second finger: the first stays the contact
      note("in", "finger down" + (y === null ? "" : " " + Math.round(y)) + (inner ? " inner" : ""));
      observe("input"); learnRest(t); stopGlide();
      // A new contact stops the previous swipe's momentum. Only this gesture's own
      // upward movement narrows its return threshold to the very end.
      engaged = null; latch = false;
      finger = { id, y, minY: y, maxY: y, dir: 0, sense: 0, moved: false, wentUp: false, scrolled: false, at: t, inner };
      holdRows(); done();
    },
    touchMove(id: number, y: number | null, ids: number[]) {
      if (disposed) return;
      gone(ids);
      const f = finger; if (!f || f.id !== id) { done(); return; }
      f.at = port.now();
      if (y === null || f.y === null || f.minY === null || f.maxY === null || y === f.y) { done(); return; }
      noteRun("in", y > f.y ? "finger to older" : "finger to newer", String(Math.round(y)));
      f.moved = true; f.dir = y > f.y ? -1 : 1; // a finger moving down the screen shows older content
      f.y = y; f.minY = Math.min(f.minY, y); f.maxY = Math.max(f.maxY, y);
      if (!f.inner) {
        if (y - f.minY >= DRAG && f.sense !== -1) {
          f.sense = -1; f.maxY = y;
          const o = observe("input");
          if (o) { latch = false; if (o.top > 0 || target) { input(); f.wentUp = true; const had = !!target; target = null; if (mode === "following") toReading("drag"); else if (had) captureAnchor(); } }
        } else if (f.maxY - y >= DRAG && f.sense !== 1) {
          f.sense = 1; f.minY = y;
          const o = observe("input");
          if (o) { input(); latch = true; if (target) { target = null; captureAnchor(); } if (mode === "reading" && o.gap <= EPS) toFollowing("drag at the end"); }
        }
      }
      done();
    },
    touchEnd(id: number, ids: number[]) {
      if (disposed) return;
      if (finger && finger.id === id) lift(false, ids);
      else if (orphan && orphan.kind === "finger" && orphan.id === id) restoreOrphan(port.now());
      gone(ids); done();
    },
    touchCancel(id: number, ids: number[]) {
      if (disposed) return;
      if (finger && finger.id === id) lift(true, ids);
      else if (orphan && orphan.kind === "finger" && orphan.id === id) restoreOrphan(port.now());
      gone(ids); done();
    },
    /** Proof from elsewhere (a touch pointer's pointerup) that no finger is down any more. */
    fingersUp() { if (disposed) return; gone([]); done(); },
    /** A mouse or pen press inside the feed: the scrollbar, a selection drag, a click. */
    pointerDown(button: number) {
      if (disposed) return;
      note("in", "press " + button);
      observe("input"); learnRest(port.now()); stopGlide();
      const was = middle; middle = !was && button === 1;
      press = { wentUp: false, scrolled: false, at: port.now() };
      holdRows(); done();
    },
    pointerUp() {
      if (disposed) return;
      const t = port.now();
      if (!press) { if (orphan && orphan.kind === "press") restoreOrphan(t); done(); return; }
      const o = observe("input"); // a thumb move whose scroll event is still queued is seen while the press still counts
      const p = press; press = null;
      note("in", "press up");
      if (p.scrolled) liftUntil = t + EXTEND_MS; else if (o) settle(o);
      done();
    },
    /** The window lost the focus or was hidden: every gesture is over; the mode stays. */
    blur() {
      if (disposed) return;
      const had = !!finger || !!press;
      note("in", "blur");
      observe("input");
      finger = null; press = null; middle = false; engaged = null; latch = false;
      if (had) liftUntil = port.now() + EXTEND_MS;
      done();
    },
    scrollEnd() {
      if (disposed) return;
      // The last compositor position can arrive here. Read it while the direction of
      // a long fling is still known, even if its last scroll event was a second ago.
      const o = observe("scrollend");
      if (latch) note("in", "scroll end");
      latch = false;
      if (o) settle(o);
      done();
    },
    /** Find in page is about to show a match inside the feed. */
    beforeMatch() { if (disposed) return; note("in", "find"); if (!observe("input")) return; input(); latch = false; target = null; if (mode === "following") toReading("find"); done(); },
    /** A scroll event of the feed. */
    scrolled() { if (disposed) return; const o = observe("scroll"); if (o) settle(o); done(); },

    // ------------------------------------------------------------------------------------------- the surface
    /** After any commit or size change that may have changed the rows. `arrived`: the new items at the tail. */
    changed(o?: { arrived?: readonly string[] | number }) {
      if (disposed) return;
      const s = observe("content");
      const a = o?.arrived;
      if (mode === "reading" && a) {
        if (typeof a === "number") freshCount += a;
        else for (const id of a) if (!fresh.has(id)) { fresh.add(id); freshCount++; }
      }
      // The surface says its rows changed. A reader's row may have moved though the feed is no taller or shorter (a
      // row dropped above them for one added below, two rows changing size against each other): no size shows that.
      if (mode === "reading") anchorDue = true;
      if (s) settle(s);
      done();
    },
    /** The jump control, End, a send. With `at` (from rev()) it acts only if the reader did nothing since. */
    follow(at?: number) {
      if (disposed) return;
      if (at !== undefined && at !== rev) { note("stale follow"); return; }
      input(); target = null; engaged = null; latch = false; liftUntil = 0; middle = false;
      const o = observe("input");
      toFollowing("asked"); pending = true;
      if (o) settle(o);
      done();
    },
    /** Changes whenever the reader scrolls or acts, and with every explicit call that moves the view. */
    rev: () => rev,
    /** The surface moves the view itself next. */
    release() { if (disposed) return; if (!observe("input")) return; input(); latch = false; if (mode === "following") toReading("asked"); done(); },
    /** A jump the reader asked for. `nearest`: only as far as needed, and a row already in view changes nothing.
     *  `start`: the row's top edge `offset` px under the feed's (under an overlay; a negative offset shows a part
     *  further down a tall row). */
    reveal(id: string, o: { block?: "center" | "nearest" | "start"; offset?: number; smooth?: boolean } = {}): boolean {
      if (disposed) return false;
      const s = observe("input"); if (!s) return false;
      const b = port.box(id); if (!b) return false;
      let dest = Math.max(0, (s.client - b.h) / 2);
      if (o.block === "start") dest = o.offset ?? 0;
      else if (o.block === "nearest") {
        dest = nearest(b, s.client);
        if (Math.abs(dest - b.off) < 0.5) return true;
      }
      input(); latch = false; engaged = null; liftUntil = 0;
      target = { id, off: b.off, want: dest }; anchor = null;
      if (mode === "following") toReading("reveal"); else note("reveal");
      const to = within(s.top + b.off - dest, s.end);
      if (o.smooth && Math.abs(to - s.top) > 1) glide = { from: s.top, start: s.t };
      else if (Math.abs(to - s.top) > 0.5) { ownWrite(to, "reveal"); const n = port.box(id); if (n) target.off = n.off; }
      done();
      return true;
    },
    /** The reader's own step to a row with the keyboard (Tab through the rows). The view moves only as far as
     *  needed to show the row, and that move is the reader's scrolling: up releases, down to the end follows again.
     *  It holds no target. A row already in view changes nothing. */
    step(id: string): boolean {
      if (disposed) return false;
      const s = observe("input"); if (!s) return false;
      const b = port.box(id); if (!b) return false;
      const to = within(s.top + b.off - nearest(b, s.client), s.end);
      if (Math.abs(to - s.top) < 0.5) return true;
      note("in", "step");
      if (to < s.top) towardOlder("step"); else towardNewer("step at the end");
      ownWrite(to, "step");
      if (mode === "reading") { if (to > s.top && lastMax - lastTop <= port.tail()) toFollowing("returned"); else captureAnchor(); }
      done();
      return true;
    },
    /** The first placement: at `mark` (its top `offset` px below the top edge, or centred), else at the newest.
     *  It follows when that leaves the end within the tail. */
    open(o: { mark?: string; offset?: number; center?: boolean } = {}) {
      if (disposed) return;
      input(); target = null; engaged = null; latch = false; liftUntil = 0; fresh.clear(); freshCount = 0; resting = null;
      const s = observe("input");
      if (!s) { mode = "following"; pending = true; return; }
      const b = o.mark ? port.box(o.mark) : null;
      if (b) { const to = within(s.top + b.off - (o.center ? Math.max(0, (s.client - b.h) / 2) : o.offset ?? 0), s.end); if (Math.abs(to - s.top) > 0.5) ownWrite(to, "open"); }
      if (!b || lastMax - lastTop <= port.tail()) { toFollowing("opened"); pending = true; const n = observe("input"); if (n) settle(n); }
      else { toReading("opened"); captureAnchor(); }
      done();
    },
    /** A named hold from the surface (an open context menu): writes wait until it is released. */
    hold(name: string): () => void {
      if (!disposed && !paused(port.now()) && observe("input")) holdRows();
      holds.set(name, (holds.get(name) ?? 0) + 1);
      let open = true;
      return () => {
        if (!open) return; open = false;
        const n = (holds.get(name) ?? 1) - 1;
        if (n > 0) holds.set(name, n); else holds.delete(name);
        if (disposed) return;
        const o = observe("input"); if (o) settle(o);
        done();
      };
    },
    snapshot(): FollowSnapshot {
      observe("input");
      const rows = mode === "reading" ? port.rows() : [];
      return { following: mode === "following", top: lastTop, ...(rows.length ? { row: rows[0] } : {}) };
    },
    restore(s: FollowSnapshot) {
      if (disposed) return;
      if (s.following) { this.open(); return; }
      input(); target = null; engaged = null; latch = false; liftUntil = 0;
      const o = observe("input");
      if (o) { const b = s.row ? port.box(s.row.id) : null; const to = within(b && s.row ? o.top + b.off - s.row.off : s.top, o.end); if (Math.abs(to - o.top) > 0.5) ownWrite(to, "restore"); }
      toReading("restored"); captureAnchor();
      done();
    },
    state(): FollowState { return view(); },
    /** Old rows may be dropped only while following with nothing held. */
    canTrim(): boolean { const o = observe("input"); return !!o && mode === "following" && !paused(o.t) && !glide; },
    dispose() { disposed = true; if (cancelTimer) cancelTimer(); cancelTimer = null; },
  };
}

// ============================================================================================ shared vectors
// A feed made of numbers, and the steps of followbottom.vectors.json played on it. Both repositories run the same
// vectors through this, so the two copies cannot drift in behaviour.

export interface SimRow { id: string; h: number }
export interface Vector {
  name: string;
  /** `rows`: [id, height] pairs, or { count, h } for r1..rN of one height. `round`: the engine reports whole-number
   *  sizes (scrollHeight, clientHeight) over a fractional layout, as at a fractional device scale; positions stay
   *  fractional and the view can rest up to 1 px past the end those sizes give. `lag`: the engine reports a
   *  scrollHeight this much under the layout's (WebKit under page zoom rounds each number on its own): with 1 the
   *  view rests 1 px past the end the sizes give, at whole-pixel positions too; with -1 it rests 1 px short of it.
   *  `plain`: the port measures no exact heights (a feed without a content wrapper). */
  feed: { client: number; rows: Array<SimRow | [string, number]> | { count: number; h: number }; padTop?: number; padBottom?: number; dpr?: number; top?: number; round?: boolean; lag?: number; plain?: boolean };
  /** Run only in these variants (default both): "float" keeps fractional positions, "whole" floors them. */
  only?: Array<"float" | "whole">;
  steps: Array<Record<string, unknown>>;
  /** The complete series of writes, as [why, resulting top] pairs. */
  writes?: Array<[string, number]>;
}
export interface VectorResult { name: string; variant: string; ok: boolean; errors: string[]; writes: Array<[string, number]> }

export function runVector(v: Vector, variant: "float" | "whole"): VectorResult {
  const errors: string[] = [], writes: Array<[string, number]> = [];
  const whole = variant === "whole";
  const given = v.feed.rows;
  const rows: SimRow[] = Array.isArray(given) ? given.map((r) => (Array.isArray(r) ? { id: r[0], h: r[1] } : { ...r })) : Array.from({ length: given.count }, (_, i) => ({ id: "r" + (i + 1), h: given.h }));
  const padTop = v.feed.padTop ?? 0, padBottom = v.feed.padBottom ?? 0;
  let client = v.feed.client, dpr = v.feed.dpr ?? 1, clock = 0, top = 0, seq = 0;
  const timers: Array<{ at: number; n: number; fn: () => void; live: boolean }> = [];
  const content = () => rows.reduce((n, r) => n + r.h, 0) + padTop + padBottom;
  const round = !!v.feed.round && !whole, lag = v.feed.lag ?? 0, plain = !!v.feed.plain;
  const height = () => (whole || round ? Math.round(content()) : content());
  const maxTop = () => Math.max(0, (round ? content() : height()) - client);
  const snap = (y: number) => (whole ? Math.floor(y) : y);
  const clampTop = () => { if (top > maxTop()) top = maxTop(); if (top < 0) top = 0; };
  const offOf = (id: string): RowBox | null => { let y = padTop - top; for (const r of rows) { if (r.id === id) return { off: y, h: r.h }; y += r.h; } return null; };
  const port: Port = {
    read: () => (client > 0 ? { top, height: height() - lag, client: round ? Math.round(client) : client, ...(plain ? {} : { content: content(), view: client }), dpr } : null),
    write: (y, why) => { top = snap(Math.max(0, Math.min(maxTop(), y))); writes.push([why ?? "", Math.round(top * 100) / 100]); },
    now: () => clock,
    timer: (ms, fn) => { const e = { at: clock + ms, n: seq++, fn, live: true }; timers.push(e); return () => { e.live = false; }; },
    rows: () => { const out: RowAt[] = []; let y = padTop - top; for (const r of rows) { if (y + r.h > 0.5 && out.length < 4) out.push({ id: r.id, off: y }); y += r.h; } return out; },
    box: offOf,
    tail: () => tailFor(padBottom),
  };
  const f = createFollow(port);
  const call = (fn: () => void) => fn();
  const advance = (to: number) => {
    for (;;) {
      const due = timers.filter((e) => e.live && e.at <= to).sort((a, b) => a.at - b.at || a.n - b.n)[0];
      if (!due) break;
      due.live = false; clock = Math.max(clock, due.at);
      call(due.fn);
    }
    clock = to;
  };
  const savedRev: Record<string, number> = {};
  let marked = 0, shownClient = 0;
  const releases: Record<string, () => void> = {};
  const fail = (i: number, m: string) => errors.push("step " + i + ": " + m);
  const num = (x: unknown) => (typeof x === "number" ? x : NaN);
  top = v.feed.top ?? maxTop(); clampTop(); top = snap(top);
  call(() => f.open());
  writes.length = 0;
  v.steps.forEach((raw, i) => {
    const s = raw as Record<string, any>;
    if ("wait" in s) advance(clock + num(s.wait));
    else if ("wheel" in s) call(() => f.wheel(num(s.wheel)));
    else if ("key" in s) call(() => f.key(s.key));
    else if ("touch" in s) {
      const id = s.id ?? 1, ids: number[] = s.ids ?? (s.touch === "start" || s.touch === "move" ? [id] : []), y = "y" in s ? num(s.y) : null;
      call(() => { if (s.touch === "start") f.touchStart(id, y, ids, !!s.inner); else if (s.touch === "move") f.touchMove(id, y, ids); else if (s.touch === "end") f.touchEnd(id, ids); else f.touchCancel(id, ids); });
    } else if ("fingersUp" in s) call(() => f.fingersUp());
    else if ("press" in s) call(() => f.pointerDown(num(s.press)));
    else if ("unpress" in s) call(() => f.pointerUp());
    else if ("blur" in s) call(() => f.blur());
    else if ("scrollend" in s) f.scrollEnd();
    else if ("beforematch" in s) call(() => f.beforeMatch());
    else if ("scroll" in s) {
      // the reader's (or the engine's) own scrolling: `to`, `by`, or `raw` past the end; `quiet` holds its event back
      const c = s.scroll as Record<string, any>;
      if ("raw" in c) top = num(c.raw);
      else { top = "to" in c ? (c.to === "end" ? maxTop() : num(c.to)) : top + num(c.by); if (top > maxTop()) top = maxTop(); if (top < 0) top = 0; top = snap(top); }
      if (!c.quiet) call(() => f.scrolled());
    } else if ("deliver" in s) call(() => { if (s.deliver === "scroll") f.scrolled(); else f.changed(); });
    else if ("layout" in s) {
      // a layout change: rows added, removed or resized, the feed's own height, the device scale. The browser
      // clamps; `notify` says what tells the module (default: the surface's commit), "none" leaves it for `deliver`.
      const c = s.layout as Record<string, any>;
      const arrived: string[] = [];
      for (const a of c.add ?? []) { const r: SimRow = { id: a[0], h: a[1] }; if (c.at === "start") rows.unshift(r); else { rows.push(r); arrived.push(r.id); } }
      for (const id of c.remove ?? []) { const k = rows.findIndex((r) => r.id === id); if (k >= 0) rows.splice(k, 1); }
      for (const g of c.grow ?? []) { const r = rows.find((x) => x.id === g[0]); if (r) r.h = Math.max(0, r.h + g[1]); }
      if ("client" in c) client = num(c.client);
      if ("dpr" in c) dpr = num(c.dpr);
      clampTop(); top = snap(top);
      const how = c.notify ?? "content";
      if (how === "content") call(() => f.changed(arrived.length && c.arrive !== false ? { arrived } : undefined));
      else if (how === "scroll") call(() => f.scrolled());
    } else if ("follow" in s) call(() => f.follow(typeof s.follow === "string" ? savedRev[s.follow] : undefined));
    else if ("saveRev" in s) savedRev[s.saveRev] = f.rev();
    else if ("release" in s) call(() => f.release());
    else if ("reveal" in s) { const c = s.reveal as Record<string, any>; call(() => { if (!f.reveal(c.id, { block: c.block, offset: c.offset, smooth: c.smooth })) fail(i, "reveal found no row " + c.id); }); }
    else if ("step" in s) call(() => { if (!f.step(s.step)) fail(i, "step found no row " + s.step); });
    else if ("open" in s) call(() => f.open(s.open === true ? {} : s.open));
    else if ("hold" in s) releases[s.hold] = f.hold(s.hold);
    else if ("unhold" in s) call(() => releases[s.unhold]?.());
    else if ("snapshot" in s) { const sn = f.snapshot(); call(() => f.restore(sn)); }
    else if ("mark" in s) marked = top;
    else if ("hide" in s) { shownClient = client; client = 0; top = 0; call(() => f.changed()); } // hidden, and its position dropped
    else if ("show" in s) { client = shownClient; call(() => f.changed()); }
    else if (!("expect" in s)) fail(i, "unknown step " + JSON.stringify(s));
    if ("expect" in s) {
      const e = s.expect as Record<string, any>, st = f.state();
      const near = (a: number, b: number) => Math.abs(a - b) <= 0.01;
      if ("mode" in e && st.mode !== e.mode) fail(i, "mode is " + st.mode + ", expected " + e.mode);
      if ("top" in e && !near(top, e.top === "end" ? maxTop() : e.top === "mark" ? marked : e.top)) fail(i, "top is " + top + ", expected " + e.top);
      if ("gap" in e && !near(maxTop() - top, e.gap)) fail(i, "gap is " + (maxTop() - top) + ", expected " + e.gap);
      if ("jump" in e && st.showJump !== e.jump) fail(i, "jump control is " + st.showJump + ", expected " + e.jump);
      if ("new" in e && st.newBelow !== e.new) fail(i, "new below is " + st.newBelow + ", expected " + e.new);
      if ("target" in e && st.target !== e.target) fail(i, "target is " + st.target + ", expected " + e.target);
      if ("off" in e) { const b = offOf(e.off[0]); if (!b || !near(b.off, e.off[1])) fail(i, "row " + e.off[0] + " is at " + (b ? b.off : "nowhere") + ", expected " + e.off[1]); }
      if ("writes" in e && writes.length !== e.writes) fail(i, "writes so far: " + writes.length + ", expected " + e.writes + " " + JSON.stringify(writes));
    }
  });
  if (v.writes) {
    const got = JSON.stringify(writes), want = JSON.stringify(v.writes);
    if (got !== want) errors.push("writes are " + got + ", expected " + want);
  }
  f.dispose();
  return { name: v.name, variant, ok: errors.length === 0, errors, writes };
}

// ================================================================================================= the DOM side

export interface AttachOptions extends FollowOptions {
  /** The wrapper around the rows (one element whose height is the content's). */
  content?: HTMLElement | null;
  /** Selector of the rows inside the scroller that can anchor the reader's place, and each one's stable id. */
  rows?: string;
  rowId?: (el: HTMLElement) => string;
  /** After the module has dealt with a scroll event. */
  onScroll?: () => void;
}
export type DomFollow = Follow & { detach(): void; reduceMotion(): boolean };

/** Whether a scroller between `from` and `outer` can still scroll that way: the input is its own then. */
export function innerTakes(from: EventTarget | null, outer: HTMLElement, dy: number): boolean {
  // (by node type, not instanceof: the feed may live in another window's document, whose classes are not this one's)
  const node = from as Node | null, win = outer.ownerDocument.defaultView;
  let n: Element | null = !node || typeof node.nodeType !== "number" ? null : node.nodeType === 1 ? (node as Element) : node.parentElement;
  while (win && n && n !== outer) {
    if (n.scrollHeight > n.clientHeight + 1) {
      const oy = win.getComputedStyle(n).overflowY;
      if (oy === "auto" || oy === "scroll" || oy === "overlay") {
        if (dy === 0) return true;
        if (dy < 0 ? n.scrollTop > 0.5 : n.scrollTop + n.clientHeight < n.scrollHeight - 0.5) return true;
      }
    }
    n = n.parentElement;
  }
  return false;
}

const EDITABLE = "input, textarea, select, [contenteditable]:not([contenteditable='false'])";

/** Bind the behaviour to a scroller. Nothing else may write its scrollTop. */
export function attachFollow(el: HTMLElement, o: AttachOptions = {}): DomFollow {
  const doc = el.ownerDocument, win = doc.defaultView!;
  const content = o.content ?? null;
  const rowSel = o.rows ?? "[data-follow-row]";
  const rowId = o.rowId ?? ((r: HTMLElement) => r.id || r.dataset.followRow || "");
  let list: HTMLElement[] | null = null;
  let tail = 8;
  // The feed may sit inside a scaled surface (Orgtree's canvas): its box on screen over its layout height. The
  // layout height is a whole number over a fractional one, so a ratio within 1 % of 1 is no scale at all.
  const scaleOf = (r: DOMRect) => { const h = el.offsetHeight; if (!h) return 1; const k = r.height / h; return k > 0 && Math.abs(k - 1) >= 0.01 ? k : 1; };
  const scale = () => scaleOf(el.getBoundingClientRect());
  const measureTail = () => {
    const cs = win.getComputedStyle(el), cc = content ? win.getComputedStyle(content) : null;
    tail = tailFor((parseFloat(cs.paddingBottom) || 0) + (cc ? (parseFloat(cc.paddingBottom) || 0) + (parseFloat(cc.marginBottom) || 0) : 0));
  };
  const rowsNow = () => {
    if (!list || (list.length && !list[0]!.isConnected) || (list.length && !list[list.length - 1]!.isConnected)) list = Array.prototype.slice.call(el.querySelectorAll(rowSel)) as HTMLElement[];
    return list;
  };
  const find = (id: string): HTMLElement | null => {
    for (const r of rowsNow()) if (rowId(r) === id) return r.isConnected ? r : null;
    return null;
  };
  const port: Port = {
    read: () => {
      if (!el.isConnected || !(el.clientHeight > 0)) return null;
      const r = el.getBoundingClientRect(), k = scaleOf(r);
      return { top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight, content: content ? content.getBoundingClientRect().height / k : undefined, view: r.height / k - (el.offsetHeight - el.clientHeight), dpr: win.devicePixelRatio || 1 };
    },
    write: (top) => { el.scrollTop = top; },
    now: () => win.performance.now(),
    timer: (ms, fn) => {
      if (ms <= FRAME_MS && win.requestAnimationFrame) { const h = win.requestAnimationFrame(() => fn()); return () => win.cancelAnimationFrame(h); }
      const h = win.setTimeout(fn, ms); return () => win.clearTimeout(h);
    },
    rows: () => {
      const all = rowsNow(); if (!all.length) return [];
      const k = scale(), edge = el.getBoundingClientRect().top + el.clientTop * k;
      // the rows are in document order: the first one whose bottom is below the top edge, by halving
      let lo = 0, hi = all.length;
      while (lo < hi) { const mid = (lo + hi) >> 1; if (all[mid]!.getBoundingClientRect().bottom > edge + 0.5) hi = mid; else lo = mid + 1; }
      const out: RowAt[] = [];
      for (let i = lo; i < all.length && out.length < 4; i++) { const r = all[i]!, id = rowId(r); if (id) out.push({ id, off: (r.getBoundingClientRect().top - edge) / k }); }
      return out;
    },
    box: (id) => {
      const r = find(id); if (!r) return null;
      const k = scale(), b = r.getBoundingClientRect();
      return { off: (b.top - el.getBoundingClientRect().top - el.clientTop * k) / k, h: b.height / k };
    },
    tail: () => tail,
  };
  const setAttr = (s: FollowState) => { el.dataset.follow = s.mode; };
  const f = createFollow(port, { onChange: (s) => { setAttr(s); o.onChange?.(s); } });
  measureTail();
  el.dataset.follow = "following";
  // the browser's own scroll anchoring is off: the module keeps the reader's row itself, the same on every engine
  const hadAnchor = el.style.getPropertyValue("overflow-anchor");
  el.style.setProperty("overflow-anchor", "none");

  const passive = { passive: true } as AddEventListenerOptions;
  const idsOf = (e: TouchEvent, withChanged = false): number[] => {
    const out: number[] = [];
    for (const ts of withChanged ? [e.touches, e.changedTouches] : [e.touches]) if (ts) for (let i = 0; i < ts.length; i++) { const id = ts[i]!.identifier; if (out.indexOf(id) < 0) out.push(id); }
    return out;
  };
  const firstOf = (e: TouchEvent) => (e.changedTouches && e.changedTouches.length ? e.changedTouches[0]! : null);
  const onWheel = (e: WheelEvent) => {
    if (e.defaultPrevented || e.ctrlKey || !e.deltaY || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    if (innerTakes(e.target, el, e.deltaY)) return;
    f.wheel(e.deltaY);
  };
  const onTouchStart = (e: TouchEvent) => {
    const t = firstOf(e); const ids = idsOf(e, true);
    f.touchStart(t ? t.identifier : 0, t ? t.clientY : null, ids.length ? ids : [0], innerTakes(e.target, el, 0));
    watchTarget(e.target);
  };
  // A touch's later events go to the element it started on, also after that element has left the page (a row that
  // was removed under the finger: the typing row, a divider). They no longer bubble to the feed then, and the
  // finger would seem to stay down for ever. So the element itself is listened to until its touch ends, and what
  // it gets once it is outside the feed is handed on.
  const watchTarget = (target: EventTarget | null) => {
    const node = target as Node | null;
    if (!node || typeof node.nodeType !== "number" || node === el) return;
    const stray = () => !el.contains(node);
    const move = (ev: Event) => { if (stray()) onTouchMove(ev as TouchEvent); };
    const end = (ev: Event) => {
      const more = (ev as TouchEvent).targetTouches;
      if (!more || !more.length) { node.removeEventListener("touchmove", move); node.removeEventListener("touchend", end); node.removeEventListener("touchcancel", end); }
      if (stray()) (ev.type === "touchcancel" ? onTouchCancel : onTouchEnd)(ev as TouchEvent);
    };
    node.addEventListener("touchmove", move, passive); node.addEventListener("touchend", end, passive); node.addEventListener("touchcancel", end, passive);
  };
  const onTouchMove = (e: TouchEvent) => { const ids = idsOf(e, true); const cs = e.changedTouches; if (!cs || !cs.length) { f.touchMove(0, null, ids.length ? ids : [0]); return; } for (let i = 0; i < cs.length; i++) f.touchMove(cs[i]!.identifier, cs[i]!.clientY, ids); };
  const onTouchEnd = (e: TouchEvent) => { const ids = idsOf(e); const cs = e.changedTouches; if (!cs || !cs.length) { f.touchEnd(0, ids); return; } for (let i = 0; i < cs.length; i++) f.touchEnd(cs[i]!.identifier, ids); };
  const onTouchCancel = (e: TouchEvent) => { const ids = idsOf(e); const cs = e.changedTouches; if (!cs || !cs.length) { f.touchCancel(0, ids); return; } for (let i = 0; i < cs.length; i++) f.touchCancel(cs[i]!.identifier, ids); };
  let pressed = false;
  const unpress = () => { if (!pressed) return; pressed = false; doc.removeEventListener("pointermove", onPressMove, true); f.pointerUp(); };
  // A release that is never reported (some engines send none after a scrollbar drag) would hold the feed until the
  // lost-contact guard: the next move of a mouse or pen with no button down proves the press over.
  const onPressMove = (e: PointerEvent) => { if (e.pointerType !== "touch" && e.buttons === 0) unpress(); };
  const pressDown = (button: number) => { pressed = true; doc.addEventListener("pointermove", onPressMove, true); f.pointerDown(button); };
  const onPointerDown = (e: PointerEvent) => { if (e.pointerType === "touch") return; if (pressed) { f.pointerDown(e.button); return; } pressDown(e.button); };
  // a plain mousedown where pointer events are not delivered (and synthetic tests)
  const onMouseDown = (e: MouseEvent) => { if (pressed) return; pressDown(e.button); };
  // Touch pointers down anywhere in the document. One that lifts with no other down, none of them having turned
  // into a pan (a pan's pointer is cancelled and its lift comes as a touch end only), proves every finger gone.
  let touchPointers = 0, panned = false;
  const onAnyPointerDown = (e: PointerEvent) => { if (e.pointerType !== "touch") return; if (!touchPointers) panned = false; touchPointers++; };
  const onPointerUp = (e: Event) => {
    const pe = e as PointerEvent;
    if (pe.pointerType === "touch") {
      touchPointers = Math.max(0, touchPointers - 1);
      if (e.type === "pointercancel") panned = true; // the start of panning, not a lift
      else if (!touchPointers && !panned) f.fingersUp();
      return;
    }
    unpress();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    const tn = e.target as Node | null;
    const t = tn && tn.nodeType === 1 ? (tn as Element) : null;
    if (t && t.closest(EDITABLE)) return;
    const k = e.key;
    const dir = k === "ArrowUp" || k === "PageUp" || k === "Home" || (k === " " && e.shiftKey) ? -1 : k === "ArrowDown" || k === "PageDown" || (k === " " && !e.shiftKey) ? 1 : 0;
    if (k === " " && t && t.closest("button, a, summary, [role='button']")) return;
    if (k === "End") { if (!innerTakes(e.target, el, 1)) f.key("end"); return; }
    if (!dir || innerTakes(e.target, el, dir)) return;
    f.key(dir < 0 ? "up" : "down");
  };
  const onScroll = () => { f.scrolled(); o.onScroll?.(); };
  const onBlur = () => f.blur();
  const onHidden = () => { if (doc.visibilityState === "hidden") f.blur(); };
  const onScrollEnd = () => f.scrollEnd();
  const onBeforeMatch = () => f.beforeMatch();
  const onResize = () => { list = null; measureTail(); f.changed(); };
  // An Android keyboard can signal a viewport resize before the WebView lays out the
  // feed. Read the actual box on the next frame. Native insets already size it.
  const viewport = win.visualViewport;
  let cancelViewport: (() => void) | null = null;
  const onViewportResize = () => {
    if (!cancelViewport) cancelViewport = port.timer(FRAME_MS, () => {
      cancelViewport = null;
      onResize();
    });
  };
  el.addEventListener("scroll", onScroll, passive);
  el.addEventListener("wheel", onWheel, passive);
  el.addEventListener("touchstart", onTouchStart, passive);
  el.addEventListener("touchmove", onTouchMove, passive);
  el.addEventListener("touchend", onTouchEnd, passive);
  el.addEventListener("touchcancel", onTouchCancel, passive);
  el.addEventListener("pointerdown", onPointerDown, passive);
  el.addEventListener("mousedown", onMouseDown, passive);
  el.addEventListener("keydown", onKey);
  el.addEventListener("scrollend", onScrollEnd, passive);
  el.addEventListener("beforematch", onBeforeMatch, true);
  doc.addEventListener("pointerdown", onAnyPointerDown, true);
  doc.addEventListener("pointerup", onPointerUp, true);
  doc.addEventListener("pointercancel", onPointerUp, true);
  doc.addEventListener("mouseup", onPointerUp, true);
  doc.addEventListener("visibilitychange", onHidden);
  win.addEventListener("blur", onBlur);
  win.addEventListener("resize", onResize);
  viewport?.addEventListener("resize", onViewportResize);
  // the element's own window's observer; a realm whose window has none (a test's) may still have a global one
  const RO = (win as unknown as { ResizeObserver?: typeof ResizeObserver }).ResizeObserver ?? (typeof ResizeObserver !== "undefined" ? ResizeObserver : undefined);
  const ro = RO ? new RO(onResize) : null;
  if (ro) { ro.observe(el); if (content) ro.observe(content); }

  const changed = f.changed.bind(f);
  return Object.assign(f, {
    changed(c?: { arrived?: readonly string[] | number }) { list = null; changed(c); },
    reduceMotion: () => !!win.matchMedia && win.matchMedia("(prefers-reduced-motion: reduce)").matches,
    detach() {
      f.dispose();
      if (ro) ro.disconnect();
      viewport?.removeEventListener("resize", onViewportResize);
      cancelViewport?.();
      el.removeEventListener("scroll", onScroll); el.removeEventListener("wheel", onWheel);
      el.removeEventListener("touchstart", onTouchStart); el.removeEventListener("touchmove", onTouchMove);
      el.removeEventListener("touchend", onTouchEnd); el.removeEventListener("touchcancel", onTouchCancel);
      el.removeEventListener("pointerdown", onPointerDown); el.removeEventListener("mousedown", onMouseDown);
      el.removeEventListener("keydown", onKey); el.removeEventListener("scrollend", onScrollEnd);
      el.removeEventListener("beforematch", onBeforeMatch, true);
      doc.removeEventListener("pointerup", onPointerUp, true); doc.removeEventListener("pointercancel", onPointerUp, true);
      doc.removeEventListener("mouseup", onPointerUp, true); doc.removeEventListener("visibilitychange", onHidden);
      doc.removeEventListener("pointermove", onPressMove, true); doc.removeEventListener("pointerdown", onAnyPointerDown, true);
      win.removeEventListener("blur", onBlur); win.removeEventListener("resize", onResize);
      if (hadAnchor) el.style.setProperty("overflow-anchor", hadAnchor); else el.style.removeProperty("overflow-anchor");
      delete el.dataset.follow;
    },
  });
}
