// gallery.test.tsx — the presented-documents gallery.
//
// Redesigned 2026-09-03 on the user's instruction to make it resemble the
// MAIL UI: "a list of entries on the left with their titles, submitted agent,
// and submission time, and a the scrollable document viewer on the right.
// only show non-dismissed documents from agents that are currently hired, and
// allow the dismissal of them from the viewer directly."
//
// The currently-hired filter is the DEFAULT, not the whole rule: asked
// directly (every card in the live org is from a retired agent, so the strict
// list opens empty), the user chose "default hired + 'show retired'". Both
// halves of that are pinned below — a filter that silently swallowed the
// archive and a toggle that failed to reveal it are the two ways this feature
// disappoints, and neither is visible without looking.
//
// Run:  cd frontend && node tests/run.mjs gallery

import { fireResize, flush, inAct, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { AgentGalleryView, DocGalleryModal } from '../src/canvas/gallery'
import { DocReader } from '../src/canvas/docs'
import { captureSelectionComposer } from '../src/canvas/selectioncomposer'
import { selectionSnapshot } from '../src/replySelection'
import { activeDocCount } from '../src/canvas/shared'
import type { DocCountNode } from '../src/canvas/shared'
import type { DocRow } from '../src/api'
import { CollapsibleMailer } from '../src/canvas/narrowlist'
import { onChatRequest } from '../src/mailboxpref'

interface Call { method: string; url: string }

/** stubs BOTH endpoints this panel touches: the list, and the per-document
 *  body its right-hand pane fetches on select. Records every call so a test
 *  can assert what was NOT requested (an evicted row must not fetch). */
function mockDocs(rows: DocRow[], bodies: Record<string, string> = {}): Call[] {
  const calls: Call[] = [];
  (globalThis as unknown as { fetch: typeof fetch }).fetch =
    ((url: string, init?: RequestInit) => {
      const method = init?.method ?? 'GET'
      const path = String(url)
      calls.push({ method, url: path })
      const headers = new Headers()
      const ok = (body: unknown) => Promise.resolve(
        { ok: true, status: 200, headers, json: () => Promise.resolve(body) })
      if (method === 'DELETE') return ok({ ok: true, node: 'agent1' })
      const m = path.match(/\/documents\/([^/?]+)$/)
      if (m) {
        const id = m[1]!
        const r = rows.find((x) => x.id === id)
        if (!r || bodies[id] == null) {
          return Promise.resolve({ ok: false, status: 404, headers,
            statusText: 'Not Found',
            json: () => Promise.resolve({ detail: `no document ${id}` }) })
        }
        return ok({
          id, node: r.node, title: r.title, at: r.at, body: bodies[id],
          node_state: r.node_state, tier: r.tier,
          presented_by: r.presented_by, presenter_tier: r.presenter_tier, presenter_state: r.presenter_state,
        })
      }
      return ok({ documents: rows })
    }) as typeof fetch
  return calls
}

const row = (o: Partial<DocRow>): DocRow => ({
  id: 'd1', node: 'agent1', title: 'a plan', at: '2026-09-03T00:00:00.000Z',
  evicted: false, node_state: 'live', ...o,
})

function uiTest(name: string, body: (mount: (v: React.ReactElement)
  => Promise<{ el: HTMLElement }>) => Promise<void>) {
  test(name, async (t: TestContext) => {
    useFakeClock()
    let open: { el: HTMLElement; unmount: () => Promise<void> } | null = null
    t.after(async () => { try { await open?.unmount() } finally { realClock() } })
    await body(async (v) => {
      const view = await mountView(v, (host) => host)
      open = view
      return { el: view.el }
    })
  })
}

const noop = () => {}
const rows = (el: HTMLElement) => [...el.querySelectorAll('.mailrow')]
const pane = (el: HTMLElement) => el.querySelector('.mailer-read')
const showRetired = (el: HTMLElement) =>
  el.querySelector('.gallery-showretired input') as HTMLInputElement

const gallery = (extra?: Partial<{
  close: () => void
  onFocusAgent: (id: string) => void
  onReply: (node: string, text: string) => void
}>) => (
  <DocGalleryModal slug="org1" toast={noop} close={extra?.close ?? noop}
    onFocusAgent={extra?.onFocusAgent} onReply={extra?.onReply} />
)

// Actual gallery callers and the default mail layout must share the same
// inclusive 896px boundary. Inline callers opt out. jsdom supplies no layout,
// so widths are explicit ResizeObserver inputs, not measured window pixels.
for (const home of ['org', 'agent-modal', 'agent-inline', 'mail', 'mail-inline'] as const) {
  test(`list width: ${home} shares the modal boundary or stays inline`, async t => {
    const original = HTMLElement.prototype.getBoundingClientRect
    let width = 700
    HTMLElement.prototype.getBoundingClientRect = function () {
      if (this.classList.contains('mailer')) return { ...original.call(this), width } as DOMRect
      return original.call(this)
    }
    t.after(() => { HTMLElement.prototype.getBoundingClientRect = original })
    const oldFetch = globalThis.fetch
    t.after(() => { globalThis.fetch = oldFetch })
    mockDocs([row({ id: 'width-doc' })], { 'width-doc': 'A document body' })
    const body = home === 'org' ? gallery()
      : home === 'mail' || home === 'mail-inline' ? <CollapsibleMailer collapsible={home === 'mail'} listLabel="message list"
          list={<div className="mailer-list">Messages</div>}><div className="mailer-read">Message</div></CollapsibleMailer>
        : <AgentGalleryView slug="org1" nid="agent1" toast={noop} collapsible={home === 'agent-modal'} />
    const view = await mountView(body, el => el)
    t.after(() => view.unmount())
    await inAct(async () => { await flush(10) })
    const box = view.el.querySelector('.mailer') as HTMLElement
    assert.ok(box, 'the actual reading surface rendered')
    const list = box.querySelector('.mailer-list')
    assert.ok(list, 'the list rendered')
    for (const next of [897, 896, 895, 700, 1000, 559, 560, 561, 897]) {
      width = next
      await inAct(() => fireResize(box))
      const collapse = home === 'agent-inline' || home === 'mail-inline' ? false : next <= 896
      assert.equal(box.classList.contains('narrow-list'), collapse, `${home} at ${next}px`)
      assert.equal(box.querySelector('.mailer-listtoggle') !== null, collapse, `${home} list toggle at ${next}px`)
      assert.equal(box.querySelector('.mailer-list') === list, true, 'resizing retains the same list')
    }
  })
}

uiTest('§1 an empty org says so rather than rendering a blank panel', async (mount) => {
  mockDocs([])
  const { el } = await mount(gallery())
  await flush()
  assert.equal(rows(el).length, 0)
  assert.match(el.textContent ?? '', /no cards have been presented yet/)
})

uiTest('§2 a row carries the three things the user asked for: title, agent, time',
  async (mount) => {
    mockDocs([row({ id: 'd1', title: 'the plan', node: 'planner' })])
    const { el } = await mount(gallery())
    await flush()
    assert.equal(rows(el).length, 1)
    // the mail row's own shape: strong line + time on .l1, detail on .l2
    assert.equal(rows(el)[0].querySelector('.l1 .mfrom')?.textContent, 'the plan',
      'the TITLE is the row headline, where a mail puts its sender')
    assert.ok((rows(el)[0].querySelector('.l1 .mtime')?.textContent ?? '').length,
      'the submission time rides the row, as mail does')
    assert.match(rows(el)[0].querySelector('.l2')?.textContent ?? '', /planner/,
      'the submitting agent is named on the row')
  })

uiTest('§3 THE DEFAULT IS CURRENTLY-HIRED ONLY — a retired agent\'s card is not '
  + 'in the default list, and the empty state says where it went', async (mount) => {
  mockDocs([
    row({ id: 'dret', title: 'from a retired agent', node: 'oldie', node_state: 'archived' }),
    row({ id: 'ddel', title: 'from a deleted agent', node: 'ghost', node_state: 'deleted' }),
  ])
  const { el } = await mount(gallery())
  await flush()
  assert.equal(rows(el).length, 0, 'archived and deleted presenters are filtered out')
  // …and the user is TOLD, rather than left thinking the gallery is broken
  assert.match(el.textContent ?? '', /no cards from currently-hired agents/)
  assert.match(el.textContent ?? '', /2 from retired ones/)
})

uiTest('§4 the checkbox adds retired cards to the SAME list, sorted below the '
  + 'active ones — one list, not a second view', async (mount) => {
  // the retired card is NEWER, so a plain newest-first sort would put it on
  // top: this fixture only passes if the grouping actually happens
  mockDocs([
    row({ id: 'dret', title: 'from a retired agent', node: 'oldie',
      node_state: 'archived', at: '2026-09-03T09:00:00.000Z' }),
    row({ id: 'dlive', title: 'from a live agent',
      at: '2026-09-03T08:00:00.000Z' }),
  ])
  const { el } = await mount(gallery())
  await flush()
  assert.equal(rows(el).length, 1, 'default shows only the live agent\'s card')
  await inAct(() => showRetired(el).click())
  await flush()
  const shown = rows(el)
  assert.equal(shown.length, 2, 'the checkbox brings the retired card into the list')
  assert.match(shown[0]!.textContent ?? '', /from a live agent/,
    'the ACTIVE agent\'s card sorts first even though it is older')
  assert.match(shown[1]!.textContent ?? '', /from a retired agent/,
    'and the retired one sits below it')
  // the way back, so the checkbox is not a one-way door
  await inAct(() => showRetired(el).click())
  await flush()
  assert.equal(rows(el).length, 1)
})

uiTest('§4b active and retired rows are told apart by CLASS, not by a badge '
  + '(the user asked for the "retired" card to go)', async (mount) => {
  // ⚠ neither title nor agent id may contain "retired", or the
  // doesNotMatch below would pass/fail on the fixture's own words
  mockDocs([
    row({ id: 'dlive', title: 'a current plan' }),
    row({ id: 'dret', title: 'an older plan', node: 'oldie',
      node_state: 'archived' }),
  ])
  const { el } = await mount(gallery())
  await flush()
  await inAct(() => showRetired(el).click())
  await flush()
  const [live, past] = rows(el)
  assert.ok(live!.classList.contains('active'),
    'an active agent\'s row carries the unread-mail accent class')
  assert.ok(past!.classList.contains('past'), 'a retired one is marked secondary')
  assert.equal(past!.querySelector('.badge'), null,
    'NO "retired" badge in the row — greying is the whole signal')
  assert.doesNotMatch(past!.textContent ?? '', /retired/i,
    'and the word does not appear in the row either')
  // USER 2026-10-21 06:53Z: the canonical document hover is its full title;
  // the signed retirement distinction remains the secondary/grey row class.
  // An unread row's hover leads with its state (USER 2026-10-27 mc1c4ab23c4bf).
  for (const [r, title] of [[past!, 'an older plan'], [live!, 'a current plan']] as const)
    assert.equal(r.getAttribute('title'), r.classList.contains('unread') ? `Unread · ${title}` : title)
})

uiTest('§4c each entry shows its agent\'s model chip', async (mount) => {
  mockDocs([
    row({ id: 'dlive', title: 'live one', tier: 'opus' }),
    row({ id: 'dgone', title: 'no node left', node: 'ghost',
      node_state: 'deleted', tier: null }),
  ])
  const { el } = await mount(gallery())
  await flush()
  await inAct(() => showRetired(el).click())
  await flush()
  const chip = rows(el)[0]!.querySelector('.tier')
  assert.ok(chip, 'the row carries the model chip')
  assert.ok(chip.classList.contains('t-opus'), 'coloured by tier, like everywhere else')
  assert.equal(chip.textContent, 'O', 'and wearing the shared tier letter')
  assert.equal(rows(el)[1]!.querySelector('.tier'), null,
    'a deleted node has no tier to show — no empty chip')
})

uiTest('§5 the viewer is a PANE, not a takeover: selecting a row renders the body '
  + 'beside the list and leaves the gallery open', async (mount) => {
  mockDocs([row({ id: 'd1', title: 'the plan' })], { d1: '# heading\n\nthe body text' })
  let closed = false
  const { el } = await mount(gallery({ close: () => { closed = true } }))
  await flush()
  assert.match(pane(el)?.textContent ?? '', /the body text/,
    'the newest visible document is selected on open')
  await inAct(() => { (rows(el)[0] as HTMLElement).click() })
  await flush()
  assert.match(pane(el)?.textContent ?? '', /the body text/,
    'the fetched markdown renders in the right-hand pane')
  assert.ok(el.querySelector('.mailer-body'), 'it is the mail reading pane markup')
  assert.equal(rows(el).length, 1, 'the list is still there beside it')
  assert.equal(closed, false, 'reading a document must not close the gallery')
})

uiTest('§6 dismiss lives in the viewer and actually deletes that document',
  async (mount) => {
    const calls = mockDocs([row({ id: 'd1', title: 'the plan' })], { d1: 'body' })
    const { el } = await mount(gallery())
    await flush()
    assert.ok(el.querySelector('.mailer-head button.chip-x'),
      'the automatically opened document has its dismiss control')
    await inAct(() => { (rows(el)[0] as HTMLElement).click() })
    await flush()
    const btn = el.querySelector('.mailer-head button.chip-x') as HTMLElement
    assert.ok(btn, 'the viewer carries the dismiss control (user request)')
    assert.match(btn.getAttribute('title') ?? '', /dismiss/, 'button title indicates dismiss')
    await inAct(() => btn.click())
    await flush()
    const del = calls.filter((c) => c.method === 'DELETE')
    assert.equal(del.length, 1, 'exactly one delete')
    assert.match(del[0]!.url, /\/documents\/d1$/, 'and it names the open document')
  })

uiTest('§6b the METADATA row comes first and the title second, each on its own '
  + 'line, with dismiss right-aligned in the title row', async (mount) => {
    mockDocs([row({ id: 'd1', title: 'the plan' })], { d1: 'body' })
    const { el } = await mount(gallery())
    await flush()
    await inAct(() => { (rows(el)[0] as HTMLElement).click() })
    await flush()
    const head = el.querySelector('.mailer-head')!
    const titleRow = head.querySelector('.doc-pane-title-row')
    const metaRow = head.querySelector('.doc-pane-meta-row')
    assert.ok(titleRow, 'title row exists')
    assert.ok(metaRow, 'meta row exists')
    // ORDER is the contract (user, 2026-09-04) — assert on document position,
    // not on which one a querySelector happens to find first
    assert.ok(metaRow!.compareDocumentPosition(titleRow!) & Node.DOCUMENT_POSITION_FOLLOWING,
      'the metadata row is FIRST and the title row SECOND')
    assert.equal(titleRow.querySelector('b')?.textContent, 'the plan')
    assert.ok(titleRow.querySelector('button.chip-x'), 'dismiss button sits on title row')
    assert.equal(metaRow.querySelector('b'), null, 'metadata row has no title')
  })

uiTest('§6c the full view does NOT repeat "this agent has been retired" — the '
  + 'separation from the active entries already says it — but DELETED, which '
  + 'that separation does not distinguish, is still named', async (mount) => {
    mockDocs([
      row({ id: 'dret', title: 'from a retired one', node: 'oldie', node_state: 'archived' }),
      row({ id: 'ddel', title: 'from a deleted one', node: 'goner', node_state: 'deleted' }),
    ], { dret: 'body', ddel: 'body' })
    const { el } = await mount(gallery())
    await flush()
    await inAct(() => { showRetired(el).click() })
    await flush()
    const open = async (title: string) => {
      const r = rows(el).find((x) => x.textContent?.includes(title)) as HTMLElement
      assert.ok(r, `found the row for ${title}`)
      await inAct(() => { r.click() })
      await flush()
      return el.querySelector('.mailer-head .doc-pane-meta-row')!.textContent ?? ''
    }
    assert.doesNotMatch(await open('from a retired one'), /retired/i,
      'no redundant retirement wording in the open document')
    assert.match(await open('from a deleted one'), /deleted/i,
      'a DELETED agent is still named — the layout does not imply which state it is')
  })

uiTest('§7 evicted cards stay out of the menu while available cards remain', async (mount) => {
  const calls = mockDocs([
    row({ id: 'dgone', title: 'gone but logged', evicted: true }),
    row({ id: 'doldgone', title: 'retired and gone', evicted: true, node_state: 'archived' }),
    row({ id: 'dread', title: 'available document' }),
  ])
  const { el } = await mount(gallery())
  await flush()
  assert.equal(rows(el).length, 1)
  assert.match(rows(el)[0]!.textContent ?? '', /available document/)
  await inAct(() => showRetired(el).click())
  await flush()
  assert.equal(rows(el).length, 1, 'retired toggle cannot reveal evicted content')
  assert.equal(calls.filter((c) => /\/documents\/d(?:old)?gone$/.test(c.url)).length, 0)
})

uiTest('§8 CONTROL: the same fixture with the presenter still hired DOES list — '
  + 'so §3 is a filter firing, not an empty render', async (mount) => {
  mockDocs([row({ id: 'dret', title: 'from a retired agent', node: 'oldie' })])
  const { el } = await mount(gallery())
  await flush()
  assert.equal(rows(el).length, 1,
    'flipping only node_state to live makes the row appear — §3 saw the filter')
})

uiTest('§10 clicking the agent name link closes the viewer and focuses that agent',
  async (mount) => {
    let focused: string | null = null
    let closed = false
    mockDocs([row({ id: 'd1', title: 'the plan', node: 'agent-42' })], { d1: 'body' })
    const { el } = await mount(gallery({
      close: () => { closed = true },
      onFocusAgent: (id) => {
        // order check: close before focus
        assert.ok(closed, 'viewer is closed before focusing agent')
        focused = id
      },
    }))
    await flush()
    await inAct(() => { (rows(el)[0] as HTMLElement).click() })
    await flush()
    const link = el.querySelector('.mailer-head .doc-pane-meta-row button.cc-name') as HTMLElement
    assert.ok(link, 'agent name link is rendered')
    assert.equal(link.textContent, 'agent-42')
    await inAct(() => link.click())
    assert.ok(closed, 'modal was closed')
    assert.equal(focused, 'agent-42', 'focused owning agent')
  })

uiTest('§10b agent name link still functions for a retired agent',
  async (mount) => {
    let focused: string | null = null
    let closed = false
    mockDocs([row({ id: 'dret', title: 'old doc', node: 'ret-agent', node_state: 'archived' })], { dret: 'old body' })
    const { el } = await mount(gallery({
      close: () => { closed = true },
      onFocusAgent: (id) => { focused = id },
    }))
    await flush()
    // reveal retired
    await inAct(() => showRetired(el).click())
    await flush()
    await inAct(() => { (rows(el)[0] as HTMLElement).click() })
    await flush()
    const link = el.querySelector('.mailer-head .doc-pane-meta-row button.cc-name') as HTMLElement
    assert.ok(link, 'retired agent link is rendered')
    assert.equal(link.textContent, 'ret-agent')
    await inAct(() => link.click())
    assert.ok(closed, 'modal closed')
    assert.equal(focused, 'ret-agent', 'focuses retired agent')
  })

uiTest('§11 reply box is present below document for live owner and sends message',
  async (mount) => {
    let replied: { node: string; text: string; target: unknown } | null = null
    // 4.7.0 (USER 2026-11-23 me0241bccf7b4): the reply asks for the chat of the agent that received it
    const chats: [string, string][] = []
    const stopChats = onChatRequest((org, peer) => { chats.push([org, peer]) })
    mockDocs([row({ id: 'd1', title: 'the plan', node: 'agent-live', node_state: 'live' })], { d1: 'body markdown' })
    const { el } = await mount(gallery({
      onReply: (node, text, target) => { replied = { node, text, target } },
    }))
    await flush()
    await inAct(() => { (rows(el)[0] as HTMLElement).click() })
    await flush()
    const replyBox = el.querySelector('.mailer-read .mail-reply')
    assert.ok(replyBox, 'mail-reply box is present below the document')
    const textarea = replyBox.querySelector('textarea') as HTMLTextAreaElement
    assert.ok(textarea, 'textarea is rendered')
    assert.match(textarea.placeholder, /reply to agent-live/, 'placeholder names target agent')
    const sendBtn = replyBox.querySelector('.mail-reply-send') as HTMLButtonElement
    assert.ok(sendBtn.disabled, 'reply button disabled while draft is empty')
    await inAct(() => {
      const nativeSetter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')?.set
      nativeSetter?.call(textarea, 'Looks good, proceed!')
      textarea.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await flush()
    assert.ok(!sendBtn.disabled, 'reply button enabled once text is entered')
    await inAct(() => sendBtn.click())
    await flush()
    assert.deepEqual(replied, { node: 'agent-live', text: 'Looks good, proceed!', target: {kind:'document',org:'org1',id:'d1'} })
    stopChats()
    assert.deepEqual(chats, [['org1', 'agent-live']], "the presenter's chat is asked for, once the reply is sent")
  })

// notice-toggle parity (user 2026-09-17): the presentation reply is one of
// the three composers the toggle was added to. Its send path is
// `sendLinkedReply` → the ordinary `/message` endpoint, which has taken
// `notice` since b38d9d9 — so nothing about a notice changed here, only who
// can ask for one.
uiTest('§11b the presentation reply carries the armed notice flag to its host',
  async (mount) => {
    let replied: unknown[] | null = null
    mockDocs([row({ id: 'd1', title: 'the plan', node: 'agent-live', node_state: 'live' })],
      { d1: 'body markdown' })
    const { el } = await mount(gallery({
      onReply: ((...args: unknown[]) => { replied = args }) as never,
    }))
    await flush()
    await inAct(() => { (rows(el)[0] as HTMLElement).click() })
    await flush()
    const box = el.querySelector('.mailer-read .mail-reply') as HTMLElement
    const toggle = box.querySelector('.cc-notice-toggle') as HTMLButtonElement
    assert.ok(toggle, 'the presentation reply box has the notice toggle')
    assert.equal(toggle.classList.contains('armed'), false, 'default OFF')
    const textarea = box.querySelector('textarea') as HTMLTextAreaElement
    await inAct(() => {
      const nativeSetter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')?.set
      nativeSetter?.call(textarea, 'noted, no reply needed')
      textarea.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await flush()
    await inAct(() => toggle.click())
    await flush()
    assert.equal(box.classList.contains('notice-armed'), true,
      'the composer wears the armed edge')
    await inAct(() => (box.querySelector('.mail-reply-send') as HTMLButtonElement).click())
    await flush()
    // onReply(node, text, target, attachments, notice)
    assert.equal(replied![4], true, 'the 5th argument is the notice flag')
    assert.equal(replied![0], 'agent-live')
    assert.equal(toggle.classList.contains('armed'), false, 'sending disarmed it')
  })

uiTest('§12 reply box is ABSENT when the owning agent is retired or document is evicted',
  async (mount) => {
    mockDocs([
      row({ id: 'dret', title: 'from retired', node: 'ret-agent', node_state: 'archived' }),
      row({ id: 'devict', title: 'evicted doc', node: 'live-agent', node_state: 'live', evicted: true }),
    ], { dret: 'retired body' })
    const { el } = await mount(gallery())
    await flush()
    await inAct(() => showRetired(el).click())
    await flush()

    // 1. Retired agent document
    const retRow = rows(el).find((r) => r.textContent?.includes('from retired')) as HTMLElement
    assert.ok(retRow, 'found retired row')
    await inAct(() => retRow.click())
    await flush()
    assert.equal(el.querySelector('.mailer-read .mail-reply'), null,
      'no reply box for retired agent')

    assert.equal(rows(el).some((r) => r.textContent?.includes('evicted doc')), false,
      'evicted document is not a menu entry')
  })

// ── the toolbar button's corner count ────────────────────────────────────
// Counted off the TREE rather than the gallery's own fetch, so the button
// costs no extra poll. That makes its agreement with the list a real claim
// worth pinning: two sources, one number.

test('§9 the badge counts documents from CURRENTLY HIRED agents only', () => {
  const node = (o: Partial<DocCountNode> & { state: string }): DocCountNode => ({
    documents: null, children: [], ...o,
  })
  assert.equal(activeDocCount(null), 0, 'no tree yet reads zero, not NaN')
  assert.equal(activeDocCount([]), 0)
  assert.equal(activeDocCount([
    node({ state: 'live', documents: [{ id: 'a' }, { id: 'b' }] }),
  ]), 2)
  // …a retired agent's cards are NOT in the badge, matching the default list
  assert.equal(activeDocCount([
    node({ state: 'archived', documents: [{ id: 'a' }, { id: 'b' }] }),
  ]), 0, 'a retired agent contributes nothing — the badge matches the list')
  assert.equal(activeDocCount([
    node({ state: 'unrecoverable', documents: [{ id: 'a' }] }),
  ]), 0)
  // …and it counts the WHOLE tree, not just the roots
  assert.equal(activeDocCount([
    node({ state: 'live', documents: [{ id: 'a' }],
      children: [
        node({ state: 'live', documents: [{ id: 'b' }, { id: 'c' }] }),
        node({ state: 'archived', documents: [{ id: 'd' }] }),
      ] }),
  ]), 3, 'a deep live report is counted; a deep retired one is not')
})

// -------------------------------------- §13-§15: references inside a document
//
// A presented plan is prose somebody wrote, so it can name an item, an agent
// or the mail it answers. The body is rendered markdown, so this is the DOM
// pass (refmd), and what these three checks are really about is WHO answers:
// the panel for a document it lists, the shell for everything else, and
// nobody at all when no route was supplied.

const refsFor = (opened: unknown[]) => ({
  world: {
    org: 'org1',
    agents: new Map([['agent1', 'agent1']]),
    handles: new Set<'item' | 'agent' | 'doc' | 'mail'>(
      ['item', 'agent', 'doc', 'mail']),
  },
  onOpen: (r: { ref: { kind: string; id: string } }) =>
    opened.push(`${r.ref.kind}:${r.ref.id}`),
})

uiTest('§13 a reference in a document body is a control, and one the shell '
  + 'owns is handed up', async (mount) => {
    mockDocs([row({ id: 'd1' })],
      { d1: 'as agreed in @item:org1/the-plan and @agent:org1/agent1' })
    const opened: unknown[] = []
    const { el } = await mount(
      <DocGalleryModal slug="org1" toast={noop} close={noop}
        refs={refsFor(opened)} />)
    await flush()
    await inAct(() => (rows(el)[0] as HTMLElement).click())
    await flush()
    const chips = [...(pane(el)?.querySelectorAll('[data-ref-token]') ?? [])]
    assert.equal(chips.length, 2, 'both references were decided')
    await inAct(() => (chips[0] as HTMLElement).click())
    await flush()
    assert.deepEqual(opened, ['item:the-plan'])
  })

uiTest('§14 a document referencing a document THIS PANEL LISTS opens it here',
  async (mount) => {
    // ⚠ this panel IS the document reader. Handing a document off to the
    // shell's reader would close the list the reader is part of, to show the
    // same kind of thing somewhere else.
    // ⚠ THE TARGET BELONGS TO A RETIRED AGENT, so it is NOT in the filtered
    // list this panel is showing. A panel that asked what it is SHOWING
    // rather than what it HOLDS would fall through to the shell here, and
    // with two live documents that mistake is invisible.
    mockDocs([row({ id: 'd1', title: 'the plan' }),
      row({ id: 'd2', title: 'the appendix', node: 'agent2',
        node_state: 'archived' })],
    { d1: 'the numbers are in @doc:org1/d2', d2: 'appendix body' })
    const opened: unknown[] = []
    const { el } = await mount(
      <DocGalleryModal slug="org1" toast={noop} close={noop}
        refs={refsFor(opened)} />)
    await flush()
    await inAct(() => (rows(el)[0] as HTMLElement).click())
    await flush()
    await inAct(() => (pane(el)!
      .querySelector('[data-ref-token]') as HTMLElement).click())
    await flush()
    assert.match(pane(el)?.textContent ?? '', /appendix body/,
      'the referenced document opened in this panel')
    assert.deepEqual(opened, [],
      'and the shell was not asked to open it somewhere else')
    // and the row was REVEALED: selecting a row the filter hides would look
    // like the reference did nothing to the list
    assert.ok(showRetired(el).checked, 'the retired group was turned on')
    assert.ok(rows(el).some((r) => (r.textContent ?? '').includes('appendix')),
      'the referenced document is now a visible row')
  })

uiTest('§15 CONTROL — a document this panel does NOT list falls through to '
  + 'the shell, which is the one that has the exact fetch',
async (mount) => {
  mockDocs([row({ id: 'd1' })], { d1: 'see @doc:org1/d9 for the rest' })
  const opened: unknown[] = []
  const { el } = await mount(
    <DocGalleryModal slug="org1" toast={noop} close={noop}
      refs={refsFor(opened)} />)
  await flush()
  await inAct(() => (rows(el)[0] as HTMLElement).click())
  await flush()
  await inAct(() => (pane(el)!
    .querySelector('[data-ref-token]') as HTMLElement).click())
  await flush()
  assert.deepEqual(opened, ['doc:d9'],
    'a document this panel does not hold is the shell\'s to answer for')
})

uiTest('§15b CONTROL — with no refs at all a document body is plain prose',
  async (mount) => {
    mockDocs([row({ id: 'd1' })], { d1: 'as agreed in @item:org1/the-plan' })
    const { el } = await mount(gallery())
    await flush()
    await inAct(() => (rows(el)[0] as HTMLElement).click())
    await flush()
    assert.equal(pane(el)?.querySelector('[data-ref-token]'), null,
      'a panel with nowhere to send anybody draws no controls')
    assert.match(pane(el)?.textContent ?? '', /@item:org1\/the-plan/,
      'and the token is still readable as written')
  })

const agentGallery = (nid: string, extra?: Partial<{
  node: any
  onFocusAgent: (id: string) => void
  onReply: (node: string, text: string) => void
  refs: any
  onChanged: () => void
}>) => (
  <AgentGalleryView slug="org1" nid={nid} toast={noop}
    node={extra?.node}
    onFocusAgent={extra?.onFocusAgent}
    onReply={extra?.onReply}
    refs={extra?.refs}
    onChanged={extra?.onChanged} />
)

uiTest('AgentGalleryView: lists only presentations for the specified agent in two-column mailer', async (mount) => {
  mockDocs([
    row({ id: 'd1', node: 'agent-1', title: 'agent1 report' }),
    row({ id: 'd2', node: 'agent-2', title: 'agent2 report' }),
  ])
  const { el } = await mount(agentGallery('agent-1'))
  await flush()
  assert.equal(rows(el).length, 1)
  assert.match(rows(el)[0]!.textContent ?? '', /agent1 report/)
  assert.doesNotMatch(el.textContent ?? '', /agent2 report/)
  assert.ok(el.querySelector('.mailer'))
  assert.ok(el.querySelector('.mailer-list'))
  assert.ok(el.querySelector('.mailer-read'))
  assert.ok(rows(el)[0]!.classList.contains('on'), 'the newest presentation is selected on open')
})

uiTest('AgentGalleryView: selecting a row renders the document in DocPane', async (mount) => {
  mockDocs([row({ id: 'd1', node: 'agent-1', title: 'agent1 report' })], { d1: '# Agent Notes\n\nSome findings here' })
  const { el } = await mount(agentGallery('agent-1'))
  await flush()
  assert.ok(rows(el)[0]!.classList.contains('on'))
  assert.match(pane(el)?.textContent ?? '', /Some findings here/)
  assert.equal(pane(el)?.querySelector('.doc-pane-title-row b')?.textContent, 'agent1 report')
  assert.ok(pane(el)?.querySelector('.chip-x'), 'dismiss button is rendered')
})

uiTest('AgentGalleryView: dismissing a document removes it from the list', async (mount) => {
  const calls = mockDocs([row({ id: 'd1', node: 'agent-1', title: 'agent1 report' })], { d1: 'body' })
  let changed = false
  const { el } = await mount(agentGallery('agent-1', { onChanged: () => { changed = true } }))
  await flush()
  const btn = pane(el)?.querySelector('.doc-pane-title-row .chip-x') as HTMLElement
  assert.ok(btn, 'dismiss button found')
  await inAct(() => btn.click())
  await flush()
  const del = calls.filter((c) => c.method === 'DELETE')
  assert.equal(del.length, 1)
  assert.match(del[0]!.url, /\/documents\/d1$/)
  assert.equal(rows(el).length, 0)
  assert.match(el.textContent ?? '', /No presented documents/)
  assert.ok(changed, 'onChanged was called')
})

uiTest('AgentGalleryView: HTML mockup selects the agent collection with MockupBadge', async (mount) => {
  mockDocs([row({ id: 'd-html', node: 'agent-1', title: 'HTML mockup', format: 'html' })])
  const { el } = await mount(agentGallery('agent-1'))
  await flush()
  const link = el.querySelector('.mailrow.doc-mockup') as HTMLAnchorElement
  assert.ok(link, 'rendered as collection entry')
  assert.equal(link.getAttribute('href'), null)
  assert.ok(link.querySelector('.mockup-format'), 'renders MockupBadge')
})

uiTest('AgentGalleryView: renders empty state when agent has no presentations', async (mount) => {
  mockDocs([])
  const { el } = await mount(agentGallery('agent-1'))
  await flush()
  assert.match(el.textContent ?? '', /No presented documents/)
  assert.equal(rows(el).length, 0)
})

uiTest('AgentGalleryView: authoritative empty list does not resurrect stale node documents', async (mount) => {
  mockDocs([])
  const { el } = await mount(agentGallery('agent-1', {
    node: { id: 'agent-1', state: 'live', tier: 'opus', documents: [{ id: 'stale', title: 'stale node copy' }] },
  }))
  await flush()
  assert.equal(rows(el).length, 0)
  assert.match(el.textContent ?? '', /No presented documents/)
})

uiTest('AgentGalleryView: authoritative evicted result stays empty over node fallback', async (mount) => {
  mockDocs([row({ id: 'evicted', node: 'agent-1', evicted: true })])
  const { el } = await mount(agentGallery('agent-1', {
    node: { id: 'agent-1', state: 'live', tier: 'opus', documents: [{ id: 'evicted', title: 'old copy' }] },
  }))
  await flush()
  assert.equal(rows(el).length, 0)
  assert.match(el.textContent ?? '', /No presented documents/)
})

uiTest('org gallery row uses its own preview even when shell navigation is available', async mount => {
  mockDocs([row({id:'d1',title:'inline plan'})], {d1:'A document visible inside the organization gallery'})
  const opened: string[] = []
  const { el } = await mount(<DocGalleryModal slug="org1" close={noop} toast={noop}
    onOpenDocument={id => opened.push(id)} />)
  await flush()
  await inAct(() => (el.querySelector('.mailrow') as HTMLElement).click())
  await flush()
  assert.match(pane(el)?.textContent ?? '', /A document visible inside the organization gallery/)
  assert.deepEqual(opened, [], 'must not open another agent modal')
})

uiTest('DocGalleryModal heading and toggle wear consistent Sentence Case', async mount => {
  mockDocs([])
  const { el } = await mount(<DocGalleryModal slug="org1" close={noop} toast={noop} />)
  await flush()
  const heading = el.querySelector('.gallery-head h3')
  assert.ok(heading, 'heading exists')
  assert.match(heading.textContent ?? '', /Presented documents/)
  assert.doesNotMatch(heading.textContent ?? '', /presented documents/)
  const toggle = el.querySelector('.gallery-showretired')
  assert.ok(toggle, 'show retired toggle exists')
  assert.match(toggle.textContent ?? '', /Show retired agents/)
  assert.doesNotMatch(toggle.textContent ?? '', /show retired agents/)
})

// USER 2027-01-01 m5cafae88dfb7: replies to a project's presentation ALWAYS go
// to the presenting agent, never the project; retired/deleted presenters hide
// the reply box; renames follow the presenter's current name.
uiTest('§16 project presentation replies go to the presenting agent (never the project) and open their chat', async (mount) => {
  const chats: [string, string][] = []
  const stopChats = onChatRequest((org, peer) => { chats.push([org, peer]) })
  const posts: { url: string; body: Record<string, unknown> }[] = []
  const projectRow = row({
    id: 'p1', node: 'website', title: 'Launch Plan', tier: 'project', node_state: 'live',
    presented_by: 'dev1', presenter_tier: 'sonnet', presenter_state: 'live',
  })
  const ownRow = row({
    id: 'a-own', node: 'dev1', title: 'Direct Report', tier: 'sonnet', node_state: 'live',
    presented_by: 'dev1', presenter_tier: 'sonnet', presenter_state: 'live',
  })
  const inner = mockDocs([projectRow, ownRow], { p1: 'Deploy checklist body', 'a-own': 'Direct body' })
  const stub = globalThis.fetch
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    const path = String(url)
    if (init?.method === 'POST' && path.includes('/nodes/')) {
      posts.push({ url: path, body: JSON.parse(String(init.body || '{}')) })
      return Promise.resolve({ ok: true, status: 200, headers: new Headers(), json: () => Promise.resolve({ id: 'm1', queued: 0 }) } as Response)
    }
    return stub(url, init)
  }) as typeof fetch

  try {
    // 1. Presented panel (DocGalleryModal)
    const { el } = await mount(<DocGalleryModal slug="org1" toast={noop} close={noop} />)
    await flush()
    // Project stays named as presenter, with "presented by <chip> dev1" beneath it
    assert.match(el.querySelector('.doc-pane-meta-row')?.textContent ?? '', /website/)
    assert.match(el.querySelector('.doc-pane-head .doc-presented-by')?.textContent ?? '', /presented by\s+S?dev1/)
    const box = el.querySelector<HTMLTextAreaElement>('.mailer-read .mail-reply textarea')!
    assert.ok(box, 'reply box renders for live presenting agent')
    assert.match(box.placeholder, /reply to dev1/, 'placeholder names the presenting agent, not the project')
    assert.doesNotMatch(box.placeholder, /website/)
    // Selection reply stages into the presenting agent's reply box and sends to them
    const selector = { part: 'document.body' as const, projection: 'source-v1' as const, unit: 'unicode-scalar' as const,
      expected_sha256: 'a'.repeat(64), start: 0, end: 6 }
    const stage = captureSelectionComposer(box)
    assert.ok(stage, 'selection composer is registered on DocPane reply box')
    await inAct(() => stage!({ target: { kind: 'document', org: 'org1', id: 'p1' }, selection: selector,
      snapshot: selectionSnapshot('Deploy checklist body', selector, projectRow.at) }))
    await inAct(() => {
      Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')!.set!.call(box, 'Looks sharp')
      box.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await flush()
    await inAct(() => el.querySelector<HTMLButtonElement>('.mailer-read .mail-reply-send')!.click())
    await flush()
    assert.equal(posts.length, 1)
    assert.match(posts[0]!.url, /\/nodes\/dev1\/message$/, 'reply goes to presenting agent dev1, never project website')
    assert.deepEqual(chats, [['org1', 'dev1']], 'opens presenting agent chat, not project chat')
    assert.equal(inner.some(c => c.url.includes('/nodes/website/message')), false)
    // Agent's own presentation still replies directly to that agent
    const ownItem = rows(el).find((x) => x.textContent?.includes('Direct Report')) as HTMLElement
    assert.ok(ownItem)
    await inAct(() => ownItem.click())
    await flush()
    const ownBox = el.querySelector<HTMLTextAreaElement>('.mailer-read .mail-reply textarea')!
    assert.ok(ownBox)
    assert.match(ownBox.placeholder, /reply to dev1/)
  } finally {
    stopChats()
  }
})

uiTest('§16b project presentation with retired, deleted, or missing presenter has NO reply box (never falls back to project)', async (mount) => {
  mockDocs([
    row({ id: 'p-ret', node: 'website', title: 'Retired presenter', tier: 'project', node_state: 'live',
      presented_by: 'old-dev', presenter_tier: 'haiku', presenter_state: 'archived' }),
    row({ id: 'p-del', node: 'website', title: 'Deleted presenter', tier: 'project', node_state: 'live',
      presented_by: 'gone-dev', presenter_tier: null, presenter_state: 'deleted' }),
    row({ id: 'p-none', node: 'website', title: 'Missing presenter', tier: 'project', node_state: 'live' }),
  ], { 'p-ret': 'body 1', 'p-del': 'body 2', 'p-none': 'body 3' })
  const { el } = await mount(<DocGalleryModal slug="org1" toast={noop} close={noop} />)
  await flush()
  for (const title of ['Retired presenter', 'Deleted presenter', 'Missing presenter']) {
    const r = rows(el).find((x) => x.textContent?.includes(title)) as HTMLElement
    assert.ok(r, `row found for ${title}`)
    await inAct(() => r.click())
    await flush()
    assert.equal(el.querySelector('.mailer-read .mail-reply'), null, `${title}: no reply box`)
  }
})

uiTest('§16c reader in its own window (AgentGalleryModal / DocReader) targets the presenting agent and follows renames', async (mount) => {
  const chats: [string, string][] = []
  const stopChats = onChatRequest((org, peer) => { chats.push([org, peer]) })
  const posts: string[] = []
  const renamedRow = row({
    id: 'p-ren', node: 'website', title: 'Renamed Plan', tier: 'project', node_state: 'live',
    presented_by: 'dev1-renamed', presenter_tier: 'sonnet', presenter_state: 'live',
  })
  mockDocs([renamedRow], { 'p-ren': 'Body after rename' })
  const stub = globalThis.fetch
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    const path = String(url)
    if (init?.method === 'POST' && path.includes('/nodes/')) {
      posts.push(path)
      return Promise.resolve({ ok: true, status: 200, headers: new Headers(), json: () => Promise.resolve({ id: 'm2', queued: 0 }) } as Response)
    }
    return stub(url, init)
  }) as typeof fetch

  try {
    await mount(<DocReader slug="org1" docId="p-ren" toast={noop} close={noop} />)
    await flush(6)
    const box = document.querySelector<HTMLTextAreaElement>('.gallery-modal .mailer-read .mail-reply textarea')!
    assert.ok(box, 'DocReader renders reply box for live renamed presenter')
    assert.match(box.placeholder, /reply to dev1-renamed/)
    await inAct(() => {
      Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')!.set!.call(box, 'Check this')
      box.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await flush()
    await inAct(() => document.querySelector<HTMLButtonElement>('.gallery-modal .mailer-read .mail-reply-send')!.click())
    await flush()
    assert.equal(posts.length, 1)
    assert.match(posts[0]!, /\/nodes\/dev1-renamed\/message$/)
    assert.deepEqual(chats, [['org1', 'dev1-renamed']])
  } finally {
    stopChats()
  }
})
