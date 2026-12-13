// canvas/asks.tsx — the unified ask system (F-04 questions + F-05 credit
// counter-offers, user-ruled 2026-08-04). An ask is a card that renders in
// TWO places at once — the asking agent's desk and the user's inbox (as its
// own mail row) — and is answered from whichever the user reaches first.
// Answering (or any other mail waking the agent) nulls it EVERYWHERE.
//
// The form mimics Claude Code's own AskUserQuestion surface (user ruling,
// 2026-08-04, from a side-by-side): a header chip with a ✕, the question in
// bold, option ROWS (radio / checkbox) with a bold label and a dim
// description, an "Other" row that opens free text, and a submit bar.
// The credit request wears the same form family — header chip, ✕ = deny,
// the drag bar as its body.
//
// The answer itself travels as ordinary user mail (it is what drives the
// agent's next turn). The one thing shown before the server answers is the
// submit itself (user point 31, 2026-09-29): the card leaves every view on the
// click, and the agent's chat queues the "Request resolved" entry at once.
// Both live in ../asksubmitted, and a failed submit brings the card back
// with its error and the user's choices.

import { useEffect, useId, useRef, useState } from 'react'
import type { KeyboardEvent, MouseEvent, ReactNode } from 'react'
import type { AskInfo, AskQuestion, AskTab, ToastFn, TreeNode, TreePayload } from '../types'
import type { Section } from '../generated/events'
import { answerAsk, creditDecide, fileBase, resolveBatch } from '../api'
import { askFailure, askHidden, askRestored, clearAskRestored, submitAsk, useSubmittedAsks } from '../asksubmitted'
import { askFold, askSignature, firstLine, foldAsk, unfoldAsk, useAskFoldVersion } from './askfold'
import { CreditBar } from './cards'
import { creditSegments } from './creditsegments'
import { AnsweredCard, CreditCard, ScopeCard, miniFromAskInfo } from '../events/answered'
import { CloseIcon, ExpandMoreIcon, WarnIcon } from '../icons'
import { isMobile } from '../mobile'
import { useComposerEnter } from '../enterkey'
import { useQuestionVisibility } from '../notification-visibility'
import { ElicitationAsk } from './elicitation'
import { RefMdBody } from './refmd'
import { RefChip, resolveRef } from './reflinks'
import type { RefRoutes } from './reflinks'
import { inlineMd, md, orgPxc } from './shared'
import { useOtherPerson } from '../people'
import { settledOf, settledSentence } from '../saveconflict'
import { fmtHm } from '../timefmt'

/** Each card owns its inputs, so a deterministic id keeps the visible label
 * associated with the active tab without depending on payload text. */
const freeResponseId = (tab: number) => `ask-free-response-${tab}`

const OTHER = '\0other'          // sentinel — no label can collide with it

/** The reference wiring of the surface showing the card. Question text and
 *  option descriptions render like chat (USER 2026-10-28 m5952056229d3: "also
 *  allow question bodies to have formstted msrkdown, latex, and mentionnlinks
 *  embedded"): md() for Markdown and LaTeX, then mention chips judged against
 *  this world. Without it, as without a world anywhere, mentions stay as
 *  written. A missing `onOpen` draws the chips inert. */
export type AskRefs = Partial<RefRoutes> | null

/** A credit / scope request's reason: the same pipeline as the question text. */
function AskReason({ text, base, refs }: { text: string; base: string; refs?: AskRefs }) {
  return <RefMdBody className="ask-q dim md" html={md(text, base)} world={refs?.world} onOpen={refs?.onOpen} />
}

/** A question's text: the transcript's renderer, with the surface's chips. */
function QuestionBody({ text, base, refs }: { text: string; base: string; refs?: AskRefs }) {
  return <RefMdBody className="ask-q md" html={md(text, base)}
    world={refs?.world} onOpen={refs?.onOpen} />
}

/** One option of a question.
 *
 *  The row used to be one button. The shared chip pass builds no control
 *  inside a button ("a control inside a link is two destinations in one
 *  target", refmd.tsx), so a description's mentions never became chips. The
 *  row is now a container that still picks on any click; its real control is
 *  the pick button holding the label, and the description sits beside that
 *  button, where its chips are controls of their own. A chip's click stops at
 *  the description, so it opens its reference without picking the option.
 *
 *  Labels stay plain text, exactly as the answered card prints them
 *  (ask-cards glossary: "Option labels stay plain"; audit #40); like the
 *  answered card's, they get no chips.
 *  Descriptions keep the shared renderer, as before.
 *  styles.css keeps the row's look: the pick button is unstyled, and the
 *  focus ring and the busy fade belong to the row, as they did. */
function OptionRow({ label, description, on, multi, busy, onPick, base, refs }: {
  label: string; description?: string; on: boolean; multi?: boolean; busy: boolean
  onPick: () => void; base: string; refs?: AskRefs
}) {
  const describedBy = useId()
  return <div className={'ask-row' + (on ? ' on' : '')} aria-disabled={busy || undefined}
    onClick={() => { if (!busy) onPick() }}>
    <span className={'ask-dot' + (multi ? ' sqr' : '') + (on ? ' on' : '')} />
    <span className="ask-row-body">
      <button type="button" className="ask-row-pick" disabled={busy} aria-pressed={on}
        aria-describedby={description ? describedBy : undefined}
        onClick={(e) => { e.stopPropagation(); onPick() }}>
        <b className="ask-option-label">{label}</b>
      </button>
      {description && <RefMdBody id={describedBy} el="span" className="dim ask-option-description"
        html={inlineMd(description, base)} world={refs?.world} onOpen={refs?.onOpen} />}
    </span>
  </div>
}

/** ctrl+enter (⌘+enter on mac) — submits the card the user is working in.
 *  Live cards carry tabIndex=-1, so any click inside (an option row, the
 *  bar, the Other input) parks focus in the card and the keydown bubbles to
 *  its root; preventDefault also stops a focused row button from
 *  click-toggling on the same Enter. */
const isSubmitKey = (e: KeyboardEvent): boolean =>
  !e.defaultPrevented && e.key === 'Enter' && (e.ctrlKey || e.metaKey)
    && !e.shiftKey && !e.altKey && !e.repeat && !e.nativeEvent.isComposing
    && e.nativeEvent.keyCode !== 229
    && (e.target as HTMLElement).tagName !== 'TEXTAREA'

/** A request card's fold (USER 2026-10-29 mece9d7b275c2: "add collapsible
 *  request cards"; canvas/askfold.ts keeps it): one state per request, shared
 *  by every surface that draws the card. Folded, the card keeps its header
 *  and one line, and its body (every answer control) is hidden but mounted,
 *  so drafts stay. `changed` says the card was amended after it was folded. */
interface CardFold { folded: boolean; changed: boolean; bodyId: string; toggle: () => void }

function useCardFold(slug: string, ask: AskInfo): CardFold {
  useAskFoldVersion()
  const bodyId = useId()
  const id = String(ask.id)
  const fold = askFold(slug, id)
  const signature = askSignature(ask)
  return { folded: !!fold, changed: !!fold && fold.s !== signature, bodyId,
    toggle: () => { if (askFold(slug, id)) unfoldAsk(slug, id); else foldAsk(slug, id, signature) } }
}

/** The fold control: a real button, so the keyboard reaches and works it, and
 *  it names the region it shows and hides. Its chevron points down while the
 *  card is open and turns to point right when it is folded. */
function FoldButton({ fold }: { fold: CardFold }) {
  const what = fold.folded ? 'Expand this request' : 'Collapse this request'
  return <button type="button" className={'ask-fold' + (fold.folded ? ' folded' : '')}
    aria-expanded={!fold.folded} aria-controls={fold.bodyId} aria-label={what} title={what}
    onClick={(e) => { e.stopPropagation(); fold.toggle() }}>
    <ExpandMoreIcon fontSize="inherit" />
  </button>
}

/** The whole header row folds and unfolds the card. The controls inside it
 *  (the fold button, the ✕, a ticket chip) keep their own clicks, and a click
 *  that ends a text selection in the row selects instead of folding. */
const foldRow = (fold: CardFold) => (e: MouseEvent<HTMLElement>) => {
  const control = (e.target as Element).closest('button, a, input, select, textarea, [role="button"]')
  if (control && e.currentTarget.contains(control)) return
  const selection = e.currentTarget.ownerDocument.getSelection?.()
  if (selection && !selection.isCollapsed && e.currentTarget.contains(selection.anchorNode)) return
  fold.toggle()
}

/** What a folded card's one line says: the question's first line (inline
 *  Markdown and math, its mentions as clickable chips) or the names of its tabs. */
type FoldText = { md: string } | { text: string }

/** Every distinct docket item id linked by this request or its tabs. */
const askWorkItems = (ask: AskInfo): string[] => {
  const out = new Set<string>(ask.work_items ?? [])
  for (const t of ask.tabs ?? []) if (t.work_item) out.add(t.work_item)
  for (const q of ask.questions ?? []) if (q.work_item) out.add(q.work_item)
  return [...out]
}

/** The docket item id linked to one tab or question of a request. */
const tabWorkItem = (
  ask: AskInfo,
  item: { work_item?: string } | undefined,
  index: number,
  total: number,
): string | undefined =>
  item?.work_item ?? ask.tabs?.[index]?.work_item ?? ask.questions?.[index]?.work_item
    ?? (total === 1 ? ask.work_items?.[0] : undefined)

/** A question's header chip (when not already in the header or tab strip) and
 *  linked ticket chip above its body on an unfolded request card. */
function QuestionTicket({ header, workItem, slug, refs }: {
  header?: string; workItem?: string; slug: string; refs?: AskRefs
}) {
  if (!workItem) return null
  const world = refs?.world ?? { org: slug }
  return <div className="ask-q-head">
    {header && <span className="answered-chip">{header}</span>}
    <RefChip r={resolveRef({ kind: 'item', org: slug, id: workItem }, world)} onOpen={refs?.onOpen} />
  </div>
}

/** The one line a folded card keeps after who asks: its text (the question's
 *  first line or the names of its tabs), then the tickets its tabs name as
 *  mention chips. */
function FoldLine({ ask, slug, refs, text }: { ask: AskInfo; slug: string; refs?: AskRefs; text: FoldText }) {
  const world = refs?.world ?? { org: slug }
  return <span className="ask-fold-line">
    {'md' in text
      ? <RefMdBody el="span" className="ask-fold-text" html={inlineMd(text.md, fileBase(slug, ask.node))}
          world={refs?.world} onOpen={refs?.onOpen} />
      : <span className="ask-fold-text">{text.text}</span>}
    {askWorkItems(ask).map((id) => <RefChip key={id}
      r={resolveRef({ kind: 'item', org: slug, id }, world)} onOpen={refs?.onOpen} />)}
  </span>
}

/** a folded card that was amended after it was folded */
const FoldChanged = () => <span className="ask-fold-changed"
  title="This request changed after you collapsed it: expand it to see">changed</span>

/** a folded card's text for these questions: one question's first line, or
 *  the names of several */
const questionsText = (qs: { question?: string; header?: string }[]): FoldText =>
  qs.length > 1 ? { text: qs.map((q, i) => q.header || `Q${i + 1}`).join(' · ') }
    : { md: firstLine(qs[0]?.question) }

/** a batch tab's name, on its strip and on its folded card's line */
const tabName = (x: AskTab, i: number): string =>
  x.kind === 'question' ? (x.header || `Q${i + 1}`)
    : x.kind === 'credits' ? 'credits'
    : x.item?.kind === 'dir' ? 'folder'
    : x.item?.kind === 'tool' ? `tool: ${x.item.tool ?? ''}`
    : x.item?.kind === 'mcp' ? 'mcp'
    : 'mode'

/** WHY THE CREDIT STEPPER IS AT ITS END. Both bounds are real rules with real
 *  numbers, and a dead button shows neither: the floor is what the asking
 *  agent has already handed down to its own reports (grant − free), which
 *  cannot be taken back from this card, and the ceiling is the org's
 *  "top-level grant cap" — the setting's own words — which the stepper honours
 *  wherever the asking node sits. One pair of helpers serves both credit
 *  cards, so the two cannot drift into describing the same rule differently.
 *  Each returns undefined while the button is live: a title on an enabled
 *  control would be a tooltip explaining a limit the user has not hit. */
export const stepDownWhy = (g: number, committed: number): string | undefined => {
  if (g > committed) return undefined
  return committed > 0
    ? `${committed} credit${committed === 1 ? ' is' : 's are'} already committed `
      + "to this agent's own reports — take those back first to offer less"
    : 'a grant cannot go below zero'
}

export const stepUpWhy = (g: number, maxTop?: number): string | undefined =>
  (maxTop != null && g >= maxTop
    ? `the offer stops at this org's top-level grant cap of ${maxTop}`
    : undefined)

/** How a request is laid out. `card` is the one card with a tab strip, as on
 *  a desk and in the classic mailbox. `messages` is the chat's form (4.7.0,
 *  USER 2026-11-22 m1454e651500e, ruling 4: requests "should function like
 *  normal questions, be styled like hubchat questions (one 'message' per
 *  tab, each request may have a free response section, etc.)"): every tab is
 *  its own bubble, all of them on screen, under ONE submit. The drafts, the
 *  decided rule, the keys and the submit are the same code either way. */
export type AskLayout = 'card' | 'messages'

/** A request that has no tabs of its own (an older single form, a permission
 *  prompt, a resolved card) in the chat's form: the card inside one bubble. */
const asMessage = (layout: AskLayout, card: ReactNode): ReactNode =>
  layout === 'messages' ? <div className="ask-messages"><div className="ask-message whole">{card}</div></div> : card

export function AskCard({ ask, slug, toast, seat = 0, committed = 0, maxTop,
  segments = [], pxc, refs, layout = 'card' }: {
  ask: AskInfo
  slug: string
  toast: ToastFn
  /** the chat draws each tab as its own bubble (see `AskLayout`) */
  layout?: AskLayout
  /** the showing surface's reference routes (desk, inbox, Attention view,
   *  docket): mention chips in question text and option descriptions */
  refs?: AskRefs
  /** credit-mode bar geometry: the asking node's seat and committed
   *  (grant − free) — committed is also the drag FLOOR, mirroring
   *  reallocate's own invariant rather than inventing one */
  seat?: number
  committed?: number
  maxTop?: number
  /** the node's live child slabs — the bar must look IDENTICAL to the
   *  agent's real card bar (user ruling 2026-08-05) */
  segments?: { seat: number; grant: number }[]
  /** the org's px-per-credit (orgPxc) — same scale as the canvas bars */
  pxc?: number
}) {
  useSubmittedAsks()
  const live = ask.status === 'open' || ask.status === 'pending'
  const credit = ask.kind === 'credit'
    || (ask.kind !== 'batch' && ask.old != null)
  // point 31: a submitted card is gone on the click, in every view
  if (live && askHidden(slug, ask.id)) return null
  if (!live) return asMessage(layout, <NulledAsk ask={ask} credit={credit} slug={slug} refs={refs} />)
  if (ask.kind === 'elicitation' && ask.elicitation) return asMessage(layout, <ElicitationAsk key={ask.id} ask={ask} slug={slug} toast={toast} refs={refs} />)
  // FR-14: the composed batch — mixed tabs, one submit. Legacy open cards
  // (a rolling deploy's pre-batch payload) fall through to the old forms.
  if (ask.kind === 'batch' && ask.tabs?.length) {
    return <BatchAsk ask={ask} slug={slug} toast={toast}
        seat={seat} committed={committed} maxTop={maxTop}
        segments={segments} pxc={pxc} refs={refs} layout={layout} />
  }
  return asMessage(layout, credit
    ? <CreditAsk ask={ask} slug={slug} toast={toast}
        seat={seat} committed={committed} maxTop={maxTop}
        segments={segments} pxc={pxc} refs={refs} />
    : <QuestionAsk ask={ask} slug={slug} toast={toast} refs={refs} />)
}

/** Question text is the ledger's per-request identity; the full editable
 * definition decides whether its draft still applies. Revisions remain CAS
 * stamps for submission, not instructions to discard every answer. */
function questionDraftKey(q: AskQuestion | AskTab): unknown[] {
  return [q.question, q.header ?? '', !!q.multi, q.work_item ?? '',
    (q.options ?? []).map(o => typeof o === 'string'
      ? [o, ''] : [o.label, o.description ?? ''])]
}

/** Reconcile before rendering inputs: no frame may pair an old draft with a
 * changed question. Only the immediately previous inventory is retained, so
 * removing a question also removes its draft. Matching consumes each old slot
 * once, even for a malformed payload with duplicate questions. */
function useRequestDrafts<D>(keys: string[], make: (i: number) => D,
  restore?: { signature: string; drafts: unknown[] }) {
  const signature = JSON.stringify(keys)
  // a failed submit hands back the drafts it sent, so the returning card
  // shows what the user chose (only while the questions are unchanged)
  const [saved, setSaved] = useState(() => ({ signature, keys,
    drafts: restore?.signature === signature && restore.drafts.length === keys.length
      ? restore.drafts as D[] : keys.map((_, i) => make(i)) }))
  const [tab, setTab] = useState(0)
  let current = saved
  if (saved.signature !== signature) {
    const used = new Set<number>()
    const previous = keys.map(key => {
      const i = saved.keys.findIndex((old, j) => old === key && !used.has(j))
      if (i >= 0) used.add(i)
      return i
    })
    current = { signature, keys,
      drafts: previous.map((i, j) => i < 0 ? make(j) : saved.drafts[i]!) }
    setSaved(current)
    const moved = previous.indexOf(tab)
    setTab(moved >= 0 ? moved : Math.min(tab, keys.length - 1))
  }
  const setDrafts = (update: (ds: D[]) => D[]) =>
    setSaved(s => ({ ...s, drafts: update(s.drafts) }))
  return { drafts: current.drafts, setDrafts, tab, setTab }
}

/** FR-14: one draft state per tab. A tab is DECIDED when the user answered
 *  it or explicitly skipped it — the submit needs every tab decided, and a
 *  skip travels as an explicit null/skip, never a hole. */
interface BatchDraft {
  q: TabDraft & { skip: boolean }
  credits: { mode: 'grant' | 'deny' | 'skip' | null; g: number }
  scope: 'approve' | 'deny' | 'skip' | null
}

function tabDraftFromAnswerValue(
  q: { options?: readonly (string | { label: string; description?: string })[]; multi?: boolean },
  val: unknown,
): TabDraft {
  const opts = (q.options ?? []).map(o => typeof o === 'string' ? o : o.label)
  if (!opts.length) {
    const text = Array.isArray(val) ? val.map(x => String(x)).join(', ') : typeof val === 'string' ? val : ''
    return { sel: [], text }
  }
  const vals = Array.isArray(val) ? val.map(x => String(x).trim()).filter(Boolean)
    : typeof val === 'string' && val.trim() ? [val.trim()] : []
  const known = vals.filter(v => opts.includes(v))
  const custom = vals.filter(v => !opts.includes(v))
  return custom.length ? { sel: [...known, OTHER], text: custom.join(', ') } : { sel: known, text: '' }
}

function batchDraftsFromAnswer(tabs: AskTab[], answer: unknown): BatchDraft[] | null {
  if (!answer || typeof answer !== 'object') return null
  const a = answer as { answers?: unknown[]; selected?: unknown; text?: unknown; dismissed?: unknown }
  if (a.dismissed === true) return null
  const list = Array.isArray(a.answers) ? a.answers : null
  let qi = 0
  return tabs.map((t) => {
    const base: BatchDraft = {
      q: { sel: [], text: '', skip: false },
      credits: { mode: null, g: t.kind === 'credits' ? (t.new ?? 0) : 0 },
      scope: null,
    }
    if (t.kind !== 'question') return base
    if (list) {
      const val = list[qi++]
      if (val === null) return { ...base, q: { sel: [], text: '', skip: true } }
      return { ...base, q: { ...tabDraftFromAnswerValue(t, val), skip: false } }
    }
    qi++
    if (tabs.length === 1) {
      const rawSel = Array.isArray(a.selected) ? a.selected.map(String) : typeof a.selected === 'string' ? [a.selected] : []
      const extra = typeof a.text === 'string' && a.text.trim() ? a.text.trim() : ''
      const combined = extra ? [...rawSel, extra] : rawSel
      return { ...base, q: { ...tabDraftFromAnswerValue(t, combined.length === 1 ? combined[0] : combined), skip: false } }
    }
    return base
  })
}

function questionDraftsFromAnswer(qs: AskQuestion[], answer: unknown): TabDraft[] | null {
  if (!answer || typeof answer !== 'object') return null
  const a = answer as { answers?: unknown[]; selected?: unknown; text?: unknown; dismissed?: unknown }
  if (a.dismissed === true) return null
  if (Array.isArray(a.answers)) return qs.map((q, i) => tabDraftFromAnswerValue(q, a.answers![i]))
  if (qs.length === 1) {
    const rawSel = Array.isArray(a.selected) ? a.selected.map(String) : typeof a.selected === 'string' ? [a.selected] : []
    const extra = typeof a.text === 'string' && a.text.trim() ? a.text.trim() : ''
    const combined = extra ? [...rawSel, extra] : rawSel
    return [tabDraftFromAnswerValue(qs[0]!, combined.length === 1 ? combined[0] : combined)]
  }
  const sel = a.selected
  if (Array.isArray(sel)) return qs.map((q, i) => tabDraftFromAnswerValue(q, sel[i]))
  return null
}

function BatchAsk({ ask, slug, toast, seat, committed, maxTop, segments,
  pxc: orgScale, refs, layout = 'card' }: {
  ask: AskInfo; slug: string; toast: ToastFn
  seat: number; committed: number; maxTop?: number
  segments: { seat: number; grant: number }[]
  pxc?: number
  refs?: AskRefs
  layout?: AskLayout
}) {
  const visibilityRef = useQuestionVisibility(slug, ask.id)
  const enterKey = useComposerEnter()
  const tabs: AskTab[] = (ask.tabs ?? []).map((t) => ({
    ...t, options: (t.options ?? []).map((o) =>
      typeof o === 'string' ? { label: o } : o) }))
  const [busy, setBusy] = useState(false)
  const keys = tabs.map(t => JSON.stringify([slug, ask.node, t.kind,
    t.kind === 'question' ? [ask.id, questionDraftKey(t)]
      : t.kind === 'credits' ? [t.id, t.old, t.new, t.reason]
      : [t.id, t.item?.kind, t.item?.path, t.item?.mode, t.item?.tool,
          t.item?.server, t.label, t.reason]]))
  const failure = askFailure(slug, ask.id)
  const restored = failure ? undefined : askRestored(slug, ask.id)
  const restoredDrafts = restored?.drafts ?? (restored?.restoredAnswer
    ? (() => {
      const ds = batchDraftsFromAnswer(tabs, restored.restoredAnswer)
      return ds ? { signature: JSON.stringify(keys), drafts: ds } : undefined
    })()
    : undefined)
  const { drafts, setDrafts, tab, setTab } = useRequestDrafts<BatchDraft>(keys,
    i => ({ q: { sel: [], text: '', skip: false },
      credits: { mode: null, g: tabs[i]?.kind === 'credits' ? (tabs[i]?.new ?? 0) : 0 },
      scope: null }), failure?.drafts ?? restoredDrafts)
  const fold = useCardFold(slug, ask)
  const cur = Math.min(tab, tabs.length - 1)
  const t = tabs[cur]!
  const fallback: BatchDraft = { q: { sel: [], text: '', skip: false },
    credits: { mode: null, g: 0 }, scope: null }
  const d = drafts[cur] ?? fallback
  const decided = (x: AskTab, dd: BatchDraft): boolean =>
    x.kind === 'question'
      ? dd.q.skip || tabAnswered(x as AskQuestion, dd.q)
      : x.kind === 'credits' ? dd.credits.mode !== null
      : dd.scope !== null
  // ⚠ EVERY EDIT NAMES ITS TAB. The card edits the tab on show; the chat's
  // form has every tab on show at once, so an edit says which one it is.
  const patchAt = (at: number, p: Partial<BatchDraft>, advance = false) => {
    if (restored) clearAskRestored(slug, ask.id)
    setDrafts((ds) => {
      const next = ds.map((x, i) => (i === at ? { ...x, ...p } : x))
      // auto-advance (user addition 2026-08-12, mirroring Claude Code's batch
      // form): a click that DECIDES the current tab moves focus to the next
      // undecided one. Never on multi-option picks or Other typing — those
      // are mid-thought, not decisions.
      if (advance && decided(tabs[at]!, next[at] ?? fallback)) {
        for (let s = 1; s <= tabs.length; s++) {
          const j = (at + s) % tabs.length
          if (!decided(tabs[j]!, next[j] ?? fallback)) { setTab(j); break }
        }
      }
      return next
    })
  }
  const patch = (p: Partial<BatchDraft>, advance = false) => patchAt(cur, p, advance)
  const doneCount = tabs.filter((x, i) =>
    decided(x, drafts[i] ?? fallback)).length
  const ready = doneCount === tabs.length
  const only = tabs.length === 1 ? tabs[0]! : null
  const foldText: FoldText = !only ? { text: tabs.map(tabName).join(' · ') }
    : only.kind === 'question' ? { md: firstLine(only.question) }
    : only.kind === 'credits' ? { text: `${only.old ?? 0} → ${only.new ?? 0} credits` }
    : { text: only.label || tabName(only, 0) }
  const submit = (all: BatchDraft[] | null) => {
    if (busy) return
    const ds = all ?? drafts
    const at = (i: number): BatchDraft => ds[i] ?? fallback
    const qIdx = tabs.map((x, i) => ({ x, i }))
      .filter(({ x }) => x.kind === 'question')
    const answers = qIdx.map(({ x, i }) => (at(i).q.skip ? null
      : tabValue(x as AskQuestion, at(i).q)))
    const ci = tabs.findIndex((x) => x.kind === 'credits')
    const cd = ci >= 0 ? at(ci).credits : null
    const scope = tabs.map((x, i) => ({ x, i }))
      .filter(({ x }) => x.kind === 'scope')
      .map(({ i }) => at(i).scope ?? 'skip')
    setBusy(true)
    submitAsk({ slug, nid: ask.node, askId: String(ask.id),
      drafts: { signature: JSON.stringify(keys), drafts: ds },
      sections: batchSections(ask, tabs, answers, cd, scope) },
    () => resolveBatch(slug, ask.node, {
      revs: (ask.revs ?? {}) as Record<string, number>,
      ...(qIdx.length ? { answers } : {}),
      ...(cd ? { credits: cd.mode === 'grant' ? { granted: cd.g }
        : cd.mode === 'deny' ? { deny: true } : { skip: true } } : {}),
      ...(scope.length ? { scope } : {}),
    }))
      // the card is already gone (submitAsk hid it); a failure brings it back, except when someone
      // else settled the request first: then it shows how it was settled
      .catch((e: Error) => { const settled = settledOf(e); toast([settled ? settledSentence(settled) : `error: ${e.message}`]); setBusy(false) })
  }
  const pxcV = orgScale ?? 4
  const onKey = (e: KeyboardEvent) => {
    // folded, the card's answer controls are out of reach, its keys included
    if (fold.folded) return
    if (isSubmitKey(e)) {
      e.preventDefault()
      if (ready && !busy) submit(null)
    } else if (e.altKey && !e.shiftKey && !e.ctrlKey && !e.metaKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')
        && tabs.length > 1 && !busy) {
      // alt+←/→ walks the tab strip, wrapping (preventDefault: the bare
      // combo is browser history navigation)
      e.preventDefault()
      setTab((cur + (e.key === 'ArrowRight' ? 1 : -1) + tabs.length)
        % tabs.length)
    } else if (e.altKey && !e.shiftKey && !e.ctrlKey && !e.metaKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')
        && t.kind === 'credits' && !busy) {
      // alt+↑/↓ steps the staged offer — same clamps as the mobile stepper
      e.preventDefault()
      const g = e.key === 'ArrowUp'
        ? (maxTop ? Math.min(maxTop, d.credits.g + 1) : d.credits.g + 1)
        : Math.max(committed, d.credits.g - 1)
      patch({ credits: { mode: 'grant', g } })
    }
  }
  const dirty = busy || drafts.some(d => d.q.sel.length > 0 || d.q.text.length > 0
    || d.q.skip || d.credits.mode !== null || d.scope !== null) || undefined
  const skipAll = () => submit(tabs.map(() => ({
    q: { sel: [], text: '', skip: true },
    credits: { mode: 'skip', g: 0 },
    scope: 'skip' })))
  const submitButton = (
    <button className="ask-submit" disabled={busy || !ready}
      title={t.kind === 'question' ? enterKey.hint : 'ctrl+enter'} onClick={() => submit(null)}>
      {busy ? 'sending…'
        : ready ? (tabs.length === 1 ? 'submit the decision'
          : `submit all ${tabs.length}`)
        : `${doneCount}/${tabs.length} decided`}
    </button>
  )
  /** ONE TAB'S ANSWER CONTROLS: its question with option rows, Other or a free
   *  response and Skip; a credit request's bar and outcome; a scope request's
   *  outcome. Both layouts draw every tab through this. */
  const tabBody = (at: number) => {
    const t = tabs[at]!
    const d = drafts[at] ?? fallback
    const patch = (p: Partial<BatchDraft>, advance = false) => patchAt(at, p, advance)
    const opts = (t.options ?? []) as { label: string; description?: string }[]
    const otherOn = d.q.sel.includes(OTHER)
    const toggle = (o: string) => patch({ q: { ...d.q, skip: false,
      sel: d.q.sel.includes(o) ? d.q.sel.filter((x) => x !== o)
        : t.multi ? [...d.q.sel, o] : [o] } }, !t.multi)
    const oldG = t.kind === 'credits' ? (t.old ?? 0) : 0
    const boxH = Math.max(60, (seat + Math.max(d.credits.g, oldG)) * pxcV + 8)
    return (<>
        {t.kind === 'question' && (<>
          <QuestionBody text={t.question ?? ''} base={fileBase(slug, ask.node)} refs={refs} />
          <div className="ask-rows">
            {opts.map((o) => (
              <OptionRow key={o.label} label={o.label} description={o.description}
                on={d.q.sel.includes(o.label)} multi={t.multi} busy={busy}
                onPick={() => toggle(o.label)} base={fileBase(slug, ask.node)} refs={refs} />
            ))}
            {opts.length ? <>
              {/* Option-bearing questions retain the optional free-text path. */}
              <button type="button" disabled={busy}
                className={'ask-row' + (otherOn ? ' on' : '')}
                onClick={() => toggle(OTHER)}>
                <span className={'ask-dot' + (t.multi ? ' sqr' : '')
                  + (otherOn ? ' on' : '')} />
                <span className="ask-row-body"><b>Other</b></span>
              </button>
              {otherOn && !d.q.skip && (
                <textarea data-stall-id="ask-answer" rows={2} value={d.q.text} disabled={busy} title={enterKey.hint}
                  className="ask-other" placeholder="your answer…"
                  onChange={(e) => patch({ q: { ...d.q, skip: false,
                    text: e.target.value } })}
                  onKeyDown={e => {
                    if (enterKey.sends(e)) { e.preventDefault(); if (ready && !busy) submit(null) }
                  }} />
              )}
            </> : <div className="ask-free-response">
              <label htmlFor={freeResponseId(at)}>Your answer</label>
              <textarea rows={2} id={freeResponseId(at)} value={d.q.text} disabled={busy} title={enterKey.hint}
                className="ask-free-response-input" placeholder="Type your answer…"
                /* the chat shows every tab at once: none takes the caret from the message box */
                autoFocus={layout === 'card' && !d.q.skip}
                onChange={(e) => patch({ q: { ...d.q, skip: false,
                  text: e.target.value } })}
                onKeyDown={(e) => {
                  if (enterKey.sends(e)) { e.preventDefault(); if (ready && !busy) submit(null) }
                }} />
            </div>}
            {/* FR-14: skippable tabs — an explicit skip, never a hole */}
            <button type="button" disabled={busy}
              className={'ask-row skiprow' + (d.q.skip ? ' on' : '')}
              onClick={() => patch({ q: { sel: [], text: '',
                skip: !d.q.skip } }, true)}>
              <span className={'ask-dot' + (d.q.skip ? ' on' : '')} />
              <span className="ask-row-body"><b>Skip</b>
                <span className="dim">leave this one unanswered</span></span>
            </button>
          </div>
          {t.multi && <div className="dim">several may apply</div>}
        </>)}
        {t.kind === 'credits' && (
          <div className="ask-credit-row">
            <div className="ask-barbox" style={{ height: boxH }}>
              <CreditBar seat={seat} grant={d.credits.g} committed={committed}
                segments={segments} baseline={oldG} min={committed}
                max={maxTop || undefined}
                onDragValue={(v) => patch({ credits: { mode: 'grant', g: v } })}
                onCommit={(delta) => patch({ credits: {
                  mode: 'grant', g: d.credits.g + delta } })}
                zoom={1} pxc={pxcV} />
              {isMobile && <div className="ask-step">
                <button type="button" disabled={d.credits.g <= committed}
                  title={stepDownWhy(d.credits.g, committed)}
                  onClick={() => patch({ credits: { mode: 'grant',
                    g: Math.max(committed, d.credits.g - 1) } })}>−</button>
                <b>{d.credits.g}</b>
                <button type="button" disabled={maxTop != null && d.credits.g >= maxTop}
                  title={stepUpWhy(d.credits.g, maxTop)}
                  onClick={() => patch({ credits: { mode: 'grant',
                    g: maxTop ? Math.min(maxTop, d.credits.g + 1) : d.credits.g + 1 } })}>＋</button>
              </div>}
            </div>
            <div className="ask-credit-side">
              <div className="ask-q"><b>{oldG} → {t.new}</b>
                <span className="dim"> (+{(t.new ?? 0) - oldG} asked)</span></div>
              {t.reason && <AskReason text={t.reason} base={fileBase(slug, ask.node)} refs={refs} />}
              <div className="dim">{isMobile ? 'step the offer with − / ＋'
                : 'drag the bar (or alt+↑/↓)'}, then pick an outcome — it
                commits with the batch submit</div>
              <div className="ask-rows">
                {([['grant', `grant ${d.credits.g}`],
                   ['deny', 'deny'],
                   ['skip', 'skip (undecided)']] as const).map(([m, lbl]) => (
                  <button key={m} type="button" disabled={busy}
                    className={'ask-row' + (d.credits.mode === m ? ' on' : '')}
                    onClick={() => patch({ credits: { ...d.credits,
                      mode: m } }, true)}>
                    <span className={'ask-dot'
                      + (d.credits.mode === m ? ' on' : '')} />
                    <span className="ask-row-body"><b>{lbl}</b></span>
                  </button>
                ))}
              </div>
            </div>
          </div>
        )}
        {t.kind === 'scope' && (<>
          <div className="ask-q"><b>{t.label}</b></div>
          {t.reason && <AskReason text={t.reason} base={fileBase(slug, ask.node)} refs={refs} />}
          <div className="ask-rows">
            {([['approve', 'approve — live from its next turn'],
               ['deny', 'deny'],
               ['skip', 'skip (undecided — it may re-ask)']] as const)
              .map(([m, lbl]) => (
              <button key={m} type="button" disabled={busy}
                className={'ask-row' + (d.scope === m ? ' on' : '')}
                onClick={() => patch({ scope: m }, true)}>
                <span className={'ask-dot' + (d.scope === m ? ' on' : '')} />
                <span className="ask-row-body"><b>{lbl}</b></span>
              </button>
            ))}
          </div>
        </>)}
    </>)
  }
  if (layout === 'messages') {
    // THE CHAT'S FORM: one bubble per tab, every tab on screen, one submit
    // under the last. A bubble that takes the focus is the current tab, so
    // the card's keys (alt+↑/↓ on a credit request) act on the one in hand.
    const kindLabel = (x: AskTab) => x.kind === 'question' ? 'Question'
      : x.kind === 'credits' ? 'Credit request' : 'Scope request'
    return (
      <div ref={visibilityRef} className="askcard ask-messages" tabIndex={-1} onKeyDown={onKey}
        data-panel-draft={dirty}>
        {failure && <SubmitFailed error={failure.error} />}
        {tabs.map((x, i) => (
          <div key={i} data-ask-tab={i}
            className={'ask-message' + (decided(x, drafts[i] ?? fallback) ? ' done' : '')}
            onFocusCapture={() => { if (i !== cur) setTab(i) }}>
            <div className="ask-message-head">
              <span className={'ask-message-kind kind-' + x.kind}>{kindLabel(x)}</span>
              {x.kind === 'question' && x.header && <span className="answered-chip">{x.header}</span>}
              {decided(x, drafts[i] ?? fallback) && <span className="ask-message-state">decided</span>}
            </div>
            <QuestionTicket workItem={tabWorkItem(ask, x, i, tabs.length)} slug={slug} refs={refs} />
            {tabBody(i)}
          </div>
        ))}
        <div className="ask-message-foot">
          {submitButton}
          <button type="button" className="ask-skip-all" disabled={busy}
            title="skip every request here (the agent is told; it may re-ask)" onClick={skipAll}>skip all</button>
        </div>
      </div>
    )
  }
  return (
    <div ref={visibilityRef} className="askcard" tabIndex={-1} onKeyDown={onKey}
      data-panel-draft={dirty}>
      <AskHead
        label={`${tabs.length} request${tabs.length === 1 ? '' : 's'}`}
        node={ask.node} busy={busy}
        closeTitle="close, skipping every tab (the agent is told; it may re-ask)"
        onClose={skipAll}
        fold={fold} line={<FoldLine ask={ask} slug={slug} refs={refs} text={foldText} />} />
      <div id={fold.bodyId} className="ask-fold-body" hidden={fold.folded}>
        {failure && <SubmitFailed error={failure.error} />}
        {tabs.length > 1 && (
          <div className="ask-tabstrip">
            {tabs.map((x, i) => (
              <button key={i} type="button" disabled={busy}
                className={'ask-tabbtn' + (i === cur ? ' on' : '')
                  + (decided(x, drafts[i] ?? fallback) ? ' done' : '')}
                onClick={() => setTab(i)}>
                {tabName(x, i)}
              </button>
            ))}
          </div>
        )}
        <QuestionTicket
          header={only && t.kind === 'question' ? t.header : undefined}
          workItem={tabWorkItem(ask, t, cur, tabs.length)}
          slug={slug} refs={refs} />
        {tabBody(cur)}
        {submitButton}
      </div>
    </div>
  )
}

/** A live card's header: the fold control, the card's label and who asks,
 *  then the ✕ while expanded or the folded line while folded. The ✕ answers
 *  (it dismisses, denies or skips), so a folded card does not offer it. */
function AskHead({ label, node, busy, onClose, closeTitle, fold, line }: {
  label: string; node: string; busy: boolean
  onClose: () => void; closeTitle: string
  fold: CardFold; line: ReactNode
}) {
  return (
    <div className="ask-tab ask-foldrow" onClick={foldRow(fold)}>
      <FoldButton fold={fold} />
      <span className="ask-tab-label">{label}</span>
      <span className="dim ask-tab-node" data-copy-agent-name={node}>· {node}</span>
      {fold.folded ? <>{line}{fold.changed && <FoldChanged />}</> : <>
        <span className="spacer" />
        <button className="chip-x" title={closeTitle} disabled={busy}
          onClick={onClose}><CloseIcon fontSize="inherit" /></button>
      </>}
    </div>
  )
}

/** the per-tab draft the batch form keeps while the user works the card */
interface TabDraft { sel: string[]; text: string }

const tabAnswered = (q: AskQuestion, d: TabDraft): boolean => {
  const opts = q.options ?? []
  const chosen = d.sel.filter((s) => s !== OTHER)
  return chosen.length > 0 || (d.sel.includes(OTHER) && d.text.trim().length > 0)
    || (!opts.length && d.text.trim().length > 0)
}

/** The card came back because its submit failed (point 31). */
function SubmitFailed({ error }: { error?: string }) {
  return <div className="ask-submit-failed warn" role="alert">
    <WarnIcon fontSize="inherit" /> not sent{error ? `: ${error}` : ''}. Your answers are kept; submit again.
  </div>
}

/** What the server's offered() puts on an answered question (domain/asks.rs):
 *  the options (a string becomes its label) and `multi`, only when the
 *  question offered any. The queued entry carries them so it draws the card
 *  the server's row will draw, option list and Markdown descriptions
 *  included, not a bare answer line (USER 2026-10-30 15:12:41Z
 *  m3ce0d2554ce0: submitted resolutions were briefly unformatted). */
function offered(q: { options?: ({ label: string; description?: string } | string)[]
  multi?: boolean } | undefined): { options?: { label: string; description?: string }[]; multi?: boolean } {
  const options = (q?.options ?? []).map(o => typeof o === 'string' ? { label: o } : o)
  return options.length ? { options, multi: q?.multi ?? false } : {}
}

/** The answer.ask fields the server will mint for a single-question card's
 *  submit: ledger.ask_dismiss for the ✕, the per-tab form of ask_answer for
 *  a multi-question card, and its single form otherwise. */
function askAnswer(ask: AskInfo, qs: AskQuestion[], body: { selected?: (string | string[])[]
  text?: string; dismiss?: boolean }) {
  const label = (q: AskQuestion | undefined) => (q?.header ? String(q.header) : null)
  const clean = (v: string | string[]) => (Array.isArray(v) ? v : [v])
    .map(x => String(x).trim()).filter(Boolean)
  if (body.dismiss) {
    return { questions: qs.map((q, i) => ({ label: label(q), question: String(q.question ?? ''),
      selected: [], ...offered(q) })), text: null, dismissed: true, single: qs.length <= 1 }
  }
  if (qs.length > 1) {
    return { questions: qs.map((q, i) => ({ label: label(q), question: String(q.question ?? ''),
      selected: clean(body.selected?.[i] ?? ''), ...offered(q) })),
      text: body.text?.trim() || null, dismissed: false, single: false }
  }
  return { questions: [{ label: label(qs[0]), question: String(ask.question ?? qs[0]?.question ?? ''),
    selected: clean((body.selected ?? []) as string[]), ...offered(qs[0]) }],
    text: body.text?.trim() || null, dismissed: false, single: true }
}

/** The answer.batch sections the server will mint for this submit
 *  (ledger.resolve_batch), for the queued "Request resolved" entry. The
 *  question section is exact. The credit and scope sections are the user's
 *  own decision: the server's final wording (a counter-offer's outcome, a
 *  clamped scope) arrives with its row, which replaces this one. */
function batchSections(ask: AskInfo, tabs: AskTab[], answers: (string | string[] | null)[],
  cd: { mode: 'grant' | 'deny' | 'skip' | null; g: number } | null,
  scope: string[]): Section[] {
  const out: Section[] = []
  const qTabs = tabs.filter(t => t.kind === 'question')
  if (qTabs.length) {
    out.push({ kind: 'ask', ask_id: String(ask.id), questions: qTabs.map((t, i) => {
      const v = answers[i] ?? null
      const parts = v == null ? [] : (Array.isArray(v) ? v : [v])
        .map(x => String(x).trim()).filter(Boolean)
      // no work_item: the event schema is closed (additionalProperties false), and a queued entry that
      // carries one decodes as "Unsupported message format". The inbox row finds the item on the ask.
      return { label: t.header ? String(t.header) : null, question: String(t.question ?? ''),
        answer: parts.length ? parts.join(' · ') : null, selected: parts, ...offered(t) }
    }) })
  }
  const ct = tabs.find(t => t.kind === 'credits')
  if (ct && cd) {
    const old = Number(ct.old ?? 0), asked = Number(ct.new ?? 0)
    out.push(cd.mode === 'grant'
      ? { kind: 'credit', outcome: cd.g === asked ? 'approved' : 'counter',
          old, asked, granted: cd.g, now: cd.g }
      : cd.mode === 'deny'
        ? { kind: 'credit', outcome: 'denied', old, asked, granted: null, now: old }
        : { kind: 'credit', outcome: 'skipped', old, asked, granted: null, now: null })
  }
  const sTabs = tabs.filter(t => t.kind === 'scope')
  if (sTabs.length) {
    const verdict: Record<string, string> = { approve: 'GRANTED — live from your next turn',
      deny: 'denied', skip: 'skipped (undecided — you may re-ask)' }
    const decisions = sTabs.map((t, i) => ({ label: String(t.label ?? ''),
      decision: (scope[i] ?? 'skip') as 'approve' | 'deny' | 'skip' }))
    out.push({ kind: 'scope', decisions, lines: ['[SCOPE REQUEST decided]',
      ...decisions.map(d => `- ${d.label} → ${verdict[d.decision]}`)] })
  }
  return out
}

/** what one answered tab sends: a string, or a list for a multi tab */
const tabValue = (q: AskQuestion, d: TabDraft): string | string[] => {
  const chosen = d.sel.filter((s) => s !== OTHER)
  const extra = d.sel.includes(OTHER) || !(q.options ?? []).length
    ? d.text.trim() : ''
  if (q.multi) return [...chosen, ...(extra ? [extra] : [])]
  return chosen[0] ?? extra
}

/** F-04: the AskUserQuestion mirror — option rows + Other + submit.
 *  FR-04 (2026-08-05): batch-capable. `ask.questions` is the source of
 *  truth (both forms normalize to it server-side); more than one entry
 *  renders the Claude-Code-style TAB STRIP — per-tab option rows, answered
 *  tabs keep their selection, one submit bar carrying the answered count,
 *  ✕ cancels the whole batch. */
function QuestionAsk({ ask, slug, toast, refs }: {
  ask: AskInfo; slug: string; toast: ToastFn; refs?: AskRefs
}) {
  const enterKey = useComposerEnter()
  const visibilityRef = useQuestionVisibility(slug, ask.id)
  // tolerate a stale backend payload with no `questions` — degrade to the
  // top-level mirror of tab 0
  const qs: AskQuestion[] = (ask.questions?.length ? ask.questions
    : [{ question: ask.question ?? '', header: ask.header,
         options: ask.options, multi: ask.multi }])
    .map((q) => ({ ...q, options: (q.options ?? []).map((o) =>
      typeof o === 'string' ? { label: o as string } : o) }))
  const batch = qs.length > 1
  const qKeys = qs.map(q => JSON.stringify([slug, ask.node, ask.id, questionDraftKey(q)]))
  const failure = askFailure(slug, ask.id)
  const restored = failure ? undefined : askRestored(slug, ask.id)
  const restoredDrafts = restored?.drafts ?? (restored?.restoredAnswer
    ? (() => {
      const ds = questionDraftsFromAnswer(qs, restored.restoredAnswer)
      return ds ? { signature: JSON.stringify(qKeys), drafts: ds } : undefined
    })()
    : undefined)
  const { drafts, setDrafts, tab, setTab } = useRequestDrafts<TabDraft>(
    qKeys, () => ({ sel: [], text: '' }), failure?.drafts ?? restoredDrafts)
  const fold = useCardFold(slug, ask)
  const [busy, setBusy] = useState(false)
  const dr = (i: number): TabDraft => drafts[i] ?? { sel: [], text: '' }
  const q = qs[Math.min(tab, qs.length - 1)]!
  const d = dr(Math.min(tab, qs.length - 1))
  const patch = (p: Partial<TabDraft>) => {
    if (restored) clearAskRestored(slug, ask.id)
    setDrafts((ds) => ds.map((x, i) => (i === tab ? { ...x, ...p } : x)))
  }
  const opts = q.options ?? []
  const otherOn = d.sel.includes(OTHER)
  const toggle = (o: string) => patch({ sel: d.sel.includes(o)
    ? d.sel.filter((x) => x !== o)
    : q.multi ? [...d.sel, o] : [o] })
  const doneCount = qs.filter((x, i) => tabAnswered(x, dr(i))).length
  const ready = batch ? doneCount === qs.length : tabAnswered(q, d)
  const send = (body: { selected?: (string | string[])[]; text?: string
    dismiss?: boolean }) => {
    if (busy) return
    setBusy(true)
    submitAsk({ slug, nid: ask.node, askId: String(ask.id),
      drafts: { signature: JSON.stringify(qKeys), drafts }, sections: null,
      answer: askAnswer(ask, qs, body) },
      () => answerAsk(slug, ask.id, body))
      .catch((e: Error) => { const settled = settledOf(e); toast([settled ? settledSentence(settled) : `error: ${e.message}`]); setBusy(false) })
  }
  const submit = () => {
    if (!ready) return
    // echo the card revision (CAS): if the agent amended between render
    // and submit, the server refuses instead of attaching these answers
    // to questions the user never saw
    const stamp = ask.rev != null ? { rev: ask.rev } : {}
    if (batch) {
      // one item per tab, positionally — the server refuses holes
      send({ selected: qs.map((x, i) => tabValue(x, dr(i))), ...stamp })
      return
    }
    const chosen = d.sel.filter((s) => s !== OTHER)
    const extra = d.text.trim()
    send({ ...(chosen.length ? { selected: chosen } : {}),
           ...(extra ? { text: extra } : {}), ...stamp })
  }
  const onKey = (e: KeyboardEvent) => {
    if (fold.folded) return
    if (isSubmitKey(e)) {
      e.preventDefault()
      if (ready && !busy) submit()
    } else if (e.altKey && !e.shiftKey && !e.ctrlKey && !e.metaKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')
        && batch && !busy) {
      // alt+←/→ walks the tab strip, wrapping (preventDefault: the bare
      // combo is browser history navigation)
      e.preventDefault()
      setTab((tab + (e.key === 'ArrowRight' ? 1 : -1) + qs.length)
        % qs.length)
    }
  }
  return (
    <div ref={visibilityRef} className="askcard" tabIndex={-1} onKeyDown={onKey}
      data-panel-draft={busy || drafts.some(d => d.sel.length > 0 || d.text.length > 0) || undefined}>
      <AskHead
        label={batch ? `${qs.length} questions` : (q.header || 'Question')}
        node={ask.node} busy={busy}
        closeTitle={batch
          ? 'dismiss the whole batch without answering (the agent is told)'
          : 'dismiss without answering (the agent is told)'}
        onClose={() => send({ dismiss: true })}
        fold={fold} line={<FoldLine ask={ask} slug={slug} refs={refs} text={questionsText(qs)} />} />
      <div id={fold.bodyId} className="ask-fold-body" hidden={fold.folded}>
        {failure && <SubmitFailed error={failure.error} />}
        {batch && (
          <div className="ask-tabstrip">
            {qs.map((x, i) => (
              <button key={i} type="button" disabled={busy}
                className={'ask-tabbtn' + (i === tab ? ' on' : '')
                  + (tabAnswered(x, dr(i)) ? ' done' : '')}
                onClick={() => setTab(i)}>
                {x.header || `Q${i + 1}`}
              </button>
            ))}
          </div>
        )}
        <QuestionTicket
          workItem={tabWorkItem(ask, q, Math.min(tab, qs.length - 1), qs.length)}
          slug={slug} refs={refs} />
        <QuestionBody text={q.question} base={fileBase(slug, ask.node)} refs={refs} />
        <div className="ask-rows">
          {opts.map((o) => (
            <OptionRow key={o.label} label={o.label} description={o.description}
              on={d.sel.includes(o.label)} multi={q.multi} busy={busy}
              onPick={() => toggle(o.label)} base={fileBase(slug, ask.node)} refs={refs} />
          ))}
          {opts.length ? <>
            {/* Option-bearing questions retain the optional free-text path. */}
            <button type="button" disabled={busy}
              className={'ask-row' + (otherOn ? ' on' : '')}
              onClick={() => toggle(OTHER)}>
              <span className={'ask-dot' + (q.multi ? ' sqr' : '')
                + (otherOn ? ' on' : '')} />
              <span className="ask-row-body"><b>Other</b></span>
            </button>
            {otherOn && (
              <textarea rows={2} autoFocus value={d.text} disabled={busy} title={enterKey.hint}
                className="ask-other" placeholder="your answer…"
                onChange={(e) => patch({ text: e.target.value })}
                onKeyDown={(e) => {
                  if (enterKey.sends(e)) { e.preventDefault(); if (ready && !busy) submit() }
                }} />
            )}
          </> : <div className="ask-free-response">
            <label htmlFor={freeResponseId(tab)}>Your answer</label>
            <textarea rows={2} id={freeResponseId(tab)} autoFocus={!d.text} value={d.text} title={enterKey.hint}
              disabled={busy} className="ask-free-response-input"
              placeholder="Type your answer…"
              onChange={(e) => patch({ text: e.target.value })}
              onKeyDown={(e) => {
                if (enterKey.sends(e)) { e.preventDefault(); if (ready && !busy) submit() }
              }} />
          </div>}
        </div>
        {q.multi && <div className="dim">several may apply</div>}
        <button className="ask-submit" disabled={busy || !ready}
          title={enterKey.hint} onClick={submit}>
          {busy ? 'sending…'
            : batch ? (ready ? `submit ${qs.length} answers`
              : `${doneCount}/${qs.length} answered`)
            : 'submit answer'}
        </button>
      </div>
    </div>
  )
}

/** F-05: the request embeds its own drag-adjustable CreditBar — reduce the
 *  ask, exceed it, or claw back down to the committed floor. Stranding
 *  warnings surface on release, BEFORE the commit. Same form family as the
 *  question card: header chip, ✕ = deny. */
function CreditAsk({ ask, slug, toast, seat, committed, maxTop, segments,
  pxc: orgScale, refs }: {
  ask: AskInfo; slug: string; toast: ToastFn; refs?: AskRefs
  seat: number; committed: number; maxTop?: number
  segments: { seat: number; grant: number }[]
  pxc?: number
}) {
  const visibilityRef = useQuestionVisibility(slug, ask.id)
  const fold = useCardFold(slug, ask)
  const oldG = ask.old ?? 0
  const askedG = ask.new ?? oldG
  const [g, setG] = useState(askedG)          // the staged offer
  const [warns, setWarns] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const gRef = useRef(g)
  gRef.current = g
  const preview = () => {
    void creditDecide(slug, ask.id, 'approve', gRef.current, true)
      .then((r) => setWarns(r.warnings ?? []))
      .catch(() => setWarns([]))
  }
  useEffect(preview, [])          // eslint-disable-line react-hooks/exhaustive-deps
  // alt+↑/↓ autorepeats — debounce the dry-run preview to the last step
  const pvTimer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(pvTimer.current), [])
  const step = (dir: 1 | -1) => {
    const v = dir > 0
      ? (maxTop ? Math.min(maxTop, gRef.current + 1) : gRef.current + 1)
      : Math.max(committed, gRef.current - 1)
    gRef.current = v
    setG(v)
    window.clearTimeout(pvTimer.current)
    pvTimer.current = window.setTimeout(preview, 200)
  }
  const onKey = (e: KeyboardEvent) => {
    if (fold.folded) return
    if (isSubmitKey(e)) {
      e.preventDefault()
      if (!busy) decide('approve', gRef.current)
    } else if (e.altKey && !e.shiftKey && !e.ctrlKey && !e.metaKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')
        && !busy) {
      e.preventDefault()
      step(e.key === 'ArrowUp' ? 1 : -1)
    }
  }
  // IDENTICAL to the agent's real card bar (user ruling 2026-08-05): the
  // org's own px-per-credit scale, the same fill structure (own seat, child
  // slabs, grey rungs for everything unfilled), same width and radius. The
  // bar's total height IS the staged offer, so it grows and shrinks with the
  // drag — and may exit the top of the card; that is fine, the card closes
  // when answered.
  const pxc = orgScale ?? 4
  const BOX_H = Math.max(60, (seat + Math.max(g, oldG)) * pxc + 8)
  const decide = (action: string, granted?: number) => {
    if (busy) return
    setBusy(true)
    creditDecide(slug, ask.id, action, granted)
      .catch((e: Error) => { toast([`error: ${e.message}`]); setBusy(false) })
  }
  return (
    <div ref={visibilityRef} className="askcard credit" tabIndex={-1} onKeyDown={onKey}
      data-panel-draft={busy || g !== askedG || undefined}>
      <AskHead label="Credit request" node={ask.node} busy={busy}
        closeTitle="deny the request" onClose={() => decide('deny')}
        fold={fold} line={<FoldLine ask={ask} slug={slug} refs={refs} text={{ text: `${oldG} → ${askedG} credits` }} />} />
      <div id={fold.bodyId} className="ask-fold-body" hidden={fold.folded}>
        {/* EVERYTHING sits beside the bar (user ruling 2026-08-05) — the bar
            owns the card's left edge and full height. Non-draft rendering =
            the real card bar: fill is what is COMMITTED (own seat at the foot,
            one slab per child), grey rungs above it up to the offered total;
            the drag stages the offer instead of committing a reallocate. */}
        <div className="ask-credit-row">
          <div className="ask-barbox" style={{ height: BOX_H }}>
            <CreditBar seat={seat} grant={g} committed={committed}
              segments={segments}
              baseline={oldG} min={committed}
              max={maxTop || undefined}
              onDragValue={(v) => { gRef.current = v; setG(v) }}
              onCommit={(delta) => {
                const nv = g + delta
                gRef.current = nv
                setG(nv)
                preview()
              }}
              zoom={1} pxc={pxc} />
            {/* mobile (spec §6): drag-to-reallocate is desktop-only — a finger
                cannot resolve ~2px per credit. The stepper stages the same
                offer the drag would; the bar stays the read-only gauge. */}
            {isMobile && <div className="ask-step">
              <button type="button" disabled={g <= committed}
                title={stepDownWhy(g, committed)}
                onClick={() => { const v = Math.max(committed, g - 1)
                  gRef.current = v; setG(v); preview() }}>−</button>
              <b>{g}</b>
              <button type="button" disabled={maxTop != null && g >= maxTop}
                title={stepUpWhy(g, maxTop)}
                onClick={() => { const v = maxTop ? Math.min(maxTop, g + 1) : g + 1
                  gRef.current = v; setG(v); preview() }}>＋</button>
            </div>}
          </div>
          <div className="ask-credit-side">
            <div className="ask-q"><b>{oldG} → {askedG}</b>
              <span className="dim"> (+{askedG - oldG} asked)</span>
              {g !== askedG && <span className={g < oldG ? 'n-down' : ''}>
                {' '}· offering {g}</span>}
            </div>
            {typeof ask.reason === 'string' && ask.reason &&
              <AskReason text={ask.reason} base={fileBase(slug, ask.node)} refs={refs} />}
            <div className="dim">{isMobile
              ? <>step the offer with − / ＋ (floor: {committed} committed)</>
              : <>drag the bar or alt+↑/↓ — grant less, more, or claw back
              unused credits (floor: {committed} committed)</>}</div>
            {warns.map((w) => (
              <div key={w} className="ask-warn"><WarnIcon fontSize="inherit" /> {w}</div>
            ))}
            <button className="ask-submit" disabled={busy}
              title="ctrl+enter" onClick={() => decide('approve', g)}>
              {busy ? 'sending…'
                : g === askedG ? `grant ${g} (as asked)`
                : g === oldG ? 'decline the increase'
                : g < oldG ? `reduce to ${g}` : `grant ${g}`}
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}

/** What one item of a scope request asks for, in words: the resolved card's
 *  fold line, and the chat list's preview of such a request (dm/DmPanel.tsx). */
export const scopeItemLabel = (it: NonNullable<AskInfo['items']>[number]): string =>
  it.kind === 'dir' ? `folder ${it.path} (${it.mode})`
    : it.kind === 'tool' ? `tool: ${it.tool}`
    : it.kind === 'mcp' ? `MCP server: ${it.server}`
    : `permission mode → ${it.mode}`

/** the nulled card: it KEEPS rendering, wearing why it nulled — grey for
 *  answered/denied/dismissed/withdrawn/superseded, orange for interrupted
 *  (historical: the retired wake-void; old entries may still carry it).
 *  Non-interactive by design, except that it folds like the open card (the
 *  same request's fold, so a request folded while open stays folded). */
function NulledAsk({ ask, credit, slug, refs }: {
  ask: AskInfo; credit: boolean; slug: string; refs?: AskRefs
}) {
  const fold = useCardFold(slug, ask)
  // settled by someone else: the tag says who and when ("answered by Sam at 14:02")
  const settledBy = useOtherPerson(ask.answered_via)
  const interrupted = ask.status === 'interrupted'
  const scope = ask.kind === 'scope'
  const label = interrupted ? 'interrupted'
    : ask.status === 'denied' ? 'denied'
    : ask.status === 'dismissed' ? 'dismissed'
    : ask.status === 'withdrawn' ? 'withdrawn'
    : ask.status === 'superseded' ? 'superseded'
    : ask.status === 'moot' ? 'moot — the agent left'
    : scope ? 'decided' : 'answered'
  const scopeLabel = scopeItemLabel
  // the header already says what a credit request asked
  const foldText: FoldText | null = credit ? null
    : scope ? { text: (ask.items ?? []).map(scopeLabel).join(' · ') }
    : questionsText(ask.questions?.length ? ask.questions : [{ question: ask.question, header: ask.header }])
  return (
    <div className={'askcard nulled ' + (interrupted ? 'orange' : 'grey')}>
      <div className="ask-head ask-foldrow" onClick={foldRow(fold)}>
        <FoldButton fold={fold} />
        <span className="ask-head-who"><b data-copy-agent-name={ask.node}>{ask.node}</b> {credit
          ? <>asked for credits: {ask.old} → {ask.new}</>
          : scope ? <>requested scope</> : <>asked</>}</span>
        {fold.folded && foldText && <FoldLine ask={ask} slug={slug} refs={refs} text={foldText} />}
        {fold.folded && fold.changed && <FoldChanged />}
        <span className={'ask-null-tag' + (interrupted ? ' warn' : '')}>{label}{settledBy && <>
          {' by '}<span data-streamer-field="external" title={settledBy.title}>{settledBy.name}</span>
          {ask.resolved_at ? ` at ${fmtHm(ask.resolved_at)}` : ''}</>}</span>
      </div>
      <div id={fold.bodyId} className="ask-fold-body" hidden={fold.folded}>
        {/* the same cards the transcript draws (events/answered.tsx): a resolved
            scope request lists its items with the per-item verdicts stamped at
            the batch submit, a credit request its outcome, a question every
            option with the pick(s) marked */}
        {scope && (ask.items ?? []).length > 0 && <ScopeCard section={{ kind: 'scope', lines: [],
          decisions: (ask.items ?? []).map((it) => ({
            label: scopeLabel(it),
            decision: (it.decision ?? 'skip') as 'approve' | 'deny' | 'skip' })) }} />}
        {credit && ask.granted != null && <CreditCard section={{ kind: 'credit',
          outcome: ask.status === 'denied' ? 'denied'
            : ask.granted === (ask.new ?? 0) ? 'approved'
            : ask.granted === (ask.old ?? 0) ? 'declined'
            : ask.granted < (ask.old ?? 0) ? 'reduced' : 'counter',
          old: ask.old ?? 0, asked: ask.new ?? 0, granted: ask.status === 'denied' ? null : ask.granted,
          now: ask.status === 'denied' ? (ask.old ?? 0) : ask.granted }} />}
        {!credit && !scope && (() => {
          const m = miniFromAskInfo(ask)
          return <AnsweredCard questions={m.questions} dismissed={ask.status === 'dismissed'} note={m.note}
            foldKey={'ask:' + slug + ':' + ask.id}
            org={slug} world={refs?.world} onOpen={refs?.onOpen} imgBase={fileBase(slug, ask.node)} />
        })()}
        {interrupted && (
          <div className="ask-null-why">
            {ask.reason || 'the agent was woken by other input before an answer arrived'}
            {' — it must re-ask'}
          </div>
        )}
      </div>
    </div>
  )
}

/** THE INBOX'S ASK BODY: the canonical card with the asking agent's credit
 *  bar read off its tree entry (seat, grant, live children). The user's inbox
 *  and the Attention view both show an open request with this, so the two
 *  cannot differ. `node` is absent for an agent the tree does not hold; the
 *  card then draws an empty bar rather than a guessed one. */
export function InboxAskCard({ ask, slug, tree, node, toast, refs, layout }: {
  ask: AskInfo
  slug: string
  tree: TreePayload
  node?: TreeNode
  toast: ToastFn
  /** the panel's reference routes, as its mail bodies use them */
  refs?: AskRefs
  /** the user's chats draw each tab as its own bubble (`AskLayout`) */
  layout?: AskLayout
}) {
  return (
    <AskCard ask={ask} slug={slug} toast={toast} refs={refs} layout={layout}
      seat={node?.seat ?? 0}
      committed={(node?.grant ?? 0) - (node?.free ?? 0)}
      segments={creditSegments(node?.children ?? [], c => c.state === 'live')}
      pxc={orgPxc(tree)}
      maxTop={tree.max_top_grant ?? 1000} />
  )
}
