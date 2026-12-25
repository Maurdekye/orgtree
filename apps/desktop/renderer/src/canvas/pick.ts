// canvas/pick.ts: what a searchable picker lists (the decision; pickfield.tsx draws it).
//
// USER 2026-12-04 13:01Z (4.9.0-alpha.1), on a plain dropdown of every agent of a large org: "these dropdowns get
// super unwieldly to work with when there are many agents, make it a "searchable" custom dropdwon component that
// works somewhat like the @ mention list: show only the top 10 most relevant entries, and allow typing to filter it
// down. do this for all locations in the app where an agent may be selected." 13:34Z, on the contact list of the
// new-thread form: "same rework for this contact selection menu".
//
// PURE: no React and no DOM, so tests/pick.test.tsx runs it in Node.

/** One thing a picker offers. */
export interface PickOption {
  /** what picking it gives the caller: an agent's or project's name, a contact's address, a caller's own key */
  id: string
  /** what the row shows; the id when absent */
  label?: string
  /** a second, dimmer word on the row's right (a contact's name beside its address, "project") */
  hint?: string
  /** how the row's mark is drawn: an agent's tier chip, a project's, a contact's picture, a feed's
   *  hexagon; none for a plain entry */
  kind?: 'agent' | 'project' | 'net' | 'feed' | 'plain'
  /** an agent's tier, for its chip */
  tier?: string | null
  /** when it was last active or used (ms): the more recent, the more relevant. Unknown: 0 */
  at?: number
  /** an entry of the caller's own that is no agent, project or contact ("no binder (the org mailbox)"): it leads
   *  the list while nothing is typed, whatever the others' recency (review 2026-12-04, @threads-neon: ten active
   *  nodes pushed it out of sight) */
  pin?: boolean
  /** listed, and not to be picked (a recipient that is gone): the mouse and Enter leave it */
  disabled?: boolean
  /** the row's hover text and its name for a screen reader, when the caller has more to say than the label */
  title?: string
  ariaLabel?: string
}

/** How many entries a picker lists at once (the user's "top 10"). */
export const PICK_MAX = 10

// a contact is also found by its full form (`@net:<address>`), which is what a hub address field may hold
const text = (o: PickOption): string => `${o.label ?? ''} ${o.id} ${o.hint ?? ''}${o.kind === 'net' ? ' net' : ''}`.toLowerCase()
const words = (query: string): string[] => query.toLowerCase().split(/[-_./\s@:]+/).filter(Boolean)

/** The entries a picker shows for what was typed, most relevant first, at most `max`; `more` is how many others
 *  match and are not shown (typing narrows them down).
 *
 *  - Nothing typed: everything matches. The most recently active come first, then the caller's own order.
 *  - Typed words (split at spaces and `-_./@:`) must ALL be found in the entry's label, id or hint, as the @ list
 *    matches. An entry whose label or id BEGINS with what was typed (a leading `@` or `@net:` aside) comes before
 *    one that only contains it; within each, the most recently active first, then the caller's order. */
export function pickMatches(options: readonly PickOption[], query: string, max: number = PICK_MAX): { shown: PickOption[]; more: number } {
  const q = query.trim().toLowerCase(), need = words(q)
  // what a name is compared with for "begins with": the text without the mark of its full form, so `@net:alex.3f`
  // and `@scout` lead to the same entry first as `alex.3f` and `scout` do (review 2026-12-04, @threads-astra: the
  // qualified form of an address dropped its own contact out of the first ten)
  const bare = q.replace(/^@?(net:)?/, '')
  const hits: { o: PickOption; begins: boolean; at: number; i: number }[] = []
  options.forEach((o, i) => {
    const hay = text(o)
    if (!need.every((w) => hay.includes(w))) return
    const begins = !!bare && ((o.label ?? o.id).toLowerCase().startsWith(bare) || o.id.toLowerCase().startsWith(bare))
    hits.push({ o, begins, at: o.at ?? 0, i })
  })
  const pinned = (o: PickOption): number => (!q && o.pin ? 1 : 0)
  hits.sort((a, b) => pinned(b.o) - pinned(a.o) || Number(b.begins) - Number(a.begins) || b.at - a.at || a.i - b.i)
  return { shown: hits.slice(0, Math.max(0, max)).map((h) => h.o), more: Math.max(0, hits.length - Math.max(0, max)) }
}

/** The entry the keyboard is on after an arrow key: it stops at the ends (the list is short, and wrapping would
 *  jump over what was just read). `count` 0: none. */
export function pickStep(active: number, key: 'ArrowDown' | 'ArrowUp', count: number): number {
  if (count <= 0) return -1
  if (active < 0) return key === 'ArrowDown' ? 0 : count - 1
  return key === 'ArrowDown' ? Math.min(count - 1, active + 1) : Math.max(0, active - 1)
}

/** The line under a full list: how many more there are. Empty when all are shown. */
export const pickMoreLine = (more: number): string => more > 0 ? `${more} more: type to narrow` : ''
