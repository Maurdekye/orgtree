// A box of live text inside a desk row that follows its own tail: live shell output (shelloutput.tsx) and live
// thinking (canvas/desk.tsx). USER 2026-12-08 mf364dac5fa5f, decision 3 of the approved feed-scroll design: "Live
// boxes inside the desk follow their own tail. This means live shell output and live thinking". ORGTREE ONLY, like
// surfacefeed.ts: followbottom.ts and usefollowbottom.ts beside it are shared with Hubchat byte for byte.
//
// Both boxes are capped (220 and 320 px) and scroll inside. Until now neither followed: once its text was taller
// than the cap the newest lines were under its own fold, while the desk around it stood at its newest row. Now each
// one is a follow-bottom feed of its own, on the module every feed shares:
//  - the capped box is the scroller (it keeps its classes and its cap), one wrapper around its text is the content
//    the module measures and watches, and nothing else writes the box's scrollTop;
//  - it opens at its newest line and follows it. A scroll up inside it lets go at once, as in every feed, and it
//    follows again when the reader scrolls back down to its end or presses its pill;
//  - the pill is the transcript family's (.jumpbottom), under the one rule of every feed: it shows while the reader
//    reads and the end is further than the blank padding. It floats in a frame around the box (.live-tail), a
//    sibling of the scroller, so that showing it adds no line and no scroll height;
//  - a wheel, a finger or a key inside the box is the box's own for as long as it can still scroll that way; the
//    desk around it sees it only once the box is at its edge (the module's rule for a scroller inside a feed);
//  - LIVE INSTANCES ONLY. What takes a box's place when its stream ends (a shell's final result, a finished
//    thought opened from its line) is a plain scrolling box that stays where the reader leaves it.
// The text of both is a tail the engine and the store cut at its head (32 KiB of output, 2,000 characters of
// thinking), and it is drawn as one piece: it has no rows, so a reader's place in it is its scroll position. Text
// cut at the head moves what they read; that is the stream's own doing and was so before.
import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { useSurfaceFeed } from './surfacefeed'

export interface LiveTail {
  /** Refs for the capped box that scrolls and for the one wrapper around its text. */
  scroller: (el: HTMLElement | null) => void
  content: (el: HTMLElement | null) => void
  /** The jump pill while it shows, else null: a sibling of the scroller inside a `.live-tail` frame. */
  pill: ReactNode
}

/** `identity`: the stream (a new one is a new feed, following from its start). `text`: what it shows now. */
export function useLiveTail(identity: string, text: string): LiveTail {
  const feed = useSurfaceFeed({ identity })
  const { open, changed, follow } = feed
  const placed = useRef<string | null>(null)
  // After the commit, before paint, and after the feed's own binding (its layout effect is declared first): the
  // first text of a stream is the feed's first placement, at its newest line; every later text is a change.
  useLayoutEffect(() => {
    if (placed.current === identity) changed()
    else { placed.current = identity; open() }
  }, [identity, text, open, changed])
  return {
    scroller: feed.scroller, content: feed.content,
    pill: feed.showJump ? <button className="jumpbottom" onClick={() => follow()} title="jump to the newest line">↓ jump to bottom</button> : null,
  }
}
