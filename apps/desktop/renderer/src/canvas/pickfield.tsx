// canvas/pickfield.tsx: THE searchable picker, wherever an agent, a project or a contact is chosen from a list.
//
// USER 2026-12-04 13:01Z (4.9.0-alpha.1): "these dropdowns get super unwieldly to work with when there are many
// agents, make it a "searchable" custom dropdwon component that works somewhat like the @ mention list: show only
// the top 10 most relevant entries, and allow typing to filter it down. do this for all locations in the app where
// an agent may be selected." 13:34Z: "same rework for this contact selection menu".
//
// It IS the @ list to look at: the same panel and rows (styles.css `.agent-mentions`, `.agent-mention-item`), an
// agent by its tier chip, a project by its mark, a contact by its picture. What it lists is decided in pick.ts.
//
// Two shapes, one list:
//   - a CHOICE (no `free`): a button that names what is chosen (or what picking does); opened, it is a search box.
//   - FREE text (`free`): a text field whose own text is the value, with the list as suggestions (a hub address may
//     always be typed in full).
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { KeyboardEvent as ReactKeyboardEvent, ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { keepMentionItemInView } from './agentmentions'
import { TierChip } from './identity'
import { useEsc } from './shared'
import { NetMark, netMention } from './netmentions'
import { FeedHex, feedInitials } from './feedmarks'
import { PICK_MAX, pickMatches, pickMoreLine, pickStep } from './pick'
import type { PickOption } from './pick'

export interface PickFieldProps {
  /** the control's name (aria-label), and what a choice's button says while nothing is chosen */
  label: string
  options: readonly PickOption[]
  /** an entry was picked; the "nothing" entry gives `{ id: '' }` */
  onPick: (o: PickOption) => void
  /** a choice: the id that is chosen now (its row is marked and the button names it) */
  value?: string | null
  /** a choice: the words of an entry that chooses nothing ("no binder"), listed first while nothing is typed */
  none?: string
  /** free text: the field's own text is the value, and the list suggests */
  free?: { text: string; onText: (text: string) => void; placeholder?: string }
  disabled?: boolean
  title?: string
  className?: string
  /** a choice: what its button says while nothing is chosen, when that is not the control's name */
  placeholder?: string
  /** a choice: more about what is chosen, for a screen reader (the button's `aria-description`) */
  describe?: string
  /** free text: what the field holds is hidden in streamer mode as this kind of thing (`external`: a contact's
   *  address), also while no contact is listed; default: `external` when the list has a contact */
  streamerField?: 'external'
  /** how an entry is drawn in its row and on the button, when the caller has its own drawing of it (the docket
   *  draws a recipient as every agent name is drawn); default: its mark and its label */
  renderOption?: (o: PickOption) => ReactNode
  /** more attributes for an entry's row and for the button's name of it (an agent's hover card and menu) */
  optionProps?: (o: PickOption) => Record<string, unknown>
}

/** How an entry's row is marked: as the @ list marks the same thing. */
function PickMark({ o }: { o: PickOption }): ReactNode {
  if (o.kind === 'project') return <TierChip tier="project" agentName={o.id} />
  if (o.kind === 'agent') return <TierChip tier={o.tier} />
  if (o.kind === 'net') return <span className="mention-net-mark" aria-hidden="true"><NetMark info={netMention(o.id.startsWith('@') ? o.id : '@net:' + o.id)} /></span>
  if (o.kind === 'feed') return <span className="mention-feed-mark"><FeedHex initials={feedInitials(o.label, o.id)} /></span>
  return null
}

// ten entries, the one that chooses nothing and the "N more" line fit without scrolling (measured 363 px)
const LIST_MAX_H = 380, GAP = 4

/** Where the list goes: under its field, or over it when there is more room there. */
function placeList(field: DOMRect, view: { width: number; height: number }): { left: number; minWidth: number; maxHeight: number; top?: number; bottom?: number } {
  const below = view.height - field.bottom - GAP - 8, above = field.top - GAP - 8
  const under = below >= Math.min(LIST_MAX_H, 180) || below >= above
  const left = Math.max(8, Math.min(field.left, view.width - 8 - Math.max(field.width, 200)))
  return under
    ? { left, minWidth: field.width, maxHeight: Math.max(80, Math.min(LIST_MAX_H, below)), top: field.bottom + GAP }
    : { left, minWidth: field.width, maxHeight: Math.max(80, Math.min(LIST_MAX_H, above)), bottom: view.height - field.top + GAP }
}

export function PickField({ label, options, onPick, value, none, free, disabled, title, className, placeholder, describe, renderOption, optionProps, streamerField }: PickFieldProps) {
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(free ? -1 : 0)
  const [at, setAt] = useState<ReturnType<typeof placeList> | null>(null)
  // a choice's search box is as wide as the button it replaces, so what stands beside it does not move
  const [width, setWidth] = useState<number | null>(null)
  const wrap = useRef<HTMLSpanElement | null>(null)
  const input = useRef<HTMLInputElement | null>(null)
  const listEl = useRef<HTMLDivElement | null>(null)
  const trigger = useRef<HTMLButtonElement | null>(null)
  // the keyboard closed a choice (Enter picked, Escape cancelled): its button takes the keyboard back, so the next
  // key is not the page's (review 2026-12-04, @threads-astra). Tab and the mouse go where they were going.
  const refocus = useRef(false)
  // the arrow keys moved the mark: the list follows it (the mouse never scrolls the list under itself)
  const keyMoved = useRef(false)
  const typed = free ? free.text : query
  const { shown, more } = pickMatches(options, typed, PICK_MAX)
  // the entry that chooses nothing leads the list while nothing is typed
  const rows: PickOption[] = none && !free && !typed.trim() ? [{ id: '', label: none, kind: 'plain' }, ...shown] : shown
  const chosen = value ? options.find((o) => o.id === value) ?? { id: value } : null
  const on = Math.min(active, rows.length - 1)
  // a free-text field over contacts holds a contact's address
  // (or says so itself: with no contact listed yet, a typed address is one all the same, OT-A3-3b)
  const outside = !!free && (streamerField === 'external' || options.some((o) => o.kind === 'net'))

  const shut = () => { setOpen(false); setQuery(''); setActive(free ? -1 : 0) }
  // ESCAPE CLOSES THE LIST, NOT THE WINDOW AROUND IT. The windows listen for Escape on their document in the
  // capture phase (shared.ts `useEsc`), before this field's own key handler: the open list takes its place on that
  // stack, as a context menu does (review 2026-12-04, @threads-neon OT-A3-1: in a centred window Escape closed the
  // whole org mailbox through the open list).
  useEsc(() => { if (!free) refocus.current = true; shut() }, open, wrap.current?.ownerDocument)
  // A choice opens: its button is measured FIRST, while it is still there (the search box replaces it in the same
  // render, so an effect on `open` found no button: OT-A3-7b, the box was 170 px and moved what stood beside it).
  const openChoice = () => {
    const w = trigger.current?.getBoundingClientRect().width ?? 0
    setWidth(w > 0 ? Math.max(110, Math.round(w)) : null)
    setOpen(true)
  }
  const pick = (o: PickOption) => {
    if (o.disabled) return
    if (free) free.onText(o.id)
    onPick(o)
    shut()
  }
  // the list follows its field: placed when it opens and whenever the page scrolls or the window changes size
  useLayoutEffect(() => {
    if (!open) { setAt(null); return }
    const el = wrap.current, win = el?.ownerDocument?.defaultView
    if (!el || !win) return
    const place = () => setAt(placeList(el.getBoundingClientRect(), { width: win.innerWidth, height: win.innerHeight }))
    place()
    win.addEventListener('resize', place)
    win.addEventListener('scroll', place, true)
    return () => { win.removeEventListener('resize', place); win.removeEventListener('scroll', place, true) }
  }, [open])
  // The list is as wide as its longest entry, which is known only once it is drawn: one that would pass the
  // window's right edge is moved left to fit (review 2026-12-04, @threads-neon OT-A3-4: 17 px were cut off).
  useLayoutEffect(() => {
    const el = listEl.current, win = el?.ownerDocument?.defaultView
    if (!el || !win || !at) return
    const r = el.getBoundingClientRect()
    if (r.width > 0 && r.right > win.innerWidth - 8) {
      const left = Math.max(8, win.innerWidth - 8 - r.width)
      if (Math.abs(left - at.left) > 0.5) setAt({ ...at, left })
    }
  })
  // The marked entry stays in view as the arrow keys move it, as in the @ list (review 2026-12-04,
  // @threads-astra: in a list shorter than its entries the mark went out of sight).
  useLayoutEffect(() => {
    if (!keyMoved.current) return
    keyMoved.current = false
    const el = listEl.current
    if (!el) return
    const item = el.querySelector<HTMLElement>('.agent-mention-item.active')
    keepMentionItemInView(el, item)
    // the "N more" line stays at the list's lower edge while it scrolls (styles.css `.pick-more`, sticky): the
    // marked entry stays above it (OT-A3-4b: the line covered the entry the arrow keys had reached)
    const foot = el.querySelector<HTMLElement>('.pick-more')?.offsetHeight ?? 0
    if (item && foot > 0 && el.clientHeight > 0 && item.offsetTop + item.offsetHeight > el.scrollTop + el.clientHeight - foot) {
      el.scrollTop = item.offsetTop + item.offsetHeight - el.clientHeight + foot
    }
  })
  // while an entry's menu has the keyboard the field's blur does not close the list: a press outside the field,
  // the list and that menu does
  useEffect(() => {
    if (!open) return
    const doc = wrap.current?.ownerDocument
    if (!doc) return
    const away = (e: MouseEvent) => {
      const to = e.target as Node | null
      if (!to || wrap.current?.contains(to) || listEl.current?.contains(to) || (to as Element).closest?.('.ctxmenu')) return
      shut()
    }
    doc.addEventListener('mousedown', away, true)
    return () => doc.removeEventListener('mousedown', away, true)
  }, [open])
  // a choice's search box takes the keyboard as it opens, and its button takes it back when the keyboard closed it
  useEffect(() => {
    if (free) return
    if (open) input.current?.focus()
    else if (refocus.current) { refocus.current = false; trigger.current?.focus() }
  }, [open, free])

  const onKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      if (!open) { setOpen(true); return }
      keyMoved.current = true
      setActive(pickStep(on, e.key, rows.length))
    } else if (e.key === 'Enter') {
      // free text with nothing marked: Enter is the form's (what was typed is the value)
      const o = open ? rows[on] : undefined
      if (!o) { if (!free) e.preventDefault(); return }
      e.preventDefault()
      refocus.current = true
      pick(o)
    } else if (e.key === 'Escape') {
      if (!open) return
      // the list closes; the window around it stays
      e.preventDefault()
      e.stopPropagation()
      refocus.current = true
      shut()
    } else if (e.key === 'Tab') shut()
  }

  const body = wrap.current?.ownerDocument?.body ?? (typeof document !== 'undefined' ? document.body : null)
  const list = open && at && body && (rows.length > 0 || !free)
    ? createPortal(
        <div ref={listEl} className="agent-mentions pick-list" role="listbox" aria-label={label}
          // a press on the list's own scrollbar or on its "N more" line is not a press elsewhere: the field keeps
          // the keyboard and the list stays (OT-A3-5: it closed)
          onMouseDown={(e) => e.preventDefault()}
          // above every window and under a context menu (contextmenu.tsx, 1600): an entry's own menu shows over it
          style={{ position: 'fixed', zIndex: 1500, left: at.left, minWidth: at.minWidth, maxHeight: at.maxHeight, ...(at.top !== undefined ? { top: at.top } : { bottom: at.bottom }) }}>
          {rows.map((o, i) => (
            <button key={o.kind === 'plain' && !o.id ? ' none' : `${o.kind ?? ''}:${o.id}`} type="button" role="option"
              aria-selected={i === on} aria-disabled={o.disabled ? true : undefined} aria-label={o.ariaLabel}
              data-value={o.id}
              data-streamer-field={o.kind === 'net' ? 'external' : undefined}
              title={o.title ?? (o.kind === 'net' ? o.id : undefined)}
              {...(o.id && optionProps ? optionProps(o) : {})}
              className={'agent-mention-item' + (i === on ? ' active on' : '') + (value && o.id === value ? ' pick-chosen' : '') + (o.id ? '' : ' pick-none') + (o.disabled ? ' pick-disabled' : '')}
              // the LEFT button DOWN picks, so the field never loses the keyboard to the list; the right button is
              // the entry's own menu
              onMouseDown={(e) => { e.preventDefault(); e.stopPropagation(); if (e.button === 0) pick(o) }}
              onMouseEnter={() => setActive(i)}>
              {renderOption && o.id ? renderOption(o) : <><PickMark o={o} /><span className="agent-mention-name">{o.label ?? o.id}</span></>}
              {o.hint && <span className="pick-hint">{o.hint}</span>}
            </button>
          ))}
          {rows.length === 0 && <div className="pick-empty" role="status">Nothing matches</div>}
          {more > 0 && <div className="pick-more" role="status">{pickMoreLine(more)}</div>}
        </div>,
        body,
      )
    : null

  const box = (
    <input ref={input} className="pick-input" role="combobox" aria-label={label} aria-expanded={open} aria-autocomplete="list"
      autoComplete="off" spellCheck={false} disabled={disabled} title={title}
      // streamer mode hides a contact's address in the field as it does in the list and on every chip (OT-A3-3)
      data-streamer-field={outside ? 'external' : undefined}
      style={!free && width ? { width } : undefined}
      placeholder={free ? free.placeholder : 'Search…'} value={typed}
      onChange={(e) => {
        if (free) free.onText(e.target.value); else setQuery(e.target.value)
        setOpen(true)
        setActive(free ? -1 : 0)
      }}
      onFocus={() => { if (free) setOpen(true) }}
      onMouseDown={() => { if (free && !open) setOpen(true) }}
      // leaving the field closes the list, except into an entry's own menu (a right-click on a row): the list
      // stays under that menu, and a press anywhere else closes it (the effect above)
      onBlur={(e) => { if (!(e.relatedTarget as Element | null)?.closest?.('.ctxmenu')) shut() }}
      onKeyDown={onKeyDown} />
  )
  return (
    <span ref={wrap} data-value={free ? undefined : value ?? undefined} className={'pick-field' + (free ? ' free' : '') + (open ? ' open' : '') + (className ? ' ' + className : '')}>
      {free || open ? box : (
        <button ref={trigger} type="button" className="pick-trigger" aria-label={label} aria-haspopup="listbox" aria-expanded={false}
          aria-description={describe}
          data-streamer-field={chosen?.kind === 'net' ? 'external' : undefined}
          disabled={disabled} title={title} onClick={openChoice}
          onKeyDown={(e) => { if (e.key === 'ArrowDown') { e.preventDefault(); openChoice() } }}>
          {chosen ? (renderOption
              ? <span className="pick-trigger-name" {...(optionProps ? optionProps(chosen) : {})}>{renderOption(chosen)}</span>
              : <><PickMark o={chosen} /><span className="pick-trigger-name">{chosen.label ?? chosen.id}</span></>)
            : <span className="pick-trigger-name">{placeholder ?? (value === undefined ? label : none ?? label)}</span>}
          <span className="pick-caret" aria-hidden="true">▾</span>
        </button>
      )}
      {list}
    </span>
  )
}
